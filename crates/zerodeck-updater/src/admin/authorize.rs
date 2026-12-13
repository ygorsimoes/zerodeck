//! Effective administrative authorization and single-use approval.

use std::path::Path;

use uuid::Uuid;
use zerodeck_protocol::{AdminAuthorization, AdminPlan};

use crate::UpdateError;
use crate::admin::AdminPlanStore;
use crate::state::StateStore;

fn state_store(root: &Path) -> StateStore {
    StateStore::new(root.join("state/update.json"))
}

/// Reads the deployment-selected authorization mechanism. The safe default is CLI-only.
#[must_use]
pub fn detect_authorization() -> AdminAuthorization {
    match std::env::var("ZERODECK_ADMIN_AUTH").as_deref() {
        Ok("polkit") if std::env::var("ZERODECK_POLKIT_CONFIRMED").as_deref() == Ok("1") => {
            AdminAuthorization::Polkit
        }
        Ok("polkit" | "unavailable") => AdminAuthorization::Unavailable,
        _ => AdminAuthorization::CliOnly,
    }
}

/// Marks one plan authorized by the OS-mediated helper. The helper must run outside the page.
pub fn mark_authorized(root: &Path, plan_id: Uuid, now: u64) -> Result<AdminPlan, UpdateError> {
    let state = state_store(root);
    let store = AdminPlanStore::for_state(&state);
    store.authorize(plan_id, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerodeck_protocol::{ADMIN_SCHEMA, AdminAction, AdminPlan, PlannedTarget};

    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    fn plan(authorization: AdminAuthorization) -> AdminPlan {
        AdminPlan {
            schema: ADMIN_SCHEMA,
            id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            action: AdminAction::Upgrade { channel: None },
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
            authorization,
            created_at: now(),
            expires_at: now() + 300,
            authorized_at: None,
            consumed: false,
        }
    }

    #[test]
    fn an_authorized_plan_records_the_external_approval() {
        let dir = std::env::temp_dir().join(format!("zd-admin-auth-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("state");
        let store = AdminPlanStore::new(dir.join("state/admin-plan.json"));
        let plan = plan(AdminAuthorization::Polkit);
        store.write(&plan).expect("write");
        let authorized_at = now();
        let authorized = mark_authorized(&dir, plan.id, authorized_at).expect("authorize");
        assert_eq!(authorized.authorized_at, Some(authorized_at));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unavailable_mechanism_is_rejected() {
        let dir = std::env::temp_dir().join(format!("zd-admin-auth-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("state");
        let store = AdminPlanStore::new(dir.join("state/admin-plan.json"));
        let plan = plan(AdminAuthorization::Unavailable);
        store.write(&plan).expect("write");
        assert!(mark_authorized(&dir, plan.id, now()).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
