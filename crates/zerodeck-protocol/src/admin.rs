//! Wire contracts for the QAM administration surface.
//!
//! The page can request an action, but only the daemon and the root-owned updater can validate and
//! execute it. These types are intentionally closed: no variant carries a command, shell argument,
//! executable path or arbitrary release URL.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::preview::PreviewScope;
use crate::qam::QamStatus;
use crate::update::UpdateStatus;

/// Only wire schema version understood by this build.
pub const ADMIN_SCHEMA: u32 = 1;

/// How privileged actions may be authorized on the current host.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum AdminAuthorization {
    /// A working OS-mediated prompt is available outside the Steam page.
    Polkit,
    /// The QAM can prepare a plan, but the operator must run the command in Desktop Mode.
    CliOnly,
    /// No authorization mechanism is usable.
    #[default]
    Unavailable,
}

/// Exact release destination the operator selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ReleaseTarget {
    /// Follow the stable channel.
    Stable,
    /// Follow the beta channel.
    Beta,
    /// Install and pin one exact signed version.
    ExactVersion {
        /// Exact version, with or without a leading `v`.
        version: String,
    },
    /// Install one approved preview.
    Preview {
        /// Pull request number.
        pr: u64,
        /// Require the full host scope.
        full: bool,
    },
}

/// One administrative intent. The wire carries no free-form command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum AdminAction {
    /// Verify the signed catalog and persist the result.
    CheckUpdates {
        /// Optional channel override.
        #[serde(default)]
        channel: Option<String>,
    },
    /// Activate the selected channel's eligible release.
    Upgrade {
        /// Optional channel override.
        #[serde(default)]
        channel: Option<String>,
    },
    /// Select a channel or exact version.
    Switch {
        /// Selected destination.
        target: ReleaseTarget,
    },
    /// Restore the retained rollback generation.
    Rollback,
    /// Remove the managed installation while preserving user data.
    Uninstall,
}

/// Current phase of a persisted administrative operation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AdminPhase {
    /// No operation is running.
    #[default]
    Idle,
    /// Checking the signed catalog.
    Checking,
    /// Downloading an archive.
    Downloading,
    /// Verifying signatures, digests and identity.
    Verifying,
    /// Activating the generation.
    Applying,
    /// Waiting for the daemon to become ready again.
    Reconnecting,
    /// Operation finished successfully.
    Succeeded,
    /// Operation failed.
    Failed,
    /// Operation was rolled back.
    RolledBack,
}

/// Identity of one installed generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct InstalledIdentity {
    /// Installed version.
    pub version: String,
    /// Build identity.
    pub build_id: String,
    /// Selected channel, when known.
    #[serde(default)]
    pub channel: Option<String>,
    /// Managed archive digest, when known.
    #[serde(default)]
    pub digest: Option<String>,
}

/// Exact destination resolved from the signed catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct PlannedTarget {
    /// Target version.
    pub version: String,
    /// Target channel.
    #[serde(default)]
    pub channel: Option<String>,
    /// Managed archive digest.
    #[serde(default)]
    pub digest: Option<String>,
    /// Privileged host/controller archive digest, when the target replaces it.
    #[serde(default)]
    pub host_digest: Option<String>,
    /// Preview identity, when the target is a preview.
    #[serde(default)]
    pub preview: Option<PreviewIdentity>,
}

/// Identity of one approved preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PreviewIdentity {
    /// Pull request number.
    pub pr: u64,
    /// Tested commit.
    pub commit: String,
    /// Managed or full scope.
    pub scope: PreviewScope,
}

/// Single-use plan bound to one exact destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct AdminPlan {
    /// Wire schema.
    pub schema: u32,
    /// Plan id.
    pub id: Uuid,
    /// Operation id used for progress and persistence.
    pub operation_id: Uuid,
    /// Requested action.
    pub action: AdminAction,
    /// Identity observed when the plan was created.
    #[serde(default)]
    pub from: Option<InstalledIdentity>,
    /// Exact destination, when the action needs one.
    #[serde(default)]
    pub target: Option<PlannedTarget>,
    /// Generation observed as the rollback/preview source when the plan was created.
    #[serde(default)]
    pub source_generation: Option<String>,
    /// Anchor generation restored when leaving a full preview.
    #[serde(default)]
    pub source_anchor: Option<String>,
    /// Effective authorization mechanism.
    pub authorization: AdminAuthorization,
    /// Unix seconds at which the plan was created.
    pub created_at: u64,
    /// Unix seconds after which the plan must not be used.
    pub expires_at: u64,
    /// Unix seconds at which an external authorizer approved the plan.
    #[serde(default)]
    pub authorized_at: Option<u64>,
    /// Whether the plan was consumed by an apply attempt.
    #[serde(default)]
    pub consumed: bool,
}

/// Persisted progress of one administrative operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct AdminOperation {
    /// Wire schema.
    pub schema: u32,
    /// Operation id.
    pub id: Uuid,
    /// Plan that created the operation.
    pub plan_id: Uuid,
    /// Requested action.
    pub action: AdminAction,
    /// Current phase.
    pub phase: AdminPhase,
    /// Download progress in percent, when the size is known.
    #[serde(default)]
    pub progress: Option<u8>,
    /// Sanitized status message.
    #[serde(default)]
    pub message: Option<String>,
    /// Unix seconds at which the operation started.
    pub started_at: u64,
    /// Unix seconds at which the operation finished.
    #[serde(default)]
    pub finished_at: Option<u64>,
    /// Sanitized failure reason.
    #[serde(default)]
    pub error: Option<String>,
}

/// Result of one signed catalog check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct AdminCheckResult {
    /// Persisted update check.
    pub update: UpdateStatus,
    /// Operation created for the check, when one was persisted.
    #[serde(default)]
    pub operation: Option<AdminOperation>,
}

/// Complete read-only status for the QAM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct SystemStatus {
    /// Wire schema.
    pub schema: u32,
    /// Installed generation, when known.
    #[serde(default)]
    pub installed: Option<InstalledIdentity>,
    /// Selected channel, when known.
    #[serde(default)]
    pub selected_channel: Option<String>,
    /// Eligible target from the last check.
    #[serde(default)]
    pub available: Option<PlannedTarget>,
    /// Whether a retained rollback generation is available.
    #[serde(default)]
    pub rollback_available: bool,
    /// Whether an exact version is pinned.
    #[serde(default)]
    pub pinned: bool,
    /// Active preview, when one is installed.
    #[serde(default)]
    pub preview: Option<PreviewIdentity>,
    /// Last or current operation.
    #[serde(default)]
    pub operation: Option<AdminOperation>,
    /// Unconsumed plan that can be resumed after a frontend reinjection.
    #[serde(default)]
    pub pending_plan: Option<AdminPlan>,
    /// Effective QAM lifecycle.
    pub qam: QamStatus,
    /// Effective administrative authorization.
    pub admin_authorization: AdminAuthorization,
    /// Capabilities advertised by this daemon.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// Reply for cancelling an unconsumed admin plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdminCancelResult {
    /// Whether the plan slot was cleared by this request.
    pub cancelled: bool,
}

/// Validation failures for the closed admin contract.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdminValidationError {
    /// The wire schema is not understood.
    #[error("unsupported admin schema: {0}")]
    Schema(u32),
    /// An exact version is not valid `SemVer`.
    #[error("invalid exact version: {0}")]
    ExactVersion(String),
    /// A preview number is invalid.
    #[error("invalid preview number")]
    PreviewNumber,
    /// A plan expired.
    #[error("admin plan expired")]
    Expired,
    /// A plan has an impossible timestamp.
    #[error("admin plan timestamp is invalid")]
    Timestamp,
    /// An action requires a target.
    #[error("admin action requires a target")]
    MissingTarget,
    /// An action must not carry a target.
    #[error("admin action must not carry a target")]
    UnexpectedTarget,
    /// A rollback plan has no bound source generation.
    #[error("admin rollback plan has no source generation")]
    MissingSource,
    /// An action carries a source anchor it cannot use.
    #[error("admin action must not carry a source anchor")]
    UnexpectedSource,
    /// A channel is not part of the closed set.
    #[error("unsupported channel: {0}")]
    Channel(String),
}

fn validate_channel(channel: Option<&str>) -> Result<(), AdminValidationError> {
    match channel {
        None | Some("stable" | "beta" | "testing") => Ok(()),
        Some(value) => Err(AdminValidationError::Channel(value.to_owned())),
    }
}

fn validate_exact_version(value: &str) -> Result<(), AdminValidationError> {
    let normalized = value.strip_prefix('v').unwrap_or(value);
    semver::Version::parse(normalized)
        .map(|_| ())
        .map_err(|_| AdminValidationError::ExactVersion(value.to_owned()))
}

/// Validates one closed admin intent.
pub fn validate_admin_action(action: &AdminAction) -> Result<(), AdminValidationError> {
    match action {
        AdminAction::CheckUpdates { channel } | AdminAction::Upgrade { channel } => {
            validate_channel(channel.as_deref())
        }
        AdminAction::Switch { target } => match target {
            ReleaseTarget::Stable | ReleaseTarget::Beta => Ok(()),
            ReleaseTarget::ExactVersion { version } => validate_exact_version(version),
            ReleaseTarget::Preview { pr, .. } => {
                if *pr == 0 {
                    Err(AdminValidationError::PreviewNumber)
                } else {
                    Ok(())
                }
            }
        },
        AdminAction::Rollback | AdminAction::Uninstall => Ok(()),
    }
}

/// Validates schema, timestamps, intent and target shape before a plan is trusted.
pub fn validate_admin_plan(plan: &AdminPlan, now: u64) -> Result<(), AdminValidationError> {
    if plan.schema != ADMIN_SCHEMA {
        return Err(AdminValidationError::Schema(plan.schema));
    }
    if plan.created_at > now.saturating_add(300) || plan.expires_at <= plan.created_at {
        return Err(AdminValidationError::Timestamp);
    }
    if plan.expires_at <= now {
        return Err(AdminValidationError::Expired);
    }
    validate_admin_action(&plan.action)?;
    match &plan.action {
        AdminAction::Upgrade { .. } | AdminAction::Switch { .. } if plan.target.is_none() => {
            Err(AdminValidationError::MissingTarget)
        }
        AdminAction::Rollback if plan.target.is_some() => {
            Err(AdminValidationError::UnexpectedTarget)
        }
        AdminAction::Rollback if plan.source_generation.is_none() => {
            Err(AdminValidationError::MissingSource)
        }
        AdminAction::Uninstall
            if plan.target.is_some()
                || plan.source_generation.is_some()
                || plan.source_anchor.is_some() =>
        {
            Err(AdminValidationError::UnexpectedTarget)
        }
        AdminAction::Rollback | AdminAction::Uninstall => Ok(()),
        _ if plan.source_generation.is_some() || plan.source_anchor.is_some() => {
            Err(AdminValidationError::UnexpectedSource)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_plan(created_at: u64, expires_at: u64) -> AdminPlan {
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
            created_at,
            expires_at,
            authorized_at: None,
            consumed: false,
        }
    }

    #[test]
    fn exact_version_requires_semver_and_no_preview_scope() {
        assert!(
            validate_admin_action(&AdminAction::Switch {
                target: ReleaseTarget::ExactVersion {
                    version: "v0.1.8".to_owned(),
                },
            })
            .is_ok()
        );
        assert!(
            validate_admin_action(&AdminAction::Switch {
                target: ReleaseTarget::ExactVersion {
                    version: "../main".to_owned(),
                },
            })
            .is_err()
        );
        assert!(
            validate_admin_action(&AdminAction::Switch {
                target: ReleaseTarget::Preview { pr: 0, full: false },
            })
            .is_err()
        );
    }

    #[test]
    fn exact_version_uses_the_frontend_object_shape() {
        let raw = serde_json::json!({"kind": "exact_version", "version": "0.1.8"});
        let target: ReleaseTarget = serde_json::from_value(raw.clone()).expect("deserialize");
        assert_eq!(
            target,
            ReleaseTarget::ExactVersion {
                version: "0.1.8".to_owned()
            }
        );
        assert_eq!(serde_json::to_value(&target).expect("serialize"), raw);
    }

    #[test]
    fn admin_plan_roundtrips_and_rejects_expired_plans() {
        let plan = sample_plan(1_000, 1_100);
        let bytes = serde_json::to_vec(&plan).expect("serialize");
        let decoded: AdminPlan = serde_json::from_slice(&bytes).expect("deserialize");
        assert_eq!(decoded, plan);
        assert!(validate_admin_plan(&plan, 1_101).is_err());
        assert!(validate_admin_plan(&plan, 1_050).is_ok());
    }

    #[test]
    fn rollback_and_uninstall_reject_a_target() {
        let mut plan = sample_plan(1_000, 1_100);
        plan.action = AdminAction::Uninstall;
        assert!(validate_admin_plan(&plan, 1_050).is_err());
        plan.target = None;
        assert!(validate_admin_plan(&plan, 1_050).is_ok());
        plan.action = AdminAction::Rollback;
        assert!(validate_admin_plan(&plan, 1_050).is_err());
        plan.source_generation = Some("b".repeat(64));
        assert!(validate_admin_plan(&plan, 1_050).is_ok());
    }

    #[test]
    fn a_page_cannot_smuggle_a_command_through_an_action() {
        let raw = r#"{"kind":"exec","command":"rm -rf /"}"#;
        assert!(serde_json::from_str::<AdminAction>(raw).is_err());
    }
}
