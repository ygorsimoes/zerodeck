//! Prepare one authorized plan for the root-owned admin service.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;
use zerodeck_protocol::{AdminAuthorization, AdminOperation, AdminPhase, AdminPlan};

use crate::UpdateError;
use crate::admin::check::check_updates;
use crate::admin::{AdminOperationStore, AdminPlanStore};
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
    let plans = AdminPlanStore::for_state(&state);
    plans.claim(plan_id, unix_now(), require_authorization, |plan| {
        validate_plan_target(root, plan)
    })
}

fn validate_plan_target(root: &Path, plan: &AdminPlan) -> Result<(), UpdateError> {
    if plan.authorization == AdminAuthorization::Unavailable {
        return Err(UpdateError::InvalidApplyRequest(
            "the plan has no usable authorization mechanism".to_owned(),
        ));
    }
    let state = state_store(root).read_optional()?.unwrap_or_default();
    if let Some(from) = &plan.from {
        let Some(host) = &state.host else {
            return Err(UpdateError::InvalidApplyRequest(
                "the installed identity changed after the plan was created".to_owned(),
            ));
        };
        if host.version.to_string() != from.version
            || from
                .digest
                .as_deref()
                .is_some_and(|digest| digest != host.digest.as_str())
        {
            return Err(UpdateError::InvalidApplyRequest(
                "the installed identity changed after the plan was created".to_owned(),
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
    if let Some(target) = &plan.target {
        // A preview target is bound to the signed preview index and an exact target to its signed
        // exact-release descriptor; neither is an input to the channel check.
        let exact = matches!(
            &plan.action,
            zerodeck_protocol::AdminAction::Switch {
                target: zerodeck_protocol::ReleaseTarget::ExactVersion(_)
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
                preview: None,
            }),
            source_generation: None,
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
    fn a_plan_cannot_be_applied_twice() {
        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let plan = write_plan(&dir, AdminAuthorization::CliOnly);
        assert!(prepare_apply(&dir, plan.id, true).is_ok());
        assert!(prepare_apply(&dir, plan.id, true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
