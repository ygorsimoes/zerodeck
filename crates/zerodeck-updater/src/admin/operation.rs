//! Persisted progress for the current QAM administration operation.

use std::path::{Path, PathBuf};

use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;
use zerodeck_protocol::{AdminOperation, AdminPhase};

use crate::UpdateError;
use crate::state::StateStore;

/// An operation that has not reached a terminal phase is considered live for this long. It bounds
/// the case where the root oneshot is killed after recording `Applying` and cannot write a result.
pub const OPERATION_LEASE_SECS: u64 = 900;

fn is_active(phase: AdminPhase) -> bool {
    matches!(
        phase,
        AdminPhase::Checking
            | AdminPhase::Downloading
            | AdminPhase::Verifying
            | AdminPhase::Applying
            | AdminPhase::Reconnecting
    )
}

/// Whether the durable recovery-journal marker names this operation.
///
/// Preview returns reuse the operation id as the journal transaction id. Reading the marker closes
/// the window between `mark_committed` and the admin `last_committed_transaction` write.
fn journal_marker_matches(root: &Path, operation_id: Uuid) -> bool {
    std::fs::read_to_string(crate::journal::RecoveryJournal::marker_path(root))
        .is_ok_and(|value| value.trim() == operation_id.to_string())
}

/// Root-owned operation file under `<root>/state/admin-operation.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminOperationStore {
    path: PathBuf,
}

impl AdminOperationStore {
    /// Creates a store at an explicit path.
    #[must_use]
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
        }
    }

    /// Creates the store next to the persisted update state.
    #[must_use]
    pub fn for_state(state: &StateStore) -> Self {
        let directory = state
            .path()
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Self::new(directory.join("admin-operation.json"))
    }

    /// Returns the backing path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the operation when present.
    pub fn read_optional(&self) -> Result<Option<AdminOperation>, UpdateError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(UpdateError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    /// Reads one operation by id.
    pub fn read(&self, id: Uuid) -> Result<Option<AdminOperation>, UpdateError> {
        Ok(self.read_optional()?.filter(|operation| operation.id == id))
    }

    /// Returns the live operation, converting an expired lease into a terminal failure.
    ///
    /// The lease is the fallback for a killed root oneshot: without it the QAM would show
    /// `Applying` forever and every later mutation would be blocked.
    pub fn active(&self, now: u64) -> Result<Option<AdminOperation>, UpdateError> {
        let Some(mut operation) = self.read_optional()? else {
            return Ok(None);
        };
        if !is_active(operation.phase) {
            return Ok(None);
        }
        // The updater journal is authoritative when it names this operation. A committed
        // transaction is a success even if the oneshot was killed before writing the admin record;
        // a still-pending transaction keeps the operation live even past the lease.
        if let Some(root) = self.path.parent().and_then(Path::parent) {
            let state = crate::state::StateStore::new(root.join("state/update.json"));
            let persisted = state.read_optional().ok().flatten();
            let admin_committed = persisted.as_ref().is_some_and(|persisted| {
                persisted
                    .last_committed_transaction
                    .as_ref()
                    .is_some_and(|id| id == &operation.id)
            });
            if admin_committed || journal_marker_matches(root, operation.id) {
                operation.phase = AdminPhase::Succeeded;
                operation.finished_at = Some(now);
                operation.error = None;
                self.write(&operation)?;
                return Ok(None);
            }
            if persisted
                .as_ref()
                .and_then(|persisted| persisted.pending.as_ref())
                .is_some_and(|pending| pending.id == operation.id)
            {
                return Ok(Some(operation));
            }
        }
        if operation.started_at.saturating_add(OPERATION_LEASE_SECS) <= now {
            operation.phase = AdminPhase::Failed;
            operation.finished_at = Some(now);
            operation.error = Some(
                "the administrative operation lease expired before a terminal result".to_owned(),
            );
            self.write(&operation)?;
            return Ok(None);
        }
        Ok(Some(operation))
    }

    /// Removes the operation file after a failed reservation.
    pub fn remove(&self) -> Result<(), UpdateError> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(UpdateError::Io {
                path: self.path.clone(),
                source,
            }),
        }
    }

    /// Writes the operation atomically with root-only permissions.
    pub fn write(&self, operation: &AdminOperation) -> Result<(), UpdateError> {
        let bytes = serde_json::to_vec_pretty(operation)?;
        atomic_write_mode(&self.path, &bytes, 0o600)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerodeck_protocol::{ADMIN_SCHEMA, AdminAction, AdminPhase};

    fn operation(phase: AdminPhase, progress: Option<u8>) -> AdminOperation {
        AdminOperation {
            schema: ADMIN_SCHEMA,
            id: Uuid::new_v4(),
            plan_id: Uuid::new_v4(),
            action: AdminAction::Upgrade { channel: None },
            phase,
            progress,
            message: None,
            started_at: 1_000,
            finished_at: None,
            error: None,
        }
    }

    #[test]
    fn the_journal_commit_marker_also_wins_over_the_lease() {
        let dir = std::env::temp_dir().join(format!("zd-admin-op-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("dir");
        let path = dir.join("state/admin-operation.json");
        let mut operation = operation(AdminPhase::Applying, None);
        operation.started_at = 1_000;
        AdminOperationStore::new(&path)
            .write(&operation)
            .expect("write");
        std::fs::write(
            crate::journal::RecoveryJournal::marker_path(&dir),
            format!("{}\n", operation.id),
        )
        .expect("marker");
        let store = AdminOperationStore::new(&path);
        assert!(
            store
                .active(1_000 + super::OPERATION_LEASE_SECS)
                .expect("active")
                .is_none()
        );
        let terminal = store.read(operation.id).expect("read").expect("operation");
        assert_eq!(terminal.phase, AdminPhase::Succeeded);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_committed_transaction_wins_over_the_lease() {
        let dir = std::env::temp_dir().join(format!("zd-admin-op-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("dir");
        let path = dir.join("state/admin-operation.json");
        let mut operation = operation(AdminPhase::Applying, None);
        operation.started_at = 1_000;
        AdminOperationStore::new(&path)
            .write(&operation)
            .expect("write");
        let state = crate::state::StateStore::new(dir.join("state/update.json"));
        let mut persisted = crate::state::UpdateState::new();
        persisted.last_committed_transaction = Some(operation.id);
        state.write(&persisted).expect("state");
        let store = AdminOperationStore::new(&path);
        assert!(
            store
                .active(1_000 + super::OPERATION_LEASE_SECS)
                .expect("active")
                .is_none()
        );
        let terminal = store.read(operation.id).expect("read").expect("operation");
        assert_eq!(terminal.phase, AdminPhase::Succeeded);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_expired_lease_becomes_a_terminal_failure() {
        let dir = std::env::temp_dir().join(format!("zd-admin-op-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("admin-operation.json");
        let mut operation = operation(AdminPhase::Applying, None);
        operation.started_at = 1_000;
        AdminOperationStore::new(&path)
            .write(&operation)
            .expect("write");
        let store = AdminOperationStore::new(&path);
        assert!(
            store
                .active(1_000 + super::OPERATION_LEASE_SECS)
                .expect("active")
                .is_none()
        );
        let terminal = store.read(operation.id).expect("read").expect("operation");
        assert_eq!(terminal.phase, AdminPhase::Failed);
        assert!(terminal.error.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_operation_is_only_returned_for_its_own_id() {
        let dir = std::env::temp_dir().join(format!("zd-admin-op-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("admin-operation.json");
        let operation = operation(AdminPhase::Applying, None);
        AdminOperationStore::new(&path)
            .write(&operation)
            .expect("write");
        let store = AdminOperationStore::new(&path);
        assert_eq!(store.read(operation.id).expect("read"), Some(operation));
        assert_eq!(store.read(Uuid::new_v4()).expect("wrong id"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn operation_status_survives_restart() {
        let dir = std::env::temp_dir().join(format!("zd-admin-op-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("admin-operation.json");
        let operation = operation(AdminPhase::Applying, Some(42));
        AdminOperationStore::new(&path)
            .write(&operation)
            .expect("write");
        let read = AdminOperationStore::new(&path)
            .read(operation.id)
            .expect("read");
        assert_eq!(read, Some(operation));
        let _ = std::fs::remove_dir_all(dir);
    }
}
