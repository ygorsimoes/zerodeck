//! Resolve a typed admin action against the persisted signed check and install state.

use std::path::Path;

use uuid::Uuid;
use zerodeck_protocol::{
    ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminCheckResult, AdminPlan, InstalledIdentity,
    PlannedTarget, PreviewIdentity, PreviewIndexEntry, ReleaseTarget, validate_admin_action,
};

use crate::UpdateError;
use crate::admin::AdminPlanStore;
use crate::generation::GenerationStore;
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
    update: Option<&zerodeck_protocol::update::UpdateStatus>,
) -> Result<PlannedTarget, UpdateError> {
    let update = update.ok_or_else(|| rejected("no signed update check is available"))?;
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

fn require_channel(target: &PlannedTarget, channel: &str) -> Result<(), UpdateError> {
    if target.channel.as_deref() == Some(channel) {
        Ok(())
    } else {
        Err(rejected("the checked release belongs to another channel"))
    }
}

fn source_generation(
    root: &Path,
    state: &crate::UpdateState,
    action: &AdminAction,
) -> Result<Option<String>, UpdateError> {
    let generation = match action {
        AdminAction::Rollback => state
            .preview
            .as_ref()
            .map_or_else(
                || state.rollback_target.clone(),
                |preview| Some(preview.digest.clone()),
            )
            .ok_or_else(|| rejected("no rollback generation is retained"))?,
        _ => return Ok(None),
    };
    let store = GenerationStore::open_existing(root)?;
    store.verify_generation(&generation)?;
    Ok(Some(generation.to_string()))
}

/// Resolves one action into a single-use plan bound to the exact signed destination.
///
/// `update` must come from a freshly verified signed catalog. `preview` must come from a freshly
/// verified signed preview index. Uninstall does not require either; rollback reads only the
/// root-owned install state and verifies the retained generation.
pub fn resolve_admin_plan(
    root: &Path,
    action: AdminAction,
    authorization: AdminAuthorization,
    now: u64,
    update: Option<&zerodeck_protocol::update::UpdateStatus>,
    preview: Option<&PreviewIndexEntry>,
) -> Result<AdminPlan, UpdateError> {
    validate_admin_action(&action).map_err(|error| rejected(error.to_string()))?;
    let store = state_store(root);
    let state = store.read_optional()?.unwrap_or_default();
    if state.preview.is_some()
        && matches!(
            action,
            AdminAction::Upgrade { .. }
                | AdminAction::Switch {
                    target: ReleaseTarget::Stable
                        | ReleaseTarget::Beta
                        | ReleaseTarget::ExactVersion(_)
                }
        )
    {
        return Err(rejected(
            "a development preview is active; leave it before planning a channel action",
        ));
    }
    let target = match &action {
        AdminAction::CheckUpdates { .. } => {
            return Err(rejected("check_updates does not create a plan"));
        }
        AdminAction::Upgrade { channel } => {
            let target = available_target(update)?;
            if let Some(channel) = channel {
                require_channel(&target, channel)?;
            }
            Some(target)
        }
        AdminAction::Switch { target } => match target {
            ReleaseTarget::Stable => {
                let target = available_target(update)?;
                require_channel(&target, "stable")?;
                Some(target)
            }
            ReleaseTarget::Beta => {
                let target = available_target(update)?;
                require_channel(&target, "beta")?;
                Some(target)
            }
            ReleaseTarget::ExactVersion(version) => {
                let target = available_target(update)?;
                if normalize_version(&target.version) != normalize_version(version) {
                    return Err(rejected(format!(
                        "version {version} is not the signed eligible release"
                    )));
                }
                Some(target)
            }
            ReleaseTarget::Preview { pr, full } => {
                let entry = preview.ok_or_else(|| {
                    rejected("the signed preview index has not been verified for this plan")
                })?;
                if entry.pr != *pr {
                    return Err(rejected("the signed preview index names another PR"));
                }
                if *full && entry.scope != zerodeck_protocol::PreviewScope::Full {
                    return Err(rejected("the signed preview has managed scope"));
                }
                Some(PlannedTarget {
                    version: entry.tag.clone(),
                    channel: None,
                    digest: Some(entry.digest.clone()),
                    preview: Some(PreviewIdentity {
                        pr: entry.pr,
                        commit: entry.tested_sha.clone(),
                        scope: entry.scope,
                    }),
                })
            }
        },
        AdminAction::Rollback | AdminAction::Uninstall => None,
    };
    let source_generation = source_generation(root, &state, &action)?;
    persist_plan(root, action, authorization, now, target, source_generation)
}

/// Persists a plan for a target that was verified by a dedicated resolver.
///
/// Exact versions use this after verifying the signed exact-release descriptor, which is not part
/// of the channel check. The caller is responsible for the target's provenance.
pub fn resolve_explicit_plan(
    root: &Path,
    action: AdminAction,
    authorization: AdminAuthorization,
    now: u64,
    target: PlannedTarget,
) -> Result<AdminPlan, UpdateError> {
    validate_admin_action(&action).map_err(|error| rejected(error.to_string()))?;
    persist_plan(root, action, authorization, now, Some(target), None)
}

fn persist_plan(
    root: &Path,
    action: AdminAction,
    authorization: AdminAuthorization,
    now: u64,
    target: Option<PlannedTarget>,
    source_generation: Option<String>,
) -> Result<AdminPlan, UpdateError> {
    let store = state_store(root);
    let state = store.read_optional()?.unwrap_or_default();
    let plan = AdminPlan {
        schema: ADMIN_SCHEMA,
        id: Uuid::new_v4(),
        operation_id: Uuid::new_v4(),
        action,
        from: installed_identity(&state),
        target,
        source_generation,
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

    fn unix_now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    #[test]
    fn an_exact_version_must_match_the_signed_check() {
        let dir = std::env::temp_dir().join(format!("zd-admin-plan-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        write_check(&dir, "0.2.0");
        let update = check_updates(&dir).expect("check").update;
        let action = AdminAction::Switch {
            target: ReleaseTarget::ExactVersion("v9.9.9".to_owned()),
        };
        assert!(
            resolve_admin_plan(
                &dir,
                action,
                AdminAuthorization::CliOnly,
                unix_now(),
                Some(&update),
                None
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_upgrade_plan_binds_the_checked_digest() {
        let dir = std::env::temp_dir().join(format!("zd-admin-plan-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        write_check(&dir, "0.2.0");
        let update = check_updates(&dir).expect("check").update;
        let now = unix_now();
        let plan = resolve_admin_plan(
            &dir,
            AdminAction::Upgrade {
                channel: Some("stable".to_owned()),
            },
            AdminAuthorization::CliOnly,
            now,
            Some(&update),
            None,
        )
        .expect("plan");
        assert_eq!(plan.target.expect("target").version, "0.2.0");
        assert_eq!(plan.expires_at, now + 300);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn uninstall_does_not_require_an_update_check() {
        let dir = std::env::temp_dir().join(format!("zd-admin-plan-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("state")).expect("state");
        let plan = resolve_admin_plan(
            &dir,
            AdminAction::Uninstall,
            AdminAuthorization::CliOnly,
            unix_now(),
            None,
            None,
        )
        .expect("uninstall plan");
        assert!(plan.target.is_none());
        assert!(plan.source_generation.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
