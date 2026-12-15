//! Durable recovery journal for state-changing transactions.
//!
//! The journal is written before the first active mutation. Every entry names the exact file and
//! its backup. A transaction that reaches `committing` writes the same id to `state/last-committed`;
//! recovery restores backups unless that marker matches. The monotonic trust state is deliberately
//! never listed, so rollback can never rewind a channel sequence or preview revocation.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;

use crate::UpdateError;

/// Journal schema.
pub const JOURNAL_SCHEMA: u32 = 1;
/// Journal file under `state/`.
pub const JOURNAL_FILE: &str = "recovery-journal.json";
/// Commit marker under `state/`.
pub const COMMIT_MARKER_FILE: &str = "last-committed";
const MAX_JOURNAL_BYTES: u64 = 1024 * 1024;

/// Journal lifecycle phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalPhase {
    /// Mutations may be in progress; recovery restores every backup.
    Mutating,
    /// The transaction id has been committed to the new state; recovery keeps it.
    Committing,
}

/// One file to restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    /// Absolute target path.
    pub path: PathBuf,
    /// Absolute backup path.
    pub backup: PathBuf,
    /// File mode to restore.
    pub mode: u32,
    /// Whether the target existed before the transaction.
    #[serde(default = "default_existed")]
    pub existed: bool,
    /// Whether the target is a directory (copied recursively).
    #[serde(default)]
    pub directory: bool,
}

fn default_existed() -> bool {
    true
}

/// Durable journal for one transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryJournal {
    /// Schema.
    pub schema: u32,
    /// Transaction id.
    pub transaction_id: Uuid,
    /// Journal phase.
    pub phase: JournalPhase,
    /// Unix creation time.
    pub created_at: u64,
    /// Files to restore.
    pub backups: Vec<BackupEntry>,
}

impl RecoveryJournal {
    /// Path of the journal under `root`.
    #[must_use]
    pub fn path(root: &Path) -> PathBuf {
        root.join("state").join(JOURNAL_FILE)
    }

    /// Path of the commit marker under `root`.
    #[must_use]
    pub fn marker_path(root: &Path) -> PathBuf {
        root.join("state").join(COMMIT_MARKER_FILE)
    }

    /// Reads a journal, if one exists.
    pub fn read(root: &Path) -> Result<Option<Self>, UpdateError> {
        let path = Self::path(root);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(UpdateError::Io { path, source }),
        };
        if metadata.len() > MAX_JOURNAL_BYTES {
            return Err(UpdateError::BackupInvalid(
                "recovery journal is too large".to_owned(),
            ));
        }
        let bytes = fs::read(&path).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?;
        let journal: Self = serde_json::from_slice(&bytes)?;
        if journal.schema != JOURNAL_SCHEMA {
            return Err(UpdateError::UnsupportedSchema(journal.schema));
        }
        Ok(Some(journal))
    }

    /// Writes the journal atomically.
    pub fn write(&self, root: &Path) -> Result<(), UpdateError> {
        if self.schema != JOURNAL_SCHEMA {
            return Err(UpdateError::UnsupportedSchema(self.schema));
        }
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        atomic_write_mode(&Self::path(root), &bytes, 0o600)?;
        Ok(())
    }

    /// Writes the commit marker for this transaction.
    pub fn mark_committed(&self, root: &Path) -> Result<(), UpdateError> {
        atomic_write_mode(
            &Self::marker_path(root),
            format!("{}\n", self.transaction_id).as_bytes(),
            0o600,
        )?;
        Ok(())
    }

    /// Begins a transaction, backing up `paths` before any mutation.
    pub fn begin(
        root: &Path,
        transaction_id: Uuid,
        paths: &[PathBuf],
    ) -> Result<Self, UpdateError> {
        if let Some(existing) = Self::read(root)? {
            if !existing.is_committed(root) {
                return Err(UpdateError::BackupInvalid(
                    "a recovery journal is already active".to_owned(),
                ));
            }
            if let Err(error) = existing.finish(root) {
                eprintln!("zerodeck: previous committed transaction cleanup pending: {error}");
            }
        }
        let directory = root.join("state/recovery").join(transaction_id.to_string());
        fs::create_dir_all(&directory).map_err(|source| UpdateError::Io {
            path: directory.clone(),
            source,
        })?;
        let mut backups = Vec::new();
        for (index, path) in paths.iter().enumerate() {
            if !path.is_absolute()
                || path
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                return Err(UpdateError::BackupInvalid(format!(
                    "journal path is not normalized: {}",
                    path.display()
                )));
            }
            let backup = directory.join(format!("{index}.backup"));
            let mut existed = true;
            let mode = match fs::metadata(path) {
                Ok(metadata) => {
                    if metadata.is_dir() {
                        copy_tree(path, &backup)?;
                    } else {
                        fs::copy(path, &backup).map_err(|source| UpdateError::Io {
                            path: backup.clone(),
                            source,
                        })?;
                        sync_file(&backup)?;
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt as _;
                        metadata.permissions().mode() & 0o777
                    }
                    #[cfg(not(unix))]
                    {
                        let _ = metadata;
                        0o600
                    }
                }
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                    existed = false;
                    let mut file = fs::File::create(&backup).map_err(|source| UpdateError::Io {
                        path: backup.clone(),
                        source,
                    })?;
                    file.write_all(b"").map_err(|source| UpdateError::Io {
                        path: backup.clone(),
                        source,
                    })?;
                    file.sync_all().map_err(|source| UpdateError::Io {
                        path: backup.clone(),
                        source,
                    })?;
                    0o600
                }
                Err(source) => {
                    return Err(UpdateError::Io {
                        path: path.clone(),
                        source,
                    });
                }
            };
            backups.push(BackupEntry {
                path: path.clone(),
                backup,
                mode,
                existed,
                directory: fs::metadata(path).is_ok_and(|metadata| metadata.is_dir()),
            });
        }
        let journal = Self {
            schema: JOURNAL_SCHEMA,
            transaction_id,
            phase: JournalPhase::Mutating,
            created_at: now(),
            backups,
        };
        journal.write(root)?;
        Ok(journal)
    }

    /// Moves the journal to `committing` before the durable state commit.
    pub fn committing(&self, root: &Path) -> Result<Self, UpdateError> {
        let mut next = self.clone();
        next.phase = JournalPhase::Committing;
        next.write(root)?;
        Ok(next)
    }

    /// Removes the journal and its retained backup directory.
    ///
    /// A cleanup failure leaves the committed journal in place so recovery can retry it; callers
    /// must treat a committed transaction with pending cleanup as success plus a warning.
    pub fn finish(self, root: &Path) -> Result<(), UpdateError> {
        let directory = root
            .join("state/recovery")
            .join(self.transaction_id.to_string());
        match fs::remove_dir_all(&directory) {
            Ok(()) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(UpdateError::Io {
                    path: directory,
                    source,
                });
            }
        }
        match fs::remove_file(Self::path(root)) {
            Ok(()) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(UpdateError::Io {
                    path: Self::path(root),
                    source,
                });
            }
        }
        sync_directory(&root.join("state"))?;
        Ok(())
    }

    /// Whether the commit marker names this transaction.
    #[must_use]
    pub fn is_committed(&self, root: &Path) -> bool {
        fs::read_to_string(Self::marker_path(root))
            .is_ok_and(|value| value.trim() == self.transaction_id.to_string())
    }

    /// Restores every backup and removes the journal.
    ///
    /// Restored state is the result of this operation even when removing the retained backups or
    /// the journal itself fails; a cleanup failure leaves the journal for a later retry.
    pub fn restore(&self, root: &Path) -> Result<(), UpdateError> {
        if self.is_committed(root) {
            if let Err(error) = self.clone().finish(root) {
                eprintln!("zerodeck: committed transaction cleanup pending: {error}");
            }
            return Ok(());
        }
        for entry in &self.backups {
            if !entry.backup.starts_with(root) {
                return Err(UpdateError::BackupInvalid(
                    "recovery journal backup is outside the update root".to_owned(),
                ));
            }
            if !entry.existed {
                let is_directory = entry.directory
                    || fs::symlink_metadata(&entry.path).is_ok_and(|metadata| metadata.is_dir());
                let removed = if is_directory {
                    fs::remove_dir_all(&entry.path)
                } else {
                    fs::remove_file(&entry.path)
                };
                match removed {
                    Ok(()) => {}
                    Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
                    Err(source) => {
                        return Err(UpdateError::Io {
                            path: entry.path.clone(),
                            source,
                        });
                    }
                }
                continue;
            }
            if let Some(parent) = entry.path.parent() {
                fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            if entry.directory {
                let _ = fs::remove_dir_all(&entry.path);
                copy_tree(&entry.backup, &entry.path)?;
            } else {
                fs::copy(&entry.backup, &entry.path).map_err(|source| UpdateError::Io {
                    path: entry.path.clone(),
                    source,
                })?;
                sync_file(&entry.path)?;
            }
            if let Some(parent) = entry.path.parent() {
                sync_directory(parent)?;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(&entry.path, fs::Permissions::from_mode(entry.mode)).map_err(
                    |source| UpdateError::Io {
                        path: entry.path.clone(),
                        source,
                    },
                )?;
            }
        }
        if let Err(error) = self.clone().finish(root) {
            eprintln!("zerodeck: state restored; recovery cleanup pending: {error}");
        }
        Ok(())
    }
}

fn sync_file(path: &Path) -> Result<(), UpdateError> {
    fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })
}

fn sync_directory(path: &Path) -> Result<(), UpdateError> {
    fs::File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), UpdateError> {
    fs::create_dir_all(to).map_err(|source| UpdateError::Io {
        path: to.to_path_buf(),
        source,
    })?;
    for entry in fs::read_dir(from).map_err(|source| UpdateError::Io {
        path: from.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: from.to_path_buf(),
            source,
        })?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|source| UpdateError::Io {
            path: entry.path(),
            source,
        })?;
        if !kind.is_file() && !kind.is_dir() {
            return Err(UpdateError::BackupInvalid(
                "links and special files cannot be journaled".into(),
            ));
        }
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|source| UpdateError::Io {
                path: target.clone(),
                source,
            })?;
            sync_file(&target)?;
        }
    }
    sync_directory(to)?;
    Ok(())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::{JournalPhase, RecoveryJournal};
    use uuid::Uuid;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("zerodeck-journal-{label}-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn restores_backups_unless_the_transaction_committed() {
        let root = Temp::new("restore");
        let state = root.0.join("state/update.json");
        std::fs::create_dir_all(state.parent().expect("state")).expect("state dir");
        std::fs::write(&state, b"old").expect("old");
        let journal = RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
            .expect("begin");
        std::fs::write(&state, b"new").expect("new");
        journal.restore(&root.0).expect("restore");
        assert_eq!(std::fs::read(&state).expect("read"), b"old");
        assert!(
            RecoveryJournal::read(&root.0)
                .expect("read journal")
                .is_none()
        );
    }

    #[test]
    fn restore_cleanup_failure_keeps_restored_state_and_reports_success() {
        use std::os::unix::fs::PermissionsExt as _;
        if rustix::process::geteuid().as_raw() == 0 {
            return;
        }
        let root = Temp::new("restore-cleanup");
        let state = root.0.join("state/update.json");
        std::fs::create_dir_all(state.parent().expect("state")).expect("state dir");
        std::fs::write(&state, b"old").expect("old");
        let journal = RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
            .expect("begin");
        std::fs::write(&state, b"new").expect("new");
        let recovery = root.0.join("state/recovery");
        std::fs::set_permissions(&recovery, std::fs::Permissions::from_mode(0o555))
            .expect("block cleanup");
        journal
            .restore(&root.0)
            .expect("restored state must not be reported as a rollback failure");
        assert_eq!(std::fs::read(&state).expect("state"), b"old");
        assert!(
            RecoveryJournal::read(&root.0).expect("journal").is_some(),
            "the cleanup-pending journal remains for a later retry"
        );
        std::fs::set_permissions(&recovery, std::fs::Permissions::from_mode(0o755))
            .expect("restore permissions");
    }

    #[test]
    fn begin_replaces_a_committed_journal_with_pending_cleanup() {
        let root = Temp::new("committed-replace");
        let state = root.0.join("state/update.json");
        std::fs::create_dir_all(state.parent().expect("state")).expect("state dir");
        std::fs::write(&state, b"old").expect("old");
        let journal = RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
            .expect("begin");
        let transaction = journal.transaction_id;
        let journal = journal.committing(&root.0).expect("committing");
        journal.clone().mark_committed(&root.0).expect("marker");
        let backup_dir = root.0.join("state/recovery").join(transaction.to_string());
        std::fs::remove_dir_all(&backup_dir).expect("remove backup dir");
        std::fs::write(&backup_dir, b"blocker").expect("blocker");

        let next = RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
            .expect("a committed cleanup-pending journal must not block a new transaction");
        assert_ne!(next.transaction_id, transaction);
        std::fs::remove_file(&backup_dir).expect("remove blocker");
    }

    #[test]
    fn cleanup_failure_keeps_the_committed_journal_for_a_retry() {
        let root = Temp::new("cleanup-failure");
        let state = root.0.join("state/update.json");
        std::fs::create_dir_all(state.parent().expect("state")).expect("state dir");
        std::fs::write(&state, b"old").expect("old");
        let journal = RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
            .expect("begin");
        let transaction = journal.transaction_id;
        let journal = journal.committing(&root.0).expect("committing");
        journal.clone().mark_committed(&root.0).expect("marker");
        std::fs::write(&state, b"new").expect("new");

        let backup_dir = root.0.join("state/recovery").join(transaction.to_string());
        std::fs::remove_dir_all(&backup_dir).expect("remove backup dir");
        std::fs::write(&backup_dir, b"cleanup blocker").expect("blocker");
        let error = journal
            .clone()
            .finish(&root.0)
            .expect_err("cleanup failure must be reported");
        assert!(matches!(error, super::UpdateError::Io { .. }));
        assert!(
            RecoveryJournal::read(&root.0)
                .expect("journal")
                .is_some_and(|journal| journal.is_committed(&root.0)),
            "the committed journal must remain so recovery can retry cleanup"
        );

        std::fs::remove_file(&backup_dir).expect("remove blocker");
        journal.finish(&root.0).expect("retry cleanup");
        assert!(RecoveryJournal::read(&root.0).expect("journal").is_none());
        assert_eq!(std::fs::read(&state).expect("state"), b"new");
    }

    #[test]
    fn a_committed_transaction_is_kept_and_the_journal_is_removed() {
        let root = Temp::new("committed");
        let state = root.0.join("state/update.json");
        std::fs::create_dir_all(state.parent().expect("state")).expect("state dir");
        std::fs::write(&state, b"old").expect("old");
        let mut journal =
            RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
                .expect("begin");
        journal = journal.committing(&root.0).expect("committing");
        assert_eq!(journal.phase, JournalPhase::Committing);
        std::fs::write(&state, b"new").expect("new");
        journal.clone().mark_committed(&root.0).expect("marker");
        journal.restore(&root.0).expect("finish");
        assert_eq!(std::fs::read(&state).expect("read"), b"new");
        assert!(
            RecoveryJournal::read(&root.0)
                .expect("read journal")
                .is_none()
        );
    }

    #[test]
    fn trust_state_is_not_restored_because_it_is_never_listed() {
        let root = Temp::new("trust");
        let state = root.0.join("state/update.json");
        let trust = root.0.join("state/trust.json");
        std::fs::create_dir_all(state.parent().expect("state")).expect("state dir");
        std::fs::write(&state, b"old").expect("old");
        std::fs::write(&trust, b"trust-old").expect("trust");
        let journal = RecoveryJournal::begin(&root.0, Uuid::new_v4(), std::slice::from_ref(&state))
            .expect("begin");
        std::fs::write(&state, b"new").expect("new");
        std::fs::write(&trust, b"trust-new").expect("trust-new");
        journal.restore(&root.0).expect("restore");
        assert_eq!(std::fs::read(&trust).expect("trust"), b"trust-new");
    }
}
