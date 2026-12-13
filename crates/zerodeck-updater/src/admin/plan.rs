//! Single-slot store for one typed administrative plan.

use std::path::{Path, PathBuf};

use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;
use zerodeck_protocol::{AdminPlan, validate_admin_plan};

use crate::UpdateError;
use crate::state::StateStore;

/// Root-owned plan file under `<root>/state/admin-plan.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminPlanStore {
    path: PathBuf,
}

impl AdminPlanStore {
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
        Self::new(directory.join("admin-plan.json"))
    }

    /// Returns the backing path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the plan when present.
    pub fn read_optional(&self) -> Result<Option<AdminPlan>, UpdateError> {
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

    /// Reads a plan and checks that its schema, target and expiry are still valid.
    pub fn read_valid(&self, now: u64) -> Result<AdminPlan, UpdateError> {
        let plan = self
            .read_optional()?
            .ok_or(UpdateError::MissingApplyRequest)?;
        validate_admin_plan(&plan, now)
            .map_err(|error| UpdateError::InvalidApplyRequest(error.to_string()))?;
        if plan.consumed {
            return Err(UpdateError::RequestPending);
        }
        Ok(plan)
    }

    /// Writes the plan, refusing to overwrite an unconsumed plan.
    pub fn write(&self, plan: &AdminPlan) -> Result<(), UpdateError> {
        if let Some(existing) = self.read_optional()? {
            let still_valid =
                !existing.consumed && validate_admin_plan(&existing, existing.created_at).is_ok();
            if still_valid && existing.id != plan.id {
                return Err(UpdateError::RequestPending);
            }
        }
        let bytes = serde_json::to_vec_pretty(plan)?;
        atomic_write_mode(&self.path, &bytes, 0o600)?;
        Ok(())
    }

    /// Marks one plan consumed. Does nothing when the plan id no longer matches.
    pub fn consume(&self, id: Uuid) -> Result<bool, UpdateError> {
        let Some(mut plan) = self.read_optional()? else {
            return Ok(false);
        };
        if plan.id != id {
            return Ok(false);
        }
        plan.consumed = true;
        let bytes = serde_json::to_vec_pretty(&plan)?;
        atomic_write_mode(&self.path, &bytes, 0o600)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerodeck_protocol::{
        ADMIN_SCHEMA, AdminAction, AdminAuthorization, PlannedTarget, validate_admin_plan,
    };

    fn sample_plan(expires_at: u64) -> AdminPlan {
        AdminPlan {
            schema: ADMIN_SCHEMA,
            id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            action: AdminAction::Upgrade {
                channel: Some("stable".to_owned()),
            },
            from: None,
            target: Some(PlannedTarget {
                version: "0.2.0".to_owned(),
                channel: Some("stable".to_owned()),
                digest: Some("a".repeat(64)),
                preview: None,
            }),
            authorization: AdminAuthorization::CliOnly,
            created_at: 1_000,
            expires_at,
            authorized_at: None,
            consumed: false,
        }
    }

    fn temp_store() -> (PathBuf, AdminPlanStore) {
        let dir = std::env::temp_dir().join(format!("zd-admin-plan-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let store = AdminPlanStore::new(dir.join("admin-plan.json"));
        (dir, store)
    }

    #[test]
    fn an_unconsumed_plan_blocks_a_second_write_and_expires() {
        let (dir, store) = temp_store();
        let first = sample_plan(1_100);
        store.write(&first).expect("first");
        assert!(store.write(&sample_plan(1_200)).is_err());
        assert!(store.read_valid(1_101).is_err());
        assert!(store.consume(first.id).expect("consume"));
        assert!(store.write(&sample_plan(1_300)).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_consumed_plan_is_not_returned_as_valid() {
        let (dir, store) = temp_store();
        let plan = sample_plan(1_100);
        store.write(&plan).expect("write");
        assert!(store.consume(plan.id).expect("consume"));
        assert!(store.read_valid(1_050).is_err());
        assert!(validate_admin_plan(&plan, 1_050).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
