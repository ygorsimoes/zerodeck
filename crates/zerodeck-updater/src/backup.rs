//! Verified backup and restore of plugin settings and data.
//!
//! The archive is a gzip-compressed tar with a `manifest.json` plus the `settings/` and `data/`
//! trees of the daemon home. Restore verifies the caller-supplied digest, rejects unsafe entries
//! and swaps whole trees atomically, keeping the replaced tree until the swap succeeds.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rustix::fs::{AtFlags, CWD, FileType, Gid, Mode, OFlags, Uid, chownat, fstat, open};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, Builder, EntryType, Header};
use uuid::Uuid;

use crate::UpdateError;

/// Schema of the backup manifest.
pub const BACKUP_SCHEMA: u32 = 2;
const LEGACY_BACKUP_SCHEMA: u32 = 1;
/// Manifest entry stored at the archive root.
pub const BACKUP_MANIFEST: &str = "manifest.json";
/// Maximum compressed archive size accepted by restore and produced by backup.
pub const MAX_BACKUP_BYTES: u64 = 256 * 1024 * 1024;
const BACKUP_ROOTS: [&str; 2] = ["settings", "data"];

/// State of one backed-up root at the time the archive was created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupRootState {
    Absent,
    Empty,
    Present,
}

/// Per-root snapshot recorded in schema 2 manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRootEntry {
    pub root: String,
    pub state: BackupRootState,
}

/// Metadata stored at the archive root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub schema: u32,
    pub created_unix: u64,
    pub source: String,
    pub roots: Vec<String>,
    /// Per-root states for schema 2 backups. Schema 1 archives have no such field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_states: Vec<BackupRootEntry>,
}

/// Result of writing one backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupOutcome {
    pub path: PathBuf,
    pub sha256: String,
    pub bytes: u64,
}

/// Result of restoring one backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    /// Top-level trees replaced by the archive.
    pub replaced: Vec<String>,
}

/// Writes `settings/` and `data/` under `homebrew` to `output` and returns its digest.
///
/// The destination must be new: an existing file, symlink or directory is refused instead of being
/// overwritten. The archive is written to an exclusive sibling temporary file, fsynced and
/// published without replacing another entry, with mode `0600` because plugin settings can carry
/// tokens.
///
/// This is not a consistent snapshot against concurrent writers: each root is classified before
/// its tree is walked, so a daemon or plugin mutating the trees while the backup runs can produce
/// a partial capture. If a `present` root becomes empty between classification and traversal,
/// restore rejects the manifest fail-closed. Callers that need a consistent snapshot must stop the
/// managed service first.
pub fn create_backup(homebrew: &Path, output: &Path) -> Result<BackupOutcome, UpdateError> {
    let homebrew = fs::canonicalize(homebrew).map_err(|source| UpdateError::Io {
        path: homebrew.to_path_buf(),
        source,
    })?;
    let (parent, target) = validate_backup_target(&homebrew, output)?;

    let mut root_states = Vec::with_capacity(BACKUP_ROOTS.len());
    for root in BACKUP_ROOTS {
        let state = classify_root(&homebrew, root)?;
        root_states.push(BackupRootEntry {
            root: root.to_owned(),
            state,
        });
    }

    let temporary = parent.join(format!(".zerodeck-backup-{}.tmp", Uuid::new_v4()));
    let guard = TemporaryBackupGuard(temporary.clone());
    let file = create_temporary_backup_file(&temporary)?;
    let encoder = GzEncoder::new(DigestFile::new(file), Compression::default());
    let mut builder = Builder::new(encoder);

    let manifest = BackupManifest {
        schema: BACKUP_SCHEMA,
        created_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
        source: homebrew.display().to_string(),
        roots: BACKUP_ROOTS.iter().map(|root| (*root).to_owned()).collect(),
        root_states,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|err| UpdateError::BackupInvalid(err.to_string()))?;
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(manifest_bytes.len()).map_err(|_| {
        UpdateError::BackupInvalid("manifest does not fit in a tar header".to_owned())
    })?);
    header.set_mode(0o644);
    header.set_mtime(manifest.created_unix);
    header.set_cksum();
    builder
        .append_data(&mut header, BACKUP_MANIFEST, &manifest_bytes[..])
        .map_err(|source| UpdateError::Io {
            path: output.to_path_buf(),
            source,
        })?;

    let mut budget = MAX_BACKUP_BYTES;
    for entry in &manifest.root_states {
        if entry.state != BackupRootState::Present {
            continue;
        }
        let dir = homebrew.join(&entry.root);
        append_tree(&mut builder, &dir, Path::new(&entry.root), &mut budget)?;
    }

    let encoder = builder.into_inner().map_err(|source| UpdateError::Io {
        path: output.to_path_buf(),
        source,
    })?;
    let digest_file = encoder.finish().map_err(|source| UpdateError::Io {
        path: output.to_path_buf(),
        source,
    })?;
    let (file, sha256, bytes) = digest_file.finish().map_err(|source| UpdateError::Io {
        path: temporary.clone(),
        source,
    })?;
    // `DigestFile::finish` already fsyncs the archive bytes before publication.
    drop(file);
    publish_backup(&temporary, &target, &parent, output)?;
    drop(guard);

    Ok(BackupOutcome {
        path: output.to_path_buf(),
        sha256,
        bytes,
    })
}

fn validate_backup_target(
    homebrew: &Path,
    output: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    let Some(name) = output.file_name() else {
        return Err(UpdateError::BackupInvalid(
            "the output path has no file name".to_owned(),
        ));
    };
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = fs::canonicalize(parent).map_err(|source| UpdateError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    let target = parent.join(name);
    for root in BACKUP_ROOTS {
        let archived = homebrew.join(root);
        if target.starts_with(&archived) {
            return Err(UpdateError::BackupInvalid(format!(
                "the backup output {} must be outside the archived {} tree",
                output.display(),
                root
            )));
        }
    }
    match fs::symlink_metadata(&target) {
        Ok(_) => Err(UpdateError::BackupInvalid(format!(
            "the backup output {} already exists; choose a new path or remove the existing file first",
            output.display()
        ))),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok((parent, target)),
        Err(source) => Err(UpdateError::Io {
            path: target,
            source,
        }),
    }
}

fn create_temporary_backup_file(path: &Path) -> Result<File, UpdateError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let file = options.open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    // `OpenOptions::mode` is filtered by the process umask; set the final mode explicitly.
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(file)
}

fn publish_backup(
    temporary: &Path,
    target: &Path,
    parent: &Path,
    output: &Path,
) -> Result<(), UpdateError> {
    // `RENAME_NOREPLACE` requires Linux >= 3.15 and filesystem support. ext4, btrfs and tmpfs on
    // SteamOS support it; older FUSE or overlay mounts can return `EINVAL`/`EOPNOTSUPP`, which is
    // reported as an error instead of silently falling back to an overwriting rename.
    if let Err(error) = rustix::fs::renameat_with(
        rustix::fs::CWD,
        temporary,
        rustix::fs::CWD,
        target,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        let source: std::io::Error = error.into();
        if source.kind() == ErrorKind::AlreadyExists {
            return Err(UpdateError::BackupInvalid(format!(
                "the backup output {} already exists; refusing to overwrite it",
                output.display()
            )));
        }
        return Err(UpdateError::Io {
            path: target.to_path_buf(),
            source,
        });
    }
    if let Err(error) = sync_dir(parent) {
        return Err(UpdateError::BackupInvalid(format!(
            "backup archive was published at {} but syncing its parent directory failed: {error}",
            output.display()
        )));
    }
    Ok(())
}

struct TemporaryBackupGuard(PathBuf);

impl Drop for TemporaryBackupGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Restores a verified backup over `homebrew`, optionally chowning to `owner`.
pub fn restore_backup(
    homebrew: &Path,
    archive: &Path,
    expected_sha256: &str,
    owner: Option<(u32, u32)>,
) -> Result<RestoreOutcome, UpdateError> {
    let homebrew = fs::canonicalize(homebrew).map_err(|source| UpdateError::Io {
        path: homebrew.to_path_buf(),
        source,
    })?;
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(UpdateError::BackupInvalid(
            "the expected SHA-256 must be 64 hex characters".to_owned(),
        ));
    }
    // Open the archive once and hash and extract from that same handle: reopening by path would
    // let another process swap the verified file (or a symlink) before extraction.
    let mut archive_file = open_archive(archive)?;
    let actual = hash_archive_handle(&mut archive_file, archive)?;
    if actual != expected {
        return Err(UpdateError::BackupDigestMismatch { expected, actual });
    }
    archive_file
        .seek(SeekFrom::Start(0))
        .map_err(|source| UpdateError::Io {
            path: archive.to_path_buf(),
            source,
        })?;

    recover_stale_restore_artifacts(&homebrew)?;
    let staging = homebrew.join(format!(".restore-staging-{}", Uuid::new_v4()));
    create_private_dir(&staging)?;
    let guard = StagingGuard(staging.clone());
    let mut extracted = extract_backup(&mut archive_file, archive, &staging)?;
    let plans = plan_restore(&staging, &extracted.manifest, &mut extracted.final_modes)?;
    if let Some((uid, gid)) = owner {
        chown_tree(&staging, uid, gid)?;
    }
    if plans.is_empty() {
        remove_path(&staging)?;
        drop(guard);
        return Ok(RestoreOutcome {
            replaced: Vec::new(),
        });
    }
    apply_final_modes(&extracted.final_modes)?;
    let outcome = transact_restore(&homebrew, &staging, plans)?;
    drop(guard);
    Ok(outcome)
}

#[derive(Debug)]
enum RestoreAction {
    Remove,
    Replace { staged: PathBuf },
}

#[derive(Debug)]
struct RootPlan {
    root: String,
    action: RestoreAction,
}

#[derive(Debug)]
struct AppliedRoot {
    target: PathBuf,
    previous: Option<PathBuf>,
    installed: bool,
}

fn plan_restore(
    staging: &Path,
    manifest: &BackupManifest,
    final_modes: &mut BTreeMap<PathBuf, u32>,
) -> Result<Vec<RootPlan>, UpdateError> {
    let covered = validated_manifest_roots(manifest)?;
    let mut plans = Vec::new();
    if manifest.schema == BACKUP_SCHEMA {
        let mut states: Vec<(String, BackupRootState)> = Vec::new();
        for entry in &manifest.root_states {
            if !covered.contains(&entry.root) {
                return Err(UpdateError::BackupInvalid(format!(
                    "manifest records state for uncovered root `{}`",
                    entry.root
                )));
            }
            if states.iter().any(|(root, _)| root == &entry.root) {
                return Err(UpdateError::BackupInvalid(format!(
                    "manifest repeats state for root `{}`",
                    entry.root
                )));
            }
            states.push((entry.root.clone(), entry.state));
        }
        for root in &covered {
            let Some((_, state)) = states.iter().find(|(name, _)| name == root) else {
                return Err(UpdateError::BackupInvalid(format!(
                    "manifest does not record a state for root `{root}`"
                )));
            };
            plans.push(plan_schema_two_root(staging, root, *state, final_modes)?);
        }
    } else {
        // Schema 1 did not record whether a missing root entry meant absent or empty. Swap roots
        // with explicit content, but never delete or empty an existing root by inference.
        for root in &covered {
            let staged = staging.join(root);
            match fs::symlink_metadata(&staged) {
                Ok(meta) if meta.file_type().is_dir() => plans.push(RootPlan {
                    root: root.clone(),
                    action: RestoreAction::Replace { staged },
                }),
                Ok(_) => {
                    return Err(UpdateError::BackupInvalid(format!(
                        "archive root `{root}` is not a directory"
                    )));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    eprintln!(
                        "warning: legacy backup does not record whether `{root}` was absent or \
                         empty; preserving the existing `{root}` tree"
                    );
                }
                Err(source) => {
                    return Err(UpdateError::Io {
                        path: staged,
                        source,
                    });
                }
            }
        }
    }
    Ok(plans)
}

fn plan_schema_two_root(
    staging: &Path,
    root: &str,
    state: BackupRootState,
    final_modes: &mut BTreeMap<PathBuf, u32>,
) -> Result<RootPlan, UpdateError> {
    let staged = staging.join(root);
    match state {
        BackupRootState::Absent => {
            if path_exists(&staged)? {
                return Err(UpdateError::BackupInvalid(format!(
                    "archive contains contents for absent root `{root}`"
                )));
            }
            Ok(RootPlan {
                root: root.to_owned(),
                action: RestoreAction::Remove,
            })
        }
        BackupRootState::Empty => {
            if path_exists(&staged)? {
                return Err(UpdateError::BackupInvalid(format!(
                    "archive contains contents for empty root `{root}`"
                )));
            }
            create_private_dir(&staged)?;
            final_modes.insert(staged.clone(), 0o755);
            Ok(RootPlan {
                root: root.to_owned(),
                action: RestoreAction::Replace { staged },
            })
        }
        BackupRootState::Present => match fs::symlink_metadata(&staged) {
            Ok(meta) if meta.file_type().is_dir() => Ok(RootPlan {
                root: root.to_owned(),
                action: RestoreAction::Replace { staged },
            }),
            Ok(_) => Err(UpdateError::BackupInvalid(format!(
                "archive root `{root}` is not a directory"
            ))),
            Err(error) if error.kind() == ErrorKind::NotFound => Err(UpdateError::BackupInvalid(
                format!("archive is missing the contents of present root `{root}`"),
            )),
            Err(source) => Err(UpdateError::Io {
                path: staged,
                source,
            }),
        },
    }
}

fn validated_manifest_roots(manifest: &BackupManifest) -> Result<Vec<String>, UpdateError> {
    let mut roots = Vec::new();
    for root in &manifest.roots {
        if !BACKUP_ROOTS.contains(&root.as_str()) {
            return Err(UpdateError::BackupInvalid(format!(
                "manifest names unknown root `{root}`"
            )));
        }
        if roots.iter().any(|existing| existing == root) {
            return Err(UpdateError::BackupInvalid(format!(
                "manifest repeats root `{root}`"
            )));
        }
        roots.push(root.clone());
    }
    Ok(roots)
}

fn transact_restore(
    homebrew: &Path,
    staging: &Path,
    mut plans: Vec<RootPlan>,
) -> Result<RestoreOutcome, UpdateError> {
    let transaction = Uuid::new_v4();
    let mut staged_paths = Vec::new();
    if let Err(error) = stage_replace_plans(homebrew, transaction, &mut plans, &mut staged_paths) {
        return Err(cleanup_after_failure(error, &staged_paths));
    }
    if let Err(error) = remove_path(staging).and_then(|()| sync_dir(homebrew)) {
        return Err(cleanup_after_failure(error, &staged_paths));
    }

    let mut applied = Vec::new();
    let mut replaced = Vec::new();
    for plan in &plans {
        if let Err(error) =
            apply_root_plan(homebrew, transaction, plan, &mut applied, &mut replaced)
        {
            return Err(fail_restore(
                homebrew,
                transaction,
                error,
                &applied,
                &staged_paths,
            ));
        }
    }

    let marker = match write_restore_confirmation(homebrew, transaction, &plans) {
        Ok(marker) => marker,
        Err(error) => {
            return Err(fail_restore(
                homebrew,
                transaction,
                error,
                &applied,
                &staged_paths,
            ));
        }
    };

    let mut cleanup_errors = Vec::new();
    if let Err(error) = cleanup_previous(homebrew, transaction, &plans) {
        cleanup_errors.push(error.to_string());
    }
    if let Err(error) = remove_path(&marker) {
        cleanup_errors.push(error.to_string());
    }
    // Every staged replacement has already been renamed onto its target on this path, so the
    // staged path list is empty here; there is nothing left to clean up.
    if let Err(error) = sync_dir(homebrew) {
        cleanup_errors.push(error.to_string());
    }
    if !cleanup_errors.is_empty() {
        return Err(UpdateError::BackupInvalid(format!(
            "restore committed but cleanup failed: {}",
            cleanup_errors.join("; ")
        )));
    }

    replaced.sort_unstable();
    Ok(RestoreOutcome { replaced })
}

fn stage_replace_plans(
    homebrew: &Path,
    transaction: Uuid,
    plans: &mut [RootPlan],
    staged_paths: &mut Vec<PathBuf>,
) -> Result<(), UpdateError> {
    for plan in plans {
        if let RestoreAction::Replace { staged } = &mut plan.action {
            let temporary = homebrew.join(format!(".restore-staged-{transaction}-{}", plan.root));
            let source = staged.clone();
            rename_effected(&source, &temporary)?;
            staged_paths.push(temporary.clone());
            staged.clone_from(&temporary);
            sync_rename_parents(&source, &temporary)?;
        }
    }
    Ok(())
}

fn apply_root_plan(
    homebrew: &Path,
    transaction: Uuid,
    plan: &RootPlan,
    applied: &mut Vec<AppliedRoot>,
    replaced: &mut Vec<String>,
) -> Result<(), UpdateError> {
    let target = homebrew.join(&plan.root);
    let previous = homebrew.join(format!(".{}.previous-{transaction}", plan.root));
    let existed = path_exists(&target)?;
    match &plan.action {
        RestoreAction::Remove => {
            if existed {
                rename_effected(&target, &previous)?;
                // Record the effective rename before syncing the directory so a durability failure
                // rolls the parked tree back instead of leaving the root missing.
                applied.push(AppliedRoot {
                    target: target.clone(),
                    previous: Some(previous.clone()),
                    installed: false,
                });
                sync_rename_parents(&target, &previous)?;
                replaced.push(plan.root.clone());
            }
        }
        RestoreAction::Replace { staged } => {
            if existed {
                rename_effected(&target, &previous)?;
                applied.push(AppliedRoot {
                    target: target.clone(),
                    previous: Some(previous.clone()),
                    installed: false,
                });
                sync_rename_parents(&target, &previous)?;
                rename_effected(staged, &target)?;
                if let Some(entry) = applied.last_mut() {
                    entry.installed = true;
                }
                sync_rename_parents(staged, &target)?;
            } else {
                rename_effected(staged, &target)?;
                applied.push(AppliedRoot {
                    target: target.clone(),
                    previous: None,
                    installed: true,
                });
                sync_rename_parents(staged, &target)?;
            }
            replaced.push(plan.root.clone());
        }
    }
    Ok(())
}

fn write_restore_confirmation(
    homebrew: &Path,
    transaction: Uuid,
    plans: &[RootPlan],
) -> Result<PathBuf, UpdateError> {
    let marker = confirm_marker_path(homebrew, transaction);
    let temporary = homebrew.join(format!(".restore-confirm-{transaction}.tmp"));
    let mut body = String::new();
    for plan in plans {
        body.push_str(&plan.root);
        body.push('\n');
    }
    let written = (|| -> Result<(), UpdateError> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(|source| UpdateError::Io {
                path: temporary.clone(),
                source,
            })?;
        file.write_all(body.as_bytes())
            .map_err(|source| UpdateError::Io {
                path: temporary.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| UpdateError::Io {
            path: temporary.clone(),
            source,
        })?;
        drop(file);
        rename_effected(&temporary, &marker)
    })();
    if let Err(error) = written {
        return Err(match remove_path(&temporary) {
            Ok(()) => error,
            Err(cleanup) => UpdateError::BackupInvalid(format!(
                "{error}; cleaning the confirmation file failed: {cleanup}"
            )),
        });
    }
    if let Err(error) = sync_dir(homebrew) {
        // The marker rename took effect but the directory sync failed. Withdraw it before the
        // caller rolls the transaction back, so recovery never mistakes this abort for a commit.
        return Err(
            match revoke_restore_confirmation(homebrew, transaction, &marker) {
                Ok(()) => error,
                Err(revoke) => UpdateError::BackupInvalid(format!(
                    "{error}; withdrawing the confirmation marker failed: {revoke}"
                )),
            },
        );
    }
    Ok(marker)
}

fn cleanup_previous(
    homebrew: &Path,
    transaction: Uuid,
    plans: &[RootPlan],
) -> Result<(), UpdateError> {
    // Only discard the parked trees created by this transaction, never another transaction's
    // previous artifacts.
    for plan in plans {
        let previous = homebrew.join(format!(".{}.previous-{transaction}", plan.root));
        remove_path(&previous)?;
    }
    Ok(())
}

fn confirm_marker_path(homebrew: &Path, transaction: Uuid) -> PathBuf {
    homebrew.join(format!(".restore-confirm-{transaction}"))
}

fn abort_marker_path(homebrew: &Path, transaction: Uuid) -> PathBuf {
    homebrew.join(format!(".restore-abort-{transaction}"))
}

fn revoke_restore_confirmation(
    homebrew: &Path,
    transaction: Uuid,
    marker: &Path,
) -> Result<(), UpdateError> {
    match fs::remove_file(marker) {
        Ok(()) => {
            if let Err(error) = sync_dir(homebrew) {
                // The unlink might not survive a crash. An explicit abort marker makes recovery
                // roll the transaction back even if the confirmation marker reappears.
                return Err(match mark_restore_aborted(homebrew, transaction) {
                    Ok(()) => error,
                    Err(mark) => UpdateError::BackupInvalid(format!(
                        "{error}; marking the restore aborted failed: {mark}"
                    )),
                });
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => {
            let abort = abort_marker_path(homebrew, transaction);
            match rename_effected(marker, &abort) {
                Ok(()) => sync_dir(homebrew),
                Err(_) => Err(UpdateError::Io {
                    path: marker.to_path_buf(),
                    source,
                }),
            }
        }
    }
}

fn mark_restore_aborted(homebrew: &Path, transaction: Uuid) -> Result<(), UpdateError> {
    let confirm = confirm_marker_path(homebrew, transaction);
    let abort = abort_marker_path(homebrew, transaction);
    if path_exists(&confirm)? {
        rename_effected(&confirm, &abort)?;
    } else if !path_exists(&abort)? {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&abort)
            .map_err(|source| UpdateError::Io {
                path: abort.clone(),
                source,
            })?;
        file.write_all(b"aborted\n")
            .map_err(|source| UpdateError::Io {
                path: abort.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| UpdateError::Io {
            path: abort.clone(),
            source,
        })?;
    }
    sync_dir(homebrew)
}

fn recover_stale_restore_artifacts(homebrew: &Path) -> Result<(), UpdateError> {
    let entries = fs::read_dir(homebrew).map_err(|source| UpdateError::Io {
        path: homebrew.to_path_buf(),
        source,
    })?;
    let mut confirmations: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut aborts: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut previous_by_tx: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    let mut rollbacks: Vec<(String, PathBuf)> = Vec::new();
    let mut leftovers: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: homebrew.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if let Some(tx) = name.strip_prefix(".restore-confirm-") {
            if Path::new(tx)
                .extension()
                .is_some_and(|extension| extension == "tmp")
            {
                leftovers.push(path);
            } else {
                confirmations.insert(tx.to_owned(), path);
            }
        } else if let Some(tx) = name.strip_prefix(".restore-abort-") {
            aborts.insert(tx.to_owned(), path);
        } else if name.starts_with(".restore-staging-") || name.starts_with(".restore-staged-") {
            leftovers.push(path);
        } else if let Some((root, tx)) = parse_previous_artifact(&name) {
            previous_by_tx.entry(tx).or_default().push((root, path));
        } else if let Some((root, _)) = parse_rollback_artifact(&name) {
            rollbacks.push((root, path));
        }
    }

    let mut changed = false;
    let mut transactions: BTreeSet<String> = confirmations.keys().cloned().collect();
    transactions.extend(previous_by_tx.keys().cloned());
    for transaction in transactions {
        // An explicit abort marker always wins over a confirmation marker.
        let confirmed =
            confirmations.contains_key(&transaction) && !aborts.contains_key(&transaction);
        let entries = previous_by_tx.remove(&transaction).unwrap_or_default();
        if confirmed {
            // The swap was confirmed before the crash: the old tree can be discarded.
            for (_, previous) in entries {
                remove_path(&previous)?;
                changed = true;
            }
        } else {
            // The swap was never confirmed: put the old tree back before any new restore.
            for (root, previous) in entries {
                replace_with_previous(&homebrew.join(&root), &previous)?;
                changed = true;
            }
        }
    }
    for (root, rollback) in rollbacks {
        let target = homebrew.join(&root);
        if path_exists(&target)? {
            remove_path(&rollback)?;
        } else {
            rename_durable(&rollback, &target)?;
        }
        changed = true;
    }
    for path in leftovers
        .into_iter()
        .chain(confirmations.into_values())
        .chain(aborts.into_values())
    {
        if path_exists(&path)? {
            remove_path(&path)?;
            changed = true;
        }
    }
    if changed {
        sync_dir(homebrew)?;
    }
    Ok(())
}

fn parse_previous_artifact(name: &str) -> Option<(String, String)> {
    for root in BACKUP_ROOTS {
        let prefix = format!(".{root}.previous-");
        if let Some(tx) = name.strip_prefix(&prefix) {
            return Some((root.to_owned(), tx.to_owned()));
        }
    }
    None
}

fn parse_rollback_artifact(name: &str) -> Option<(String, String)> {
    for root in BACKUP_ROOTS {
        let prefix = format!(".{root}.rollback-");
        if let Some(tx) = name.strip_prefix(&prefix) {
            return Some((root.to_owned(), tx.to_owned()));
        }
    }
    None
}

fn fail_restore(
    homebrew: &Path,
    transaction: Uuid,
    original: UpdateError,
    applied: &[AppliedRoot],
    staged_paths: &[PathBuf],
) -> UpdateError {
    match rollback_applied(applied) {
        Ok(()) => {
            let marker = confirm_marker_path(homebrew, transaction);
            let abort = abort_marker_path(homebrew, transaction);
            let mut cleanup_errors = Vec::new();
            if let Err(error) = revoke_restore_confirmation(homebrew, transaction, &marker) {
                cleanup_errors.push(error.to_string());
                if let Err(mark) = mark_restore_aborted(homebrew, transaction) {
                    cleanup_errors.push(mark.to_string());
                }
            }
            if let Err(error) = remove_path(&abort) {
                cleanup_errors.push(error.to_string());
            }
            if let Err(error) = cleanup_paths(staged_paths) {
                cleanup_errors.push(error.to_string());
            }
            if cleanup_errors.is_empty() {
                original
            } else {
                UpdateError::BackupInvalid(format!(
                    "{original}; cleaning the failed restore failed: {}",
                    cleanup_errors.join("; ")
                ))
            }
        }
        Err(rollback) => {
            let marker_error = match mark_restore_aborted(homebrew, transaction) {
                Ok(()) => String::new(),
                Err(mark) => format!("; marking the restore aborted failed: {mark}"),
            };
            UpdateError::BackupInvalid(format!(
                "{original}; rollback failed: {rollback}{marker_error}"
            ))
        }
    }
}

fn rollback_applied(applied: &[AppliedRoot]) -> Result<(), UpdateError> {
    let mut errors = Vec::new();
    for entry in applied.iter().rev() {
        if let Some(previous) = &entry.previous {
            if let Err(error) = replace_with_previous(&entry.target, previous) {
                errors.push(error.to_string());
            }
        } else if entry.installed
            && let Err(error) = remove_path(&entry.target)
        {
            errors.push(error.to_string());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(UpdateError::BackupInvalid(errors.join("; ")))
    }
}

/// Replaces `target` with the parked `previous` tree without deleting `previous` first.
fn replace_with_previous(target: &Path, previous: &Path) -> Result<(), UpdateError> {
    let aside = rollback_aside_path(previous);
    let target_exists = path_exists(target)?;
    let aside_exists = path_exists(&aside)?;
    if target_exists {
        if aside_exists {
            remove_path(&aside)?;
            if let Some(parent) = aside.parent() {
                sync_dir(parent)?;
            }
        }
        rename_effected(target, &aside)?;
        let mut durability_error = sync_rename_parents(target, &aside).err();
        if let Err(error) = rename_effected(previous, target) {
            let restored =
                rename_effected(&aside, target).and_then(|()| sync_rename_parents(&aside, target));
            let mut message = match restored {
                Ok(()) => format!(
                    "restoring `{}` from `{}` failed: {error}; the previous tree remains at `{}`",
                    target.display(),
                    previous.display(),
                    previous.display()
                ),
                Err(restore_error) => format!(
                    "restoring `{}` from `{}` failed: {error}; the previous tree remains at `{}` \
                     and the displaced tree at `{}`; restoring the displaced tree failed: \
                     {restore_error}",
                    target.display(),
                    previous.display(),
                    previous.display(),
                    aside.display()
                ),
            };
            if let Some(durability) = durability_error {
                let _ = write!(message, "; directory sync failed: {durability}");
            }
            return Err(UpdateError::BackupInvalid(message));
        }
        if let Err(error) = sync_rename_parents(previous, target)
            && durability_error.is_none()
        {
            durability_error = Some(error);
        }
        remove_path(&aside)?;
        if let Some(parent) = aside.parent()
            && let Err(error) = sync_dir(parent)
            && durability_error.is_none()
        {
            durability_error = Some(error);
        }
        if let Some(error) = durability_error {
            return Err(error);
        }
    } else {
        rename_effected(previous, target)?;
        let mut durability_error = sync_rename_parents(previous, target).err();
        if aside_exists {
            remove_path(&aside)?;
            if let Some(parent) = aside.parent()
                && let Err(error) = sync_dir(parent)
                && durability_error.is_none()
            {
                durability_error = Some(error);
            }
        }
        if let Some(error) = durability_error {
            return Err(error);
        }
    }
    Ok(())
}

fn rollback_aside_path(previous: &Path) -> PathBuf {
    let name = previous
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if let Some(rest) = name.strip_prefix('.')
        && let Some((root, tx)) = rest.split_once(".previous-")
    {
        return previous.with_file_name(format!(".{root}.rollback-{tx}"));
    }
    previous.with_file_name(format!("{name}.rollback"))
}

fn cleanup_after_failure(original: UpdateError, paths: &[PathBuf]) -> UpdateError {
    match cleanup_paths(paths) {
        Ok(()) => original,
        Err(cleanup) => UpdateError::BackupInvalid(format!(
            "{original}; cleaning restore temporary paths failed: {cleanup}"
        )),
    }
}

fn cleanup_paths(paths: &[PathBuf]) -> Result<(), UpdateError> {
    let mut errors = Vec::new();
    for path in paths {
        if let Err(error) = remove_path(path) {
            errors.push(error.to_string());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(UpdateError::BackupInvalid(errors.join("; ")))
    }
}

fn remove_path(path: &Path) -> Result<(), UpdateError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_dir() => {
            fs::remove_dir_all(path).map_err(|source| UpdateError::Io {
                path: path.to_path_buf(),
                source,
            })
        }
        Ok(_) => fs::remove_file(path).map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        }),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(source) => Err(UpdateError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn path_exists(path: &Path) -> Result<bool, UpdateError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(source) => Err(UpdateError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn rename_effected(from: &Path, to: &Path) -> Result<(), UpdateError> {
    fs::rename(from, to).map_err(|source| UpdateError::Io {
        path: from.to_path_buf(),
        source,
    })
}

fn sync_rename_parents(from: &Path, to: &Path) -> Result<(), UpdateError> {
    if let Some(parent) = from.parent() {
        sync_dir(parent)?;
    }
    if let Some(parent) = to.parent()
        && Some(parent) != from.parent()
    {
        sync_dir(parent)?;
    }
    Ok(())
}

fn rename_durable(from: &Path, to: &Path) -> Result<(), UpdateError> {
    rename_effected(from, to)?;
    sync_rename_parents(from, to)
}

fn sync_dir(dir: &Path) -> Result<(), UpdateError> {
    let handle = File::open(dir).map_err(|source| UpdateError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    handle.sync_all().map_err(|source| UpdateError::Io {
        path: dir.to_path_buf(),
        source,
    })
}

fn classify_root(homebrew: &Path, root: &str) -> Result<BackupRootState, UpdateError> {
    let dir = homebrew.join(root);
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_dir() => {
            let mut entries = fs::read_dir(&dir).map_err(|source| UpdateError::Io {
                path: dir.clone(),
                source,
            })?;
            match entries.next() {
                Some(Ok(_)) => Ok(BackupRootState::Present),
                Some(Err(source)) => Err(UpdateError::Io { path: dir, source }),
                None => Ok(BackupRootState::Empty),
            }
        }
        Ok(_) => Err(UpdateError::BackupInvalid(format!(
            "{} is not a directory",
            dir.display()
        ))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(BackupRootState::Absent),
        Err(source) => Err(UpdateError::Io { path: dir, source }),
    }
}

/// Opens the archive once without following symlinks and refuses anything but a regular file.
fn open_archive(path: &Path) -> Result<File, UpdateError> {
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| rustix_io(path, error))?;
    let stat = fstat(&fd).map_err(|error| rustix_io(path, error))?;
    if !FileType::from_raw_mode(stat.st_mode).is_file() {
        return Err(UpdateError::BackupInvalid(format!(
            "the backup archive {} is not a regular file",
            path.display()
        )));
    }
    Ok(File::from(fd))
}

fn rustix_io(path: &Path, error: rustix::io::Errno) -> UpdateError {
    UpdateError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::from_raw_os_error(error.raw_os_error()),
    }
}

/// Streams the archive handle through SHA-256, refusing an oversized file.
fn hash_archive_handle(file: &mut File, path: &Path) -> Result<String, UpdateError> {
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > MAX_BACKUP_BYTES {
            return Err(UpdateError::BackupInvalid(format!(
                "the archive exceeds the {MAX_BACKUP_BYTES}-byte limit"
            )));
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn append_tree(
    builder: &mut Builder<GzEncoder<DigestFile>>,
    dir: &Path,
    archive_root: &Path,
    budget: &mut u64,
) -> Result<(), UpdateError> {
    let entries = fs::read_dir(dir).map_err(|source| UpdateError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        paths.push(entry.path());
    }
    paths.sort();

    for path in paths {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return Err(UpdateError::BackupInvalid(format!(
                "non-UTF-8 path: {}",
                path.display()
            )));
        };
        let rel = archive_root.join(name);
        let meta = fs::symlink_metadata(&path).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?;
        if meta.file_type().is_symlink() {
            return Err(UpdateError::BackupInvalid(format!(
                "refusing to archive the symlink {}",
                path.display()
            )));
        }
        if meta.is_dir() {
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Directory);
            header.set_mode(meta.mode() & 0o777);
            header.set_size(0);
            header.set_mtime(0);
            header.set_cksum();
            builder
                .append_data(&mut header, &rel, std::io::empty())
                .map_err(|source| UpdateError::Io {
                    path: path.clone(),
                    source,
                })?;
            append_tree(builder, &path, &rel, budget)?;
        } else if meta.is_file() {
            let size = meta.len();
            if size > *budget {
                return Err(UpdateError::BackupInvalid(format!(
                    "the backup exceeds the {MAX_BACKUP_BYTES}-byte limit"
                )));
            }
            *budget -= size;
            let file = File::open(&path).map_err(|source| UpdateError::Io {
                path: path.clone(),
                source,
            })?;
            let mut header = Header::new_gnu();
            header.set_size(size);
            header.set_mode(meta.mode() & 0o777);
            header.set_mtime(0);
            header.set_cksum();
            builder
                .append_data(&mut header, &rel, file)
                .map_err(|source| UpdateError::Io {
                    path: path.clone(),
                    source,
                })?;
        } else {
            return Err(UpdateError::BackupInvalid(format!(
                "refusing to archive the special file {}",
                path.display()
            )));
        }
    }
    Ok(())
}

struct ExtractedBackup {
    manifest: BackupManifest,
    final_modes: BTreeMap<PathBuf, u32>,
}

/// Extracts the archive into `staging`, accepting only the manifest and `settings/`/`data/` trees.
///
/// Extraction uses private modes (`0700` directories, `0600` files); the modes recorded in the
/// archive are applied later, immediately before the transaction commit.
fn extract_backup(
    file: &mut File,
    archive_path: &Path,
    staging: &Path,
) -> Result<ExtractedBackup, UpdateError> {
    let mut archive = Archive::new(GzDecoder::new(file));
    let entries = archive.entries().map_err(|source| UpdateError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    let mut manifest = None;
    let mut total = 0u64;
    let mut dirs = BTreeSet::new();
    dirs.insert(staging.to_path_buf());
    let mut final_modes = BTreeMap::new();

    for entry in entries {
        let mut entry = entry.map_err(|source| UpdateError::Io {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let path = entry.path().map_err(|source| UpdateError::Io {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let normalized = normalize_entry_path(&path)?;
        if normalized == Path::new(BACKUP_MANIFEST) {
            if manifest.is_some() {
                return Err(UpdateError::BackupInvalid(
                    "the archive has more than one manifest.json".to_owned(),
                ));
            }
            manifest = Some(read_manifest(&mut entry, archive_path)?);
            continue;
        }

        let first = normalized
            .components()
            .next()
            .and_then(|component| match component {
                Component::Normal(part) => part.to_str(),
                _ => None,
            })
            .unwrap_or_default();
        if !BACKUP_ROOTS.contains(&first) {
            return Err(UpdateError::BackupInvalid(format!(
                "entry outside settings/ or data/: {}",
                normalized.display()
            )));
        }
        extract_tree_entry(
            &mut entry,
            &normalized,
            staging,
            &mut total,
            archive_path,
            &mut dirs,
            &mut final_modes,
        )?;
    }

    sync_staging_dirs(&dirs)?;
    let manifest = manifest
        .ok_or_else(|| UpdateError::BackupInvalid("the archive has no manifest.json".to_owned()))?;
    Ok(ExtractedBackup {
        manifest,
        final_modes,
    })
}

fn read_manifest<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    archive_path: &Path,
) -> Result<BackupManifest, UpdateError> {
    if entry.header().entry_type() != EntryType::Regular {
        return Err(UpdateError::BackupInvalid(
            "the manifest must be a regular file".to_owned(),
        ));
    }
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(64 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|source| UpdateError::Io {
            path: archive_path.to_path_buf(),
            source,
        })?;
    let manifest: BackupManifest = serde_json::from_slice(&bytes)
        .map_err(|err| UpdateError::BackupInvalid(err.to_string()))?;
    if manifest.schema != BACKUP_SCHEMA && manifest.schema != LEGACY_BACKUP_SCHEMA {
        return Err(UpdateError::BackupInvalid(format!(
            "unsupported manifest schema {}",
            manifest.schema
        )));
    }
    Ok(manifest)
}

fn extract_tree_entry<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    normalized: &Path,
    staging: &Path,
    total: &mut u64,
    archive_path: &Path,
    dirs: &mut BTreeSet<PathBuf>,
    final_modes: &mut BTreeMap<PathBuf, u32>,
) -> Result<(), UpdateError> {
    let destination = staging.join(normalized);
    match entry.header().entry_type() {
        EntryType::Directory => {
            ensure_staging_dir(staging, &destination, dirs, final_modes)?;
            let mode = entry.header().mode().map_err(|source| UpdateError::Io {
                path: archive_path.to_path_buf(),
                source,
            })? & 0o777;
            final_modes.insert(destination, mode);
        }
        EntryType::Regular => {
            let size = entry.header().size().map_err(|source| UpdateError::Io {
                path: archive_path.to_path_buf(),
                source,
            })?;
            *total = total.saturating_add(size);
            if *total > MAX_BACKUP_BYTES {
                return Err(UpdateError::BackupInvalid(format!(
                    "the archive exceeds the {MAX_BACKUP_BYTES}-byte limit"
                )));
            }
            if let Some(parent) = destination.parent() {
                ensure_staging_dir(staging, parent, dirs, final_modes)?;
            }
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&destination)
                .map_err(|source| UpdateError::Io {
                    path: destination.clone(),
                    source,
                })?;
            fs::set_permissions(&destination, fs::Permissions::from_mode(0o600)).map_err(
                |source| UpdateError::Io {
                    path: destination.clone(),
                    source,
                },
            )?;
            let copied =
                std::io::copy(&mut entry.by_ref().take(size), &mut out).map_err(|source| {
                    UpdateError::Io {
                        path: destination.clone(),
                        source,
                    }
                })?;
            if copied != size {
                return Err(UpdateError::BackupInvalid(format!(
                    "archive entry `{}` is truncated: expected {size} bytes, copied {copied}",
                    normalized.display()
                )));
            }
            out.sync_all().map_err(|source| UpdateError::Io {
                path: destination.clone(),
                source,
            })?;
            let mode = entry.header().mode().map_err(|source| UpdateError::Io {
                path: archive_path.to_path_buf(),
                source,
            })? & 0o777;
            final_modes.insert(destination, mode);
        }
        other => {
            return Err(UpdateError::BackupInvalid(format!(
                "unsupported archive entry type {other:?}"
            )));
        }
    }
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<(), UpdateError> {
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    builder.create(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn ensure_staging_dir(
    staging: &Path,
    dir: &Path,
    dirs: &mut BTreeSet<PathBuf>,
    final_modes: &mut BTreeMap<PathBuf, u32>,
) -> Result<(), UpdateError> {
    if dir != staging {
        if let Some(parent) = dir.parent() {
            ensure_staging_dir(staging, parent, dirs, final_modes)?;
        }
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => {
                return Err(UpdateError::BackupInvalid(format!(
                    "archive entry `{}` conflicts with a non-directory",
                    dir.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder.create(dir).map_err(|source| UpdateError::Io {
                    path: dir.to_path_buf(),
                    source,
                })?;
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|source| {
                    UpdateError::Io {
                        path: dir.to_path_buf(),
                        source,
                    }
                })?;
                final_modes.entry(dir.to_path_buf()).or_insert(0o755);
            }
            Err(source) => {
                return Err(UpdateError::Io {
                    path: dir.to_path_buf(),
                    source,
                });
            }
        }
    }
    dirs.insert(dir.to_path_buf());
    Ok(())
}

fn sync_staging_dirs(dirs: &BTreeSet<PathBuf>) -> Result<(), UpdateError> {
    let mut ordered: Vec<&PathBuf> = dirs.iter().collect();
    ordered.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for dir in ordered {
        sync_dir(dir)?;
    }
    Ok(())
}

fn apply_final_modes(final_modes: &BTreeMap<PathBuf, u32>) -> Result<(), UpdateError> {
    let mut ordered: Vec<(&PathBuf, &u32)> = final_modes.iter().collect();
    // Apply children before parents so a restrictive directory mode never blocks a descendant.
    ordered.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
    for (path, mode) in ordered {
        fs::set_permissions(path, fs::Permissions::from_mode(*mode & 0o777)).map_err(|source| {
            UpdateError::Io {
                path: path.clone(),
                source,
            }
        })?;
    }
    Ok(())
}

fn normalize_entry_path(path: &Path) -> Result<PathBuf, UpdateError> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let Some(part) = part.to_str() else {
                    return Err(UpdateError::BackupInvalid(format!(
                        "non-UTF-8 entry: {}",
                        path.display()
                    )));
                };
                if part.is_empty() {
                    return Err(UpdateError::BackupInvalid(
                        "empty path component".to_owned(),
                    ));
                }
                normalized.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(UpdateError::BackupInvalid(format!(
                    "entry is not relative and self-contained: {}",
                    path.display()
                )));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(UpdateError::BackupInvalid("empty entry path".to_owned()));
    }
    Ok(normalized)
}

/// Recursively chowns a restored tree without following symlinks (the archive has none).
fn chown_tree(root: &Path, uid: u32, gid: u32) -> Result<(), UpdateError> {
    chown_nofollow(root, uid, gid)?;
    let entries = fs::read_dir(root).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: root.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?;
        if meta.is_dir() {
            chown_tree(&path, uid, gid)?;
        } else {
            chown_nofollow(&path, uid, gid)?;
        }
    }
    Ok(())
}

fn chown_nofollow(path: &Path, uid: u32, gid: u32) -> Result<(), UpdateError> {
    chownat(
        CWD,
        path,
        Some(Uid::from_raw(uid)),
        Some(Gid::from_raw(gid)),
        AtFlags::SYMLINK_NOFOLLOW,
    )
    .map_err(|error| rustix_io(path, error))
}

/// Hashes and counts everything written, so one pass produces the archive and its digest.
struct DigestFile {
    inner: File,
    hasher: Sha256,
    written: u64,
}

impl DigestFile {
    fn new(inner: File) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
            written: 0,
        }
    }

    fn finish(self) -> std::io::Result<(File, String, u64)> {
        self.inner.sync_all()?;
        Ok((
            self.inner,
            hex::encode(self.hasher.finalize()),
            self.written,
        ))
    }
}

impl Write for DigestFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.hasher.update(&buf[..written]);
        self.written = self.written.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

struct StagingGuard(PathBuf);

impl Drop for StagingGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("zerodeck-backup-{label}-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn seed_homebrew(root: &Path) {
        fs::create_dir_all(root.join("settings/demo")).expect("settings dir");
        fs::write(root.join("settings/loader.json"), r#"{"pluginOrder":[]}"#).expect("loader.json");
        fs::write(root.join("settings/demo/config.json"), r#"{"count":3}"#)
            .expect("plugin settings");
        fs::create_dir_all(root.join("data/demo")).expect("data dir");
        fs::write(root.join("data/demo/state.bin"), b"plugin-data").expect("plugin data");
    }

    fn digest(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    #[test]
    fn backup_and_restore_roundtrip_settings_and_data() {
        let home = TempDir::new("roundtrip");
        seed_homebrew(&home.0);
        let archive = home.0.join("backup.tar.gz");

        fs::set_permissions(
            home.0.join("settings/loader.json"),
            fs::Permissions::from_mode(0o600),
        )
        .expect("restrict loader.json");
        let outcome = create_backup(&home.0, &archive).expect("create backup");
        assert!(outcome.bytes > 0);
        assert_eq!(
            outcome.sha256,
            digest(&fs::read(&archive).expect("read archive"))
        );

        // Wipe the trees the archive covers, then restore them from the verified file.
        fs::remove_dir_all(home.0.join("settings")).expect("remove settings");
        fs::remove_dir_all(home.0.join("data")).expect("remove data");

        let restored = restore_backup(&home.0, &archive, &outcome.sha256, None).expect("restore");
        assert_eq!(restored.replaced, vec!["data", "settings"]);
        assert_eq!(
            fs::read_to_string(home.0.join("settings/loader.json")).expect("loader.json"),
            r#"{"pluginOrder":[]}"#
        );
        assert_eq!(
            fs::read_to_string(home.0.join("settings/demo/config.json")).expect("plugin settings"),
            r#"{"count":3}"#
        );
        assert_eq!(
            fs::read(home.0.join("data/demo/state.bin")).expect("plugin data"),
            b"plugin-data"
        );
        let leftovers: Vec<String> = fs::read_dir(&home.0)
            .expect("read homebrew")
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".previous-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "the replaced tree must be removed after a successful restore: {leftovers:?}"
        );
        let mode = fs::metadata(home.0.join("settings/loader.json"))
            .expect("loader metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "restore must preserve the archived file mode");
    }

    #[test]
    fn restore_rejects_a_digest_mismatch() {
        let home = TempDir::new("digest");
        seed_homebrew(&home.0);
        let archive = home.0.join("backup.tar.gz");
        create_backup(&home.0, &archive).expect("create backup");
        let wrong = "0".repeat(64);

        let error = restore_backup(&home.0, &archive, &wrong, None).expect_err("mismatch");
        assert!(
            matches!(error, UpdateError::BackupDigestMismatch { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn backup_refuses_symlinks_that_leave_the_home() {
        let home = TempDir::new("symlink");
        seed_homebrew(&home.0);
        let outside = home.0.join("outside.txt");
        fs::write(&outside, b"secret").expect("outside file");
        std::os::unix::fs::symlink(&outside, home.0.join("settings/escape"))
            .expect("create symlink");
        let archive = home.0.join("backup.tar.gz");

        let error = create_backup(&home.0, &archive).expect_err("symlink must be refused");
        assert!(matches!(error, UpdateError::BackupInvalid(_)), "{error:?}");
        assert!(
            !archive.exists(),
            "a refused backup must not leave an archive"
        );
    }

    #[test]
    fn restore_rejects_a_path_traversal_entry() {
        let home = TempDir::new("traversal");
        fs::create_dir_all(&home.0).expect("home");
        let archive = home.0.join("evil.tar.gz");

        // Build the archive by hand: `Header::set_path` refuses parents, but a hostile archive can
        // still carry one.
        let file = File::create(&archive).expect("create archive");
        let mut builder = Builder::new(GzEncoder::new(file, Compression::default()));
        let manifest = BackupManifest {
            schema: BACKUP_SCHEMA,
            created_unix: 0,
            source: "hostile".to_owned(),
            roots: vec!["settings".to_owned()],
            root_states: vec![BackupRootEntry {
                root: "settings".to_owned(),
                state: BackupRootState::Absent,
            }],
        };
        let body = serde_json::to_vec(&manifest).expect("manifest json");
        let mut header = Header::new_gnu();
        header.set_size(u64::try_from(body.len()).expect("len"));
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, BACKUP_MANIFEST, Cursor::new(body))
            .expect("append manifest");

        let mut evil = Header::new_gnu();
        let name = b"../escape.txt";
        evil.as_old_mut().name[..name.len()].copy_from_slice(name);
        evil.set_size(4);
        evil.set_mode(0o644);
        evil.set_cksum();
        builder.append(&evil, &b"evil"[..]).expect("append evil");
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");

        let bytes = fs::read(&archive).expect("read archive");
        let error =
            restore_backup(&home.0, &archive, &digest(&bytes), None).expect_err("traversal");
        assert!(matches!(error, UpdateError::BackupInvalid(_)), "{error:?}");
        assert!(!home.0.join("escape.txt").exists());
    }

    fn write_test_archive(path: &Path, manifest: &BackupManifest, entries: &[(&str, &[u8])]) {
        let file = File::create(path).expect("create archive");
        let mut builder = Builder::new(GzEncoder::new(file, Compression::default()));
        let body = serde_json::to_vec(manifest).expect("manifest json");
        let mut header = Header::new_gnu();
        header.set_size(u64::try_from(body.len()).expect("len"));
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, BACKUP_MANIFEST, Cursor::new(body))
            .expect("append manifest");
        for (name, data) in entries {
            let mut header = Header::new_gnu();
            header.set_size(u64::try_from(data.len()).expect("len"));
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, *name, Cursor::new(*data))
                .expect("append entry");
        }
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");
    }

    #[test]
    fn restore_rejects_entries_for_absent_or_empty_roots() {
        for state in [BackupRootState::Absent, BackupRootState::Empty] {
            let home = TempDir::new("schema-two-extra");
            fs::create_dir_all(home.0.join("data")).expect("data dir");
            fs::write(home.0.join("data/keep.txt"), b"KEEP").expect("current data");
            let archive = home.0.join("backup.tar.gz");
            let manifest = BackupManifest {
                schema: BACKUP_SCHEMA,
                created_unix: 0,
                source: "hostile".to_owned(),
                roots: vec!["data".to_owned()],
                root_states: vec![BackupRootEntry {
                    root: "data".to_owned(),
                    state,
                }],
            };
            write_test_archive(&archive, &manifest, &[("data/sneaky.txt", b"SNEAKY")]);
            let bytes = fs::read(&archive).expect("read archive");

            let error = restore_backup(&home.0, &archive, &digest(&bytes), None)
                .expect_err("contents for a non-present root must be refused");
            assert!(
                matches!(&error, UpdateError::BackupInvalid(message) if message.contains("archive contains contents")),
                "unexpected error for {state:?}: {error:?}"
            );
            assert_eq!(
                fs::read(home.0.join("data/keep.txt")).expect("current data"),
                b"KEEP"
            );
        }
    }

    #[test]
    fn restore_does_not_report_absent_roots_that_were_already_absent() {
        let home = TempDir::new("absent-unchanged");
        let archive = home.0.join("backup.tar.gz");
        let outcome = create_backup(&home.0, &archive).expect("create backup");

        let restored = restore_backup(&home.0, &archive, &outcome.sha256, None).expect("restore");
        assert!(restored.replaced.is_empty(), "{:?}", restored.replaced);
        assert!(!home.0.join("settings").exists());
        assert!(!home.0.join("data").exists());
    }

    #[test]
    fn recovery_restores_unconfirmed_and_cleans_confirmed_previous_trees() {
        let unconfirmed = TempDir::new("recover-unconfirmed");
        fs::create_dir_all(unconfirmed.0.join(".settings.previous-tx")).expect("previous");
        fs::write(
            unconfirmed.0.join(".settings.previous-tx/loader.json"),
            b"OLD",
        )
        .expect("old settings");
        recover_stale_restore_artifacts(&unconfirmed.0).expect("recover unconfirmed");
        assert_eq!(
            fs::read(unconfirmed.0.join("settings/loader.json")).expect("restored settings"),
            b"OLD"
        );
        assert!(!unconfirmed.0.join(".settings.previous-tx").exists());

        let confirmed = TempDir::new("recover-confirmed");
        fs::create_dir_all(confirmed.0.join("settings")).expect("current settings");
        fs::write(confirmed.0.join("settings/loader.json"), b"NEW").expect("new settings");
        fs::create_dir_all(confirmed.0.join(".settings.previous-tx")).expect("previous");
        fs::write(
            confirmed.0.join(".settings.previous-tx/loader.json"),
            b"OLD",
        )
        .expect("old settings");
        fs::write(confirmed.0.join(".restore-confirm-tx"), b"settings\n").expect("marker");
        recover_stale_restore_artifacts(&confirmed.0).expect("recover confirmed");
        assert_eq!(
            fs::read(confirmed.0.join("settings/loader.json")).expect("kept settings"),
            b"NEW"
        );
        assert!(!confirmed.0.join(".settings.previous-tx").exists());
        assert!(!confirmed.0.join(".restore-confirm-tx").exists());

        let confirmed_remove = TempDir::new("recover-confirmed-remove");
        fs::create_dir_all(confirmed_remove.0.join(".data.previous-tx")).expect("previous");
        fs::write(
            confirmed_remove.0.join(".data.previous-tx/state.bin"),
            b"OLD",
        )
        .expect("old data");
        fs::write(confirmed_remove.0.join(".restore-confirm-tx"), b"data\n").expect("marker");
        recover_stale_restore_artifacts(&confirmed_remove.0).expect("recover confirmed removal");
        assert!(!confirmed_remove.0.join("data").exists());
        assert!(!confirmed_remove.0.join(".data.previous-tx").exists());
    }
    #[test]
    fn recovery_honors_abort_marker_over_confirmation() {
        let home = TempDir::new("recover-aborted-confirm");
        fs::create_dir_all(home.0.join("settings")).expect("current settings");
        fs::write(home.0.join("settings/loader.json"), b"NEW").expect("new settings");
        fs::create_dir_all(home.0.join(".settings.previous-tx")).expect("previous");
        fs::write(home.0.join(".settings.previous-tx/loader.json"), b"OLD").expect("old settings");
        fs::write(home.0.join(".restore-confirm-tx"), b"settings\n").expect("marker");
        fs::write(home.0.join(".restore-abort-tx"), b"aborted\n").expect("abort marker");
        recover_stale_restore_artifacts(&home.0).expect("recover aborted confirmation");
        assert_eq!(
            fs::read(home.0.join("settings/loader.json")).expect("rolled back settings"),
            b"OLD"
        );
        assert!(!home.0.join(".settings.previous-tx").exists());
        assert!(!home.0.join(".restore-confirm-tx").exists());
        assert!(!home.0.join(".restore-abort-tx").exists());
    }

    #[test]
    fn restore_rejects_a_fifo_archive_without_blocking() {
        let home = TempDir::new("fifo");
        fs::create_dir_all(home.0.join("settings")).expect("settings");
        fs::write(home.0.join("settings/loader.json"), b"CURRENT").expect("current");
        let fifo = home.0.join("archive.tar.gz");
        rustix::fs::mkfifoat(CWD, &fifo, rustix::fs::Mode::from_raw_mode(0o600))
            .expect("create fifo");
        let error = restore_backup(&home.0, &fifo, &"0".repeat(64), None)
            .expect_err("fifo must be refused");
        assert!(
            matches!(&error, UpdateError::BackupInvalid(message) if message.contains("not a regular file")),
            "{error:?}"
        );
        assert_eq!(
            fs::read(home.0.join("settings/loader.json")).expect("settings"),
            b"CURRENT"
        );
    }

    #[test]
    fn restore_rejects_a_symlinked_archive() {
        let home = TempDir::new("symlink-archive");
        seed_homebrew(&home.0);
        let archive = home.0.join("backup.tar.gz");
        let outcome = create_backup(&home.0, &archive).expect("create backup");
        let link = home.0.join("linked.tar.gz");
        std::os::unix::fs::symlink(&archive, &link).expect("archive symlink");
        let error = restore_backup(&home.0, &link, &outcome.sha256, None)
            .expect_err("symlinked archive must be refused");
        assert!(matches!(error, UpdateError::Io { .. }), "{error:?}");
    }
}
