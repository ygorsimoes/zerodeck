//! Single-slot store for one typed administrative plan.

use std::path::{Path, PathBuf};

use uuid::Uuid;
use zerodeck_platform::{MaintenanceLock, atomic_write_mode};
use zerodeck_protocol::{AdminPlan, validate_admin_plan};

use crate::UpdateError;
use crate::state::StateStore;

/// Root-owned plan file under `<root>/state/admin-plan.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminPlanStore {
    path: PathBuf,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Cross-process lock that makes plan creation and the claim/operation reservation one decision.
///
/// `admin-plan.lock` only protects the plan file; `admin-operation.json` is a second file. Every
/// writer that can move the single administrative slot takes this lock first.
pub fn lock_admin_execution(state: &StateStore) -> Result<MaintenanceLock, UpdateError> {
    let path = AdminPlanStore::for_state(state)
        .path()
        .with_extension("execution.lock");
    MaintenanceLock::try_exclusive(&path).map_err(|source| UpdateError::Io { path, source })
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

    fn lock(&self) -> Result<MaintenanceLock, UpdateError> {
        let path = self.path.with_extension("lock");
        MaintenanceLock::try_exclusive(&path).map_err(|source| UpdateError::Io { path, source })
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

    /// Writes the plan, refusing to overwrite an unconsumed, unexpired plan.
    ///
    /// An expired or consumed plan is replaceable: the single slot must not wedge the QAM after a
    /// missed prompt. The caller's plan is validated against the same clock used for the check.
    pub fn write(&self, plan: &AdminPlan) -> Result<(), UpdateError> {
        let _guard = self.lock()?;
        let now = unix_now();
        validate_admin_plan(plan, now)
            .map_err(|error| UpdateError::InvalidApplyRequest(error.to_string()))?;
        if let Some(existing) = self.read_optional()? {
            let still_valid = !existing.consumed && validate_admin_plan(&existing, now).is_ok();
            if still_valid && existing.id != plan.id {
                return Err(UpdateError::RequestPending);
            }
        }
        self.write_unlocked(plan)
    }

    fn write_unlocked(&self, plan: &AdminPlan) -> Result<(), UpdateError> {
        let bytes = serde_json::to_vec_pretty(plan)?;
        atomic_write_mode(&self.path, &bytes, 0o600)?;
        Ok(())
    }

    /// Marks one plan consumed under the plan lock. A consumed plan is never returned as valid.
    pub fn consume(&self, id: Uuid) -> Result<bool, UpdateError> {
        let _guard = self.lock()?;
        let Some(mut plan) = self.read_optional()? else {
            return Ok(false);
        };
        if plan.id != id || plan.consumed {
            return Ok(false);
        }
        plan.consumed = true;
        self.write_unlocked(&plan)?;
        Ok(true)
    }

    /// Records an external approval for one unexpired, unconsumed plan.
    ///
    /// Authorization is a separate locked mutation so a concurrent consume can never resurrect a
    /// plan or attach approval to a replacement.
    pub fn authorize(&self, id: Uuid, now: u64) -> Result<AdminPlan, UpdateError> {
        let _guard = self.lock()?;
        let mut plan = self
            .read_optional()?
            .ok_or(UpdateError::MissingApplyRequest)?;
        if plan.id != id {
            return Err(UpdateError::MissingApplyRequest);
        }
        if plan.consumed {
            return Err(UpdateError::RequestPending);
        }
        validate_admin_plan(&plan, now)
            .map_err(|error| UpdateError::InvalidApplyRequest(error.to_string()))?;
        if plan.authorization == zerodeck_protocol::AdminAuthorization::Unavailable {
            return Err(UpdateError::InvalidApplyRequest(
                "no administrative authorization mechanism is available".to_owned(),
            ));
        }
        plan.authorized_at = Some(now);
        self.write_unlocked(&plan)?;
        Ok(plan)
    }

    /// Removes one unconsumed plan so the operator can create a fresh one.
    ///
    /// Returns `false` when the id does not match or the plan was already consumed; the caller
    /// must not report a cancellation that did not happen.
    pub fn cancel(&self, id: Uuid) -> Result<bool, UpdateError> {
        let _guard = self.lock()?;
        let Some(plan) = self.read_optional()? else {
            return Ok(false);
        };
        if plan.id != id || plan.consumed {
            return Ok(false);
        }
        std::fs::remove_file(&self.path).map_err(|source| UpdateError::Io {
            path: self.path.clone(),
            source,
        })?;
        Ok(true)
    }

    /// Atomically validates, externally authorizes and consumes one plan.
    ///
    /// The callback runs while the plan lock is held, so the target cannot change between the
    /// target check and the single-use transition.
    pub fn claim<F>(
        &self,
        id: Uuid,
        now: u64,
        require_authorization: bool,
        validate: F,
    ) -> Result<AdminPlan, UpdateError>
    where
        F: FnOnce(&AdminPlan) -> Result<(), UpdateError>,
    {
        let _guard = self.lock()?;
        let mut plan = self
            .read_optional()?
            .ok_or(UpdateError::MissingApplyRequest)?;
        if plan.id != id || plan.consumed {
            return Err(UpdateError::RequestPending);
        }
        validate_admin_plan(&plan, now)
            .map_err(|error| UpdateError::InvalidApplyRequest(error.to_string()))?;
        if require_authorization && plan.authorized_at.is_none() {
            return Err(UpdateError::InvalidApplyRequest(
                "the plan has not been authorized outside the Steam page".to_owned(),
            ));
        }
        validate(&plan)?;
        plan.consumed = true;
        self.write_unlocked(&plan)?;
        Ok(plan)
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
                host_digest: None,
                preview: None,
            }),
            source_generation: None,
            source_anchor: None,
            authorization: AdminAuthorization::CliOnly,
            created_at: expires_at.saturating_sub(100),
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
        let now = unix_now();
        let first = sample_plan(now + 100);
        store.write(&first).expect("first");
        assert!(store.write(&sample_plan(now + 200)).is_err());
        assert!(store.read_valid(now + 101).is_err());
        assert!(store.consume(first.id).expect("consume"));
        assert!(store.write(&sample_plan(now + 300)).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_expired_plan_is_replaceable() {
        let (dir, store) = temp_store();
        let now = unix_now();
        let expired = sample_plan(now.saturating_sub(1));
        std::fs::write(
            store.path(),
            serde_json::to_vec(&expired).expect("serialize expired"),
        )
        .expect("seed expired");
        assert!(store.write(&sample_plan(now + 300)).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn authorization_is_a_separate_locked_transition() {
        let (dir, store) = temp_store();
        let now = unix_now();
        let plan = sample_plan(now + 100);
        store.write(&plan).expect("write");
        let authorized = store.authorize(plan.id, now).expect("authorize");
        assert_eq!(authorized.authorized_at, Some(now));
        assert!(store.cancel(plan.id).expect("cancel"));
        assert!(!store.cancel(plan.id).expect("already gone"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_claim_does_not_consume_the_plan() {
        let (dir, store) = temp_store();
        let now = unix_now();
        let plan = sample_plan(now + 100);
        store.write(&plan).expect("write");
        let error = store
            .claim(plan.id, now, false, |_| {
                Err(UpdateError::InvalidApplyRequest("changed".to_owned()))
            })
            .expect_err("claim must fail");
        assert!(matches!(error, UpdateError::InvalidApplyRequest(_)));
        assert!(store.read_valid(now).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_consumed_plan_cannot_be_authorized_or_cancelled() {
        let (dir, store) = temp_store();
        let now = unix_now();
        let plan = sample_plan(now + 100);
        store.write(&plan).expect("write");
        assert!(store.consume(plan.id).expect("consume"));
        assert!(store.authorize(plan.id, now).is_err());
        assert!(!store.cancel(plan.id).expect("cancel"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_consumed_plan_is_not_returned_as_valid() {
        let (dir, store) = temp_store();
        let now = unix_now();
        let plan = sample_plan(now + 100);
        store.write(&plan).expect("write");
        assert!(store.consume(plan.id).expect("consume"));
        assert!(store.read_valid(now + 50).is_err());
        assert!(validate_admin_plan(&plan, now + 50).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
