//! Security-focused integration tests for the QAM administration boundary.
//!
//! These use the public stores and prepare path, so a regression in expiry, single-use consumption
//! or authorization state fails the same way the root service would.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;
use zerodeck_protocol::{ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminPlan, PlannedTarget};
use zerodeck_updater::{AdminPlanStore, StateStore, prepare_apply};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs()
}

fn store(root: &Path) -> AdminPlanStore {
    AdminPlanStore::for_state(&StateStore::new(root.join("state/update.json")))
}

fn plan(created_at: u64, expires_at: u64, authorization: AdminAuthorization) -> AdminPlan {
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
            preview: None,
        }),
        authorization,
        created_at,
        expires_at,
        authorized_at: None,
        consumed: false,
    }
}

fn temp_root(label: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("zd-admin-security-{label}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(root.join("state")).expect("state");
    root
}

#[test]
fn an_expired_plan_is_rejected_before_consumption() {
    let root = temp_root("expired");
    let current = now();
    let plan = plan(
        current.saturating_sub(600),
        current.saturating_sub(1),
        AdminAuthorization::CliOnly,
    );
    store(&root).write(&plan).expect("write");
    assert!(prepare_apply(&root, plan.id, true).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_plan_cannot_be_consumed_twice() {
    let root = temp_root("twice");
    let current = now();
    let mut plan = plan(current, current + 300, AdminAuthorization::Polkit);
    plan.authorized_at = Some(current);
    store(&root).write(&plan).expect("write");
    assert!(prepare_apply(&root, plan.id, true).is_ok());
    assert!(prepare_apply(&root, plan.id, true).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_unavailable_authorization_is_rejected() {
    let root = temp_root("unavailable");
    let current = now();
    let plan = plan(current, current + 300, AdminAuthorization::Unavailable);
    store(&root).write(&plan).expect("write");
    assert!(prepare_apply(&root, plan.id, true).is_err());
    let _ = std::fs::remove_dir_all(root);
}
