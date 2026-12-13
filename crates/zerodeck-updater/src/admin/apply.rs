//! Prepare one authorized plan for the root-owned admin service.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;
use zerodeck_protocol::{AdminAuthorization, AdminOperation, AdminPhase, AdminPlan};

use crate::UpdateError;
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
    let plan = plans.read_valid(unix_now())?;
    if plan.id != plan_id {
        return Err(UpdateError::MissingApplyRequest);
    }
    if plan.authorization == AdminAuthorization::Unavailable {
        return Err(UpdateError::InvalidApplyRequest(
            "the plan has no usable authorization mechanism".to_owned(),
        ));
    }
    if require_authorization && plan.authorized_at.is_none() {
        return Err(UpdateError::InvalidApplyRequest(
            "the plan has not been authorized outside the Steam page".to_owned(),
        ));
    }
    if !plans.consume(plan_id)? {
        return Err(UpdateError::RequestPending);
    }
    Ok(plan)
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
    use zerodeck_protocol::{ADMIN_SCHEMA, AdminAction, PlannedTarget};

    fn write_plan(root: &Path, authorization: AdminAuthorization) -> AdminPlan {
        std::fs::create_dir_all(root.join("state")).expect("state");
        let now = unix_now();
        let plan = AdminPlan {
            schema: ADMIN_SCHEMA,
            id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            action: AdminAction::Upgrade { channel: None },
            from: None,
            target: Some(PlannedTarget {
                version: "0.2.0".to_owned(),
                channel: Some("stable".to_owned()),
                digest: Some("a".repeat(64)),
                preview: None,
            }),
            authorization,
            created_at: now,
            expires_at: now + 300,
            authorized_at: None,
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
    fn a_plan_cannot_be_applied_twice() {
        let dir = std::env::temp_dir().join(format!("zd-admin-apply-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let plan = write_plan(&dir, AdminAuthorization::CliOnly);
        assert!(prepare_apply(&dir, plan.id, true).is_err());
        assert!(prepare_apply(&dir, plan.id, false).is_ok());
        assert!(prepare_apply(&dir, plan.id, false).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
