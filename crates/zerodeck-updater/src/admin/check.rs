//! Resolve a typed admin action against the persisted signed check and install state.

use std::path::Path;

use uuid::Uuid;
use zerodeck_protocol::{
    ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminCheckResult, AdminPlan, InstalledIdentity,
    PlannedTarget, PreviewIdentity, ReleaseTarget, validate_admin_action,
};

use crate::UpdateError;
use crate::admin::AdminPlanStore;
use crate::state::StateStore;
use crate::update_check::check_store;

const PLAN_LIFETIME_SECS: u64 = 300;

fn state_store(root: &Path) -> StateStore {
    StateStore::new(root.join("state/update.json"))
}

fn normalize_version(value: &str) -> &str {
    value.strip_prefix('v').unwrap_or(value)
}

fn rejected(message: impl Into<String>) -> UpdateError {
    UpdateError::InvalidApplyRequest(message.into())
}

/// Reads the last signed update check. The daemon performs the network check itself before calling
/// this resolver; the resolver never trusts a page-supplied release.
pub fn check_updates(root: &Path) -> Result<AdminCheckResult, UpdateError> {
    let update = check_store(root)
        .read_optional()?
        .ok_or_else(|| rejected("no signed update check is available"))?;
    Ok(AdminCheckResult {
        update,
        operation: None,
    })
}

fn installed_identity(state: &crate::UpdateState) -> Option<InstalledIdentity> {
    let host = state.host.clone()?;
    Some(InstalledIdentity {
        version: host.version.to_string(),
        build_id: host.digest.to_string(),
        channel: None,
        digest: Some(host.digest.to_string()),
    })
}

fn available_target(
    update: &zerodeck_protocol::update::UpdateStatus,
) -> Result<PlannedTarget, UpdateError> {
    let available = update
        .available
        .clone()
        .ok_or_else(|| rejected("the signed check has no eligible release"))?;
    Ok(PlannedTarget {
        version: available.version,
        channel: Some(available.channel),
        digest: Some(available.digest),
        preview: None,
    })
}

/// Resolves one action into a single-use plan bound to the exact signed destination.
pub fn resolve_admin_plan(
    root: &Path,
    action: AdminAction,
    authorization: AdminAuthorization,
    now: u64,
) -> Result<AdminPlan, UpdateError> {
    validate_admin_action(&action).map_err(|error| rejected(error.to_string()))?;
    let update = check_updates(root)?.update;
    let store = state_store(root);
    let state = store.read_optional()?.unwrap_or_default();
    let target = match &action {
        AdminAction::CheckUpdates { .. } => {
            return Err(rejected("check_updates does not create a plan"));
        }
        AdminAction::Upgrade { channel } => {
            let target = available_target(&update)?;
            if let Some(channel) = channel
                && target.channel.as_deref() != Some(channel.as_str())
            {
                return Err(rejected("the checked release belongs to another channel"));
            }
            Some(target)
        }
        AdminAction::Switch { target } => match target {
            ReleaseTarget::Stable | ReleaseTarget::Beta => Some(available_target(&update)?),
            ReleaseTarget::ExactVersion(version) => {
                let target = available_target(&update)?;
                if normalize_version(&target.version) != normalize_version(version) {
                    return Err(rejected(format!(
                        "version {version} is not the signed eligible release"
                    )));
                }
                Some(target)
            }
            ReleaseTarget::Preview { pr, full } => {
                let session = state
                    .preview
                    .as_ref()
                    .filter(|session| session.pr == *pr)
                    .ok_or_else(|| rejected("the requested preview is not active"))?;
                if *full && session.scope != zerodeck_protocol::PreviewScope::Full {
                    return Err(rejected("the active preview has managed scope"));
                }
                Some(PlannedTarget {
                    version: session.version.clone(),
                    channel: None,
                    digest: Some(session.digest.to_string()),
                    preview: Some(PreviewIdentity {
                        pr: session.pr,
                        commit: session.tested_sha.clone(),
                        scope: session.scope,
                    }),
                })
            }
        },
        AdminAction::Rollback => {
            if state.rollback_target.is_none() {
                return Err(rejected("no rollback generation is retained"));
            }
            None
        }
        AdminAction::Uninstall => None,
    };

    let plan = AdminPlan {
        schema: ADMIN_SCHEMA,
        id: Uuid::new_v4(),
        operation_id: Uuid::new_v4(),
        action,
        from: installed_identity(&state),
        target,
        authorization,
        created_at: now,
        expires_at: now.saturating_add(PLAN_LIFETIME_SECS),
        authorized_at: None,
        consumed: false,
    };
    AdminPlanStore::for_state(&store).write(&plan)?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerodeck_protocol::update::{
        AvailableUpdate, UPDATE_STATUS_SCHEMA, UpdateOutcome, UpdateStatus,
    };

    fn write_check(root: &Path, version: &str) {
        std::fs::create_dir_all(root.join("state")).expect("state");
        let status = UpdateStatus {
            schema: UPDATE_STATUS_SCHEMA,
            checked_at: 1_000,
            channel: "stable".to_owned(),
            outcome: UpdateOutcome::Available,
            available: Some(AvailableUpdate {
                version: version.to_owned(),
                digest: "a".repeat(64),
                channel: "stable".to_owned(),
            }),
            valid_until: Some(9_999_999_999),
            failure: None,
        };
        check_store(root).write(&status).expect("check");
    }

    #[test]
    fn an_exact_version_must_match_the_signed_check() {
        let dir = std::env::temp_dir().join(format!("zd-admin-plan-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        write_check(&dir, "0.2.0");
        let action = AdminAction::Switch {
            target: ReleaseTarget::ExactVersion("v9.9.9".to_owned()),
        };
        assert!(resolve_admin_plan(&dir, action, AdminAuthorization::CliOnly, 1_000).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_upgrade_plan_binds_the_checked_digest() {
        let dir = std::env::temp_dir().join(format!("zd-admin-plan-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        write_check(&dir, "0.2.0");
        let plan = resolve_admin_plan(
            &dir,
            AdminAction::Upgrade {
                channel: Some("stable".to_owned()),
            },
            AdminAuthorization::CliOnly,
            1_000,
        )
        .expect("plan");
        assert_eq!(plan.target.expect("target").version, "0.2.0");
        assert_eq!(plan.expires_at, 1_300);
        let _ = std::fs::remove_dir_all(dir);
    }
}
