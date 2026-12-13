//! Persisted progress for the current QAM administration operation.

use std::path::{Path, PathBuf};

use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;
use zerodeck_protocol::AdminOperation;

use crate::UpdateError;
use crate::state::StateStore;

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
