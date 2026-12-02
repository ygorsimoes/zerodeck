//! Verified backup and restore of plugin settings and data.
//!
//! The archive is a gzip-compressed tar with a `manifest.json` plus the `settings/` and `data/`
//! trees of the daemon home. Restore verifies the caller-supplied digest, rejects unsafe entries
//! and swaps whole trees atomically, keeping the replaced tree until the swap succeeds.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, Builder, EntryType, Header};
use uuid::Uuid;

use crate::UpdateError;

/// Schema of the backup manifest.
pub const BACKUP_SCHEMA: u32 = 1;
/// Manifest entry stored at the archive root.
pub const BACKUP_MANIFEST: &str = "manifest.json";
/// Maximum compressed archive size accepted by restore and produced by backup.
pub const MAX_BACKUP_BYTES: u64 = 256 * 1024 * 1024;
const BACKUP_ROOTS: [&str; 2] = ["settings", "data"];

/// Metadata stored at the archive root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub schema: u32,
    pub created_unix: u64,
    pub source: String,
    pub roots: Vec<String>,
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
pub fn create_backup(homebrew: &Path, output: &Path) -> Result<BackupOutcome, UpdateError> {
    let homebrew = fs::canonicalize(homebrew).map_err(|source| UpdateError::Io {
        path: homebrew.to_path_buf(),
        source,
    })?;
    let Some(name) = output.file_name() else {
        return Err(UpdateError::BackupInvalid(
            "the output path has no file name".to_owned(),
        ));
    };
    let partial = output.with_file_name(format!("{}.partial", name.to_string_lossy()));

    let file = File::create(&partial).map_err(|source| UpdateError::Io {
        path: partial.clone(),
        source,
    })?;
    let encoder = GzEncoder::new(DigestFile::new(file), Compression::default());
    let mut builder = Builder::new(encoder);

    let manifest = BackupManifest {
        schema: BACKUP_SCHEMA,
        created_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
        source: homebrew.display().to_string(),
        roots: BACKUP_ROOTS.iter().map(|root| (*root).to_owned()).collect(),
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
    for root in BACKUP_ROOTS {
        let dir = homebrew.join(root);
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.file_type().is_dir() => {
                append_tree(&mut builder, &dir, Path::new(root), &mut budget)?;
            }
            Ok(_) => {
                return Err(UpdateError::BackupInvalid(format!(
                    "{} is not a directory",
                    dir.display()
                )));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(UpdateError::Io { path: dir, source });
            }
        }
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
        path: partial.clone(),
        source,
    })?;
    drop(file);
    fs::rename(&partial, output).map_err(|source| UpdateError::Io {
        path: output.to_path_buf(),
        source,
    })?;

    Ok(BackupOutcome {
        path: output.to_path_buf(),
        sha256,
        bytes,
    })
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
    let actual = hash_file(archive)?;
    if actual != expected {
        return Err(UpdateError::BackupDigestMismatch { expected, actual });
    }

    let staging = homebrew.join(format!(".restore-staging-{}", Uuid::new_v4()));
    fs::create_dir(&staging).map_err(|source| UpdateError::Io {
        path: staging.clone(),
        source,
    })?;
    let guard = StagingGuard(staging.clone());
    extract_backup(archive, &staging)?;
    if let Some((uid, gid)) = owner {
        chown_tree(&staging, uid, gid)?;
    }

    let mut replaced = Vec::new();
    for root in BACKUP_ROOTS {
        let staged = staging.join(root);
        if !staged.is_dir() {
            continue;
        }
        swap_tree(&staged, &homebrew.join(root))?;
        replaced.push(root.to_owned());
    }
    replaced.sort_unstable();
    drop(guard);
    Ok(RestoreOutcome { replaced })
}

/// Streams the archive through SHA-256, refusing an oversized file.
fn hash_file(path: &Path) -> Result<String, UpdateError> {
    let mut file = File::open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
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
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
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
            header.set_mode(0o755);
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
            header.set_mode(0o644);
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

/// Extracts the archive into `staging`, accepting only the manifest and `settings/`/`data/` trees.
fn extract_backup(archive_path: &Path, staging: &Path) -> Result<(), UpdateError> {
    let file = File::open(archive_path).map_err(|source| UpdateError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    let mut archive = Archive::new(GzDecoder::new(file));
    let entries = archive.entries().map_err(|source| UpdateError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    let mut seen_manifest = false;
    let mut total = 0u64;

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
            read_manifest(&mut entry, archive_path)?;
            seen_manifest = true;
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
        extract_tree_entry(&mut entry, &normalized, staging, &mut total, archive_path)?;
    }

    if !seen_manifest {
        return Err(UpdateError::BackupInvalid(
            "the archive has no manifest.json".to_owned(),
        ));
    }
    Ok(())
}

fn read_manifest<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    archive_path: &Path,
) -> Result<(), UpdateError> {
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
    if manifest.schema != BACKUP_SCHEMA {
        return Err(UpdateError::BackupInvalid(format!(
            "unsupported manifest schema {}",
            manifest.schema
        )));
    }
    Ok(())
}

fn extract_tree_entry<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    normalized: &Path,
    staging: &Path,
    total: &mut u64,
    archive_path: &Path,
) -> Result<(), UpdateError> {
    let destination = staging.join(normalized);
    match entry.header().entry_type() {
        EntryType::Directory => {
            fs::create_dir_all(&destination).map_err(|source| UpdateError::Io {
                path: destination,
                source,
            })?;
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
                fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            let mut out = File::create(&destination).map_err(|source| UpdateError::Io {
                path: destination.clone(),
                source,
            })?;
            std::io::copy(&mut entry.by_ref().take(size), &mut out).map_err(|source| {
                UpdateError::Io {
                    path: destination,
                    source,
                }
            })?;
        }
        other => {
            return Err(UpdateError::BackupInvalid(format!(
                "unsupported archive entry type {other:?}"
            )));
        }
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

/// Replaces `target` with `staged`, keeping the old tree until the rename succeeds.
fn swap_tree(staged: &Path, target: &Path) -> Result<(), UpdateError> {
    let Some(name) = target.file_name() else {
        return Err(UpdateError::BackupInvalid(
            "the restore target has no file name".to_owned(),
        ));
    };
    let backup = target.with_file_name(format!(
        ".{}.previous-{}",
        name.to_string_lossy(),
        Uuid::new_v4()
    ));
    let existed = target.exists();
    if existed {
        fs::rename(target, &backup).map_err(|source| UpdateError::Io {
            path: target.to_path_buf(),
            source,
        })?;
    }
    if let Err(source) = fs::rename(staged, target) {
        if existed {
            let _ = fs::rename(&backup, target);
        }
        return Err(UpdateError::Io {
            path: target.to_path_buf(),
            source,
        });
    }
    if existed {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(())
}

/// Recursively chowns a restored tree without following symlinks (the archive has none).
fn chown_tree(root: &Path, uid: u32, gid: u32) -> Result<(), UpdateError> {
    std::os::unix::fs::chown(root, Some(uid), Some(gid)).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    let entries = fs::read_dir(root).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?;
        if meta.is_dir() {
            chown_tree(&path, uid, gid)?;
        } else if meta.is_file() {
            std::os::unix::fs::chown(&path, Some(uid), Some(gid)).map_err(|source| {
                UpdateError::Io {
                    path: path.clone(),
                    source,
                }
            })?;
        }
    }
    Ok(())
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
        assert!(
            !home.0.join("settings").join(".previous").exists(),
            "the replaced tree must be removed after a successful restore"
        );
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
}
