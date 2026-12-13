//! Prepare one authorized plan for the root-owned admin service.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;
use zerodeck_protocol::{AdminAuthorization, AdminOperation, AdminPhase, AdminPlan};

use crate::UpdateError;
use crate::admin::check::{check_updates, installed_identity};
use crate::admin::{AdminOperationStore, AdminPlanStore, lock_admin_execution};
use crate::state::StateStore;

fn state_store(root: &Path) -> StateStore {
    StateStore::new(root.join("state/update.json"))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Validates and consumes one plan. A second call cannot execute the same plan again.
///
/// `require_authorization` is true for the daemon-triggered root service. It requires an external
/// authorizer to have recorded `authorized_at`; the operator-run CLI may pass false.
pub fn prepare_apply(
    root: &Path,
    plan_id: Uuid,
    require_authorization: bool,
) -> Result<AdminPlan, UpdateError> {
    let state = state_store(root);
    let _execution = lock_admin_execution(&state)?;
    let now = unix_now();
    let operations = AdminOperationStore::for_state(&state);
    if operations.active(now)?.is_some() {
        return Err(UpdateError::RequestPending);
    }
    let plans = AdminPlanStore::for_state(&state);
    let candidate = plans.read_valid(now)?;
    if candidate.id != plan_id {
        return Err(UpdateError::MissingApplyRequest);
    }
    validate_plan_target(root, &candidate)?;
    // Reserve the operation before consuming the plan. If the process dies after this write, the
    // lease expires and the still-unconsumed plan can be retried; the inverse order left a window
    // with a consumed plan and no live operation.
    let operation = operation_for(&candidate, AdminPhase::Applying, None);
    operations.write(&operation)?;
    match plans.claim(plan_id, now, require_authorization, |plan| {
        validate_plan_target(root, plan)
    }) {
        Ok(plan) => Ok(plan),
        Err(error) => {
            let _ = operations.remove();
            Err(error)
        }
    }
}

fn validate_plan_target(root: &Path, plan: &AdminPlan) -> Result<(), UpdateError> {
    if plan.authorization == AdminAuthorization::Unavailable {
        return Err(UpdateError::InvalidApplyRequest(
            "the plan has no usable authorization mechanism".to_owned(),
        ));
    }
    let state = state_store(root).read_optional()?.unwrap_or_default();
    if let Some(from) = &plan.from {
        let active = installed_identity(root, &state)?.ok_or_else(|| {
            UpdateError::InvalidApplyRequest(
                "the confirmed generation disappeared after the plan was created".to_owned(),
            )
        })?;
        if active.version != from.version
            || active.build_id != from.build_id
            || active.digest != from.digest
        {
            return Err(UpdateError::InvalidApplyRequest(
                "the confirmed generation changed after the plan was created".to_owned(),
            ));
        }
    }
    if let Some(source) = &plan.source_generation {
        let actual = state
            .preview
            .as_ref()
            .map_or_else(
                || state.rollback_target.as_ref(),
                |preview| Some(&preview.digest),
            )
            .map(ToString::to_string);
        if actual.as_deref() != Some(source.as_str()) {
            return Err(UpdateError::InvalidApplyRequest(
                "the rollback source changed after the plan was created".to_owned(),
            ));
        }
    }
    if let Some(anchor) = &plan.source_anchor {
        let actual = state
            .preview
            .as_ref()
            .and_then(|preview| preview.anchor.as_ref())
            .map(|anchor| anchor.generation.to_string());
        if actual.as_deref() != Some(anchor.as_str()) {
            return Err(UpdateError::InvalidApplyRequest(
                "the preview anchor changed after the plan was created".to_owned(),
            ));
        }
    }
    if let Some(target) = &plan.target {
        // A preview target is bound to the signed preview index and an exact target to its signed
        // exact-release descriptor; neither is an input to the channel check.
        let exact = matches!(
            &plan.action,
            zerodeck_protocol::AdminAction::Switch {
                target: zerodeck_protocol::ReleaseTarget::ExactVersion { .. }
            }
        );
        if target.preview.is_none() && !exact {
            let update = check_updates(root)?.update;
            let available = update.available.ok_or_else(|| {
                UpdateError::InvalidApplyRequest("the signed update target disappeared".to_owned())
            })?;
            if available.version != target.version
                || target.digest.as_deref() != Some(available.digest.as_str())
            {
                return Err(UpdateError::InvalidApplyRequest(
                    "the signed update target changed after the plan was created".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

/// Chooses where a terminal operation record belongs.
///
/// An uninstall moves the root; writing to the old path would recreate the installation directory
/// through `atomic_write_mode`. The retained tree is the only safe audit location, and a no-op
/// uninstall has no directory left to write to.
#[must_use]
pub fn terminal_operation_path(
    root: &Path,
    plan: &AdminPlan,
    retained: Option<&Path>,
) -> Option<std::path::PathBuf> {
    if plan.action == zerodeck_protocol::AdminAction::Uninstall {
        if let Some(retained) = retained {
            return Some(retained.join("state/admin-operation.json"));
        }
        // A failed uninstall that never reached the move can still record its result. A successful
        // one has no state directory left, so this never recreates the installation root.
        return root
            .join("state")
            .is_dir()
            .then(|| root.join("state/admin-operation.json"));
    }
    Some(root.join("state/admin-operation.json"))
}

/// Creates the persisted operation record for a plan.
#[must_use]
pub fn operation_for(plan: &AdminPlan, phase: AdminPhase, progress: Option<u8>) -> AdminOperation {
    AdminOperation {
        schema: zerodeck_protocol::ADMIN_SCHEMA,
        id: plan.operation_id,
        plan_id: plan.id,
        action: plan.action.clone(),
        phase,
        progress,
        message: None,
        started_at: unix_now(),
        finished_at: None,
        error: None,
    }
}

/// Writes the current operation phase for the QAM to observe after a restart.
pub fn record_operation(root: &Path, operation: &AdminOperation) -> Result<(), UpdateError> {
    AdminOperationStore::for_state(&state_store(root)).write(operation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerodeck_protocol::{ADMIN_SCHEMA, AdminAction};

    fn write_plan(root: &Path, authorization: AdminAuthorization) -> AdminPlan {
        std::fs::create_dir_all(root.join("state")).expect("state");
        let now = unix_now();
        let plan = AdminPlan {
            schema: ADMIN_SCHEMA,
            id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            action: AdminAction::Uninstall,
            from: None,
            target: None,
            source_generation: None,
            source_anchor: None,
            authorization,
            created_at: now,
            expires_at: now + 300,
            authorized_at: Some(now),
            consumed: false,
        };
        AdminPlanStore::for_state(&state_store(root))
            .write(&plan)
            .expect("write");
        plan
    }

    #[test]
    fn an_unavailable_authorization_is_rejected() {
        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let plan = write_plan(&dir, AdminAuthorization::Unavailable);
        assert!(prepare_apply(&dir, plan.id, true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_changed_signed_target_is_rejected_before_consumption() {
        use zerodeck_protocol::PlannedTarget;
        use zerodeck_protocol::update::{
            AvailableUpdate, UPDATE_STATUS_SCHEMA, UpdateOutcome, UpdateStatus,
        };

        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("state");
        let now = unix_now();
        crate::update_check::check_store(&dir)
            .write(&UpdateStatus {
                schema: UPDATE_STATUS_SCHEMA,
                checked_at: now,
                channel: "stable".to_owned(),
                outcome: UpdateOutcome::Available,
                available: Some(AvailableUpdate {
                    version: "0.2.0".to_owned(),
                    digest: "a".repeat(64),
                    channel: "stable".to_owned(),
                }),
                valid_until: Some(now + 300),
                failure: None,
            })
            .expect("check");
        let plan = AdminPlan {
            schema: ADMIN_SCHEMA,
            id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            action: AdminAction::Upgrade {
                channel: Some("stable".to_owned()),
            },
            from: None,
            target: Some(PlannedTarget {
                version: "0.3.0".to_owned(),
                channel: Some("stable".to_owned()),
                digest: Some("b".repeat(64)),
                host_digest: None,
                preview: None,
            }),
            source_generation: None,
            source_anchor: None,
            authorization: AdminAuthorization::CliOnly,
            created_at: now,
            expires_at: now + 300,
            authorized_at: Some(now),
            consumed: false,
        };
        let store = AdminPlanStore::for_state(&state_store(&dir));
        store.write(&plan).expect("write");
        assert!(prepare_apply(&dir, plan.id, true).is_err());
        assert!(store.read_valid(now).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_uninstall_never_writes_into_the_removed_root() {
        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("state");
        let plan = write_plan(&dir, AdminAuthorization::CliOnly);
        let retained = dir.join("retained");
        assert_eq!(
            terminal_operation_path(&dir, &plan, Some(&retained)),
            Some(retained.join("state/admin-operation.json"))
        );
        std::fs::remove_dir_all(dir.join("state")).expect("remove state");
        assert_eq!(terminal_operation_path(&dir, &plan, None), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prepare_apply_reserves_the_operation_before_execution() {
        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("state");
        let plan = write_plan(&dir, AdminAuthorization::CliOnly);
        prepare_apply(&dir, plan.id, true).expect("prepare");
        let operation = AdminOperationStore::for_state(&state_store(&dir))
            .read_optional()
            .expect("read")
            .expect("reserved operation");
        assert_eq!(operation.plan_id, plan.id);
        assert_eq!(operation.phase, AdminPhase::Applying);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_plan_cannot_be_applied_twice() {
        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let plan = write_plan(&dir, AdminAuthorization::CliOnly);
        assert!(prepare_apply(&dir, plan.id, true).is_ok());
        assert!(prepare_apply(&dir, plan.id, true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
