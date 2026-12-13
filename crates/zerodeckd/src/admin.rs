//! Controller-backed implementation of the typed QAM administration seam.

use std::path::PathBuf;
use std::time::Duration;

use uuid::Uuid;
use zerodeck_protocol::{
    ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminCheckResult, AdminOperation, AdminPlan,
    InstalledIdentity, QamStatus, ReleaseTarget, SystemStatus,
};
use zerodeck_server::{AdminBackend, AdminError, AdminFuture};

/// Root-owned controller invoked with fixed, typed subcommands. It never receives shell text.
#[derive(Debug, Clone)]
pub struct ControllerAdmin {
    controller: PathBuf,
    root: PathBuf,
}

impl ControllerAdmin {
    /// Builds the adapter from the daemon's root-owned controller configuration.
    #[must_use]
    pub fn from_env() -> Self {
        let root = std::env::var_os("ZERODECK_UPDATE_ROOT")
            .filter(|value| !value.is_empty())
            .map_or_else(|| PathBuf::from("/home/.zerodeck"), PathBuf::from);
        let controller = std::env::var_os("ZERODECK_CONTROLLER")
            .filter(|value| !value.is_empty())
            .map_or_else(|| root.join("bin/zerodeckctl"), PathBuf::from);
        Self { controller, root }
    }

    async fn run(&self, args: &[&str]) -> Result<serde_json::Value, AdminError> {
        let output = tokio::time::timeout(
            Duration::from_secs(60),
            tokio::process::Command::new(&self.controller)
                .args(args)
                .arg("--root")
                .arg(&self.root)
                .output(),
        )
        .await
        .map_err(|_| AdminError::Rejected("controller timed out".to_owned()))?
        .map_err(|error| AdminError::Rejected(error.to_string()))?;
        if !output.status.success() {
            return Err(AdminError::Rejected(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|error| AdminError::Rejected(error.to_string()))
    }

    async fn run_ignoring_stdout(&self, args: &[&str]) -> Result<(), AdminError> {
        let output = tokio::time::timeout(
            Duration::from_secs(120),
            tokio::process::Command::new(&self.controller)
                .args(args)
                .arg("--root")
                .arg(&self.root)
                .output(),
        )
        .await
        .map_err(|_| AdminError::Rejected("controller timed out".to_owned()))?
        .map_err(|error| AdminError::Rejected(error.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(AdminError::Rejected(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }

    fn plan_authorized(&self, plan_id: Uuid) -> Result<bool, AdminError> {
        let path = self.root.join("state/admin-plan.json");
        let bytes = std::fs::read(path).map_err(|error| AdminError::Rejected(error.to_string()))?;
        let plan: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| AdminError::Rejected(error.to_string()))?;
        Ok(plan["id"].as_str() == Some(plan_id.to_string().as_str())
            && plan["authorized_at"].as_u64().is_some())
    }

    async fn current_operation(&self) -> Result<Option<AdminOperation>, AdminError> {
        let value = self.run(&["admin", "status", "--json"]).await?;
        let Some(operation) = value.get("operation") else {
            return Ok(None);
        };
        if operation.is_null() {
            return Ok(None);
        }
        serde_json::from_value(operation.clone())
            .map(Some)
            .map_err(|error| AdminError::Rejected(error.to_string()))
    }
}

fn detect_authorization() -> AdminAuthorization {
    match std::env::var("ZERODECK_ADMIN_AUTH").as_deref() {
        Ok("polkit") => AdminAuthorization::Polkit,
        Ok("unavailable") => AdminAuthorization::Unavailable,
        _ => AdminAuthorization::CliOnly,
    }
}

fn plan_args(action: &AdminAction) -> Result<Vec<String>, AdminError> {
    let mut args = vec!["admin".to_owned(), "plan".to_owned()];
    match action {
        AdminAction::Upgrade { channel } => {
            args.push("upgrade".to_owned());
            if let Some(channel) = channel {
                args.push(channel.clone());
            }
        }
        AdminAction::Switch { target } => {
            args.push("switch".to_owned());
            match target {
                ReleaseTarget::Stable => args.push("stable".to_owned()),
                ReleaseTarget::Beta => args.push("beta".to_owned()),
                ReleaseTarget::ExactVersion(version) => args.push(version.clone()),
                ReleaseTarget::Preview { pr, full } => {
                    args.push("pr".to_owned());
                    args.push(pr.to_string());
                    if *full {
                        args.push("--full".to_owned());
                    }
                }
            }
        }
        AdminAction::Rollback => args.push("rollback".to_owned()),
        AdminAction::Uninstall => args.push("uninstall".to_owned()),
        AdminAction::CheckUpdates { .. } => {
            return Err(AdminError::Rejected(
                "check_updates is not a plan action".to_owned(),
            ));
        }
    }
    args.push("--json".to_owned());
    Ok(args)
}

impl AdminBackend for ControllerAdmin {
    fn status(&self) -> AdminFuture<'_, SystemStatus> {
        Box::pin(async move {
            let operation = self.current_operation().await?;
            Ok(SystemStatus {
                schema: ADMIN_SCHEMA,
                installed: None::<InstalledIdentity>,
                selected_channel: None,
                available: None,
                pinned: false,
                preview: None,
                operation,
                qam: QamStatus::default(),
                admin_authorization: detect_authorization(),
                capabilities: vec!["qam-status-v2".to_owned(), "qam-admin-v1".to_owned()],
            })
        })
    }

    fn check(&self) -> AdminFuture<'_, AdminCheckResult> {
        Box::pin(async move {
            // Run the signed-catalog check first; its human output is deliberately discarded.
            self.run_ignoring_stdout(&["update", "--check-only"])
                .await?;
            let value = self.run(&["admin", "check", "--json"]).await?;
            serde_json::from_value(value).map_err(|error| AdminError::Rejected(error.to_string()))
        })
    }

    fn plan(&self, action: AdminAction) -> AdminFuture<'_, AdminPlan> {
        Box::pin(async move {
            let mut args = plan_args(&action)?;
            let authorization = match detect_authorization() {
                AdminAuthorization::Polkit => "polkit",
                AdminAuthorization::Unavailable => "unavailable",
                AdminAuthorization::CliOnly => "cli-only",
            };
            args.push("--authorization".to_owned());
            args.push(authorization.to_owned());
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let value = self.run(&refs).await?;
            serde_json::from_value(value).map_err(|error| AdminError::Rejected(error.to_string()))
        })
    }

    fn authorize(&self, plan_id: Uuid) -> AdminFuture<'_, AdminPlan> {
        Box::pin(async move {
            // Never run the root-owned authorizer directly from the root daemon: that would
            // bypass the OS prompt. The page receives the exact command for a user-level helper.
            Err(AdminError::AuthorizationRequired {
                command: format!(
                    "pkexec /home/.zerodeck/bin/zerodeck-authorize admin authorize --plan {plan_id}"
                ),
            })
        })
    }

    fn apply(&self, plan_id: Uuid) -> AdminFuture<'_, AdminOperation> {
        Box::pin(async move {
            if !self.plan_authorized(plan_id)? {
                return Err(AdminError::AuthorizationRequired {
                    command: format!(
                        "pkexec /home/.zerodeck/bin/zerodeck-authorize admin authorize --plan {plan_id}"
                    ),
                });
            }
            let status = tokio::process::Command::new("systemctl")
                .args(["start", "zerodeck-admin.service"])
                .status()
                .await
                .map_err(|error| AdminError::Rejected(error.to_string()))?;
            if !status.success() {
                return Err(AdminError::Rejected(
                    "zerodeck-admin.service could not start".to_owned(),
                ));
            }
            let operation = self.current_operation().await?;
            operation.ok_or_else(|| {
                AdminError::Rejected(format!("no operation recorded for plan {plan_id}"))
            })
        })
    }

    fn operation(&self, _id: Uuid) -> AdminFuture<'_, Option<AdminOperation>> {
        Box::pin(async move { self.current_operation().await })
    }

    fn uninstall(&self, plan_id: Uuid) -> AdminFuture<'_, AdminOperation> {
        Box::pin(async move {
            if !self.plan_authorized(plan_id)? {
                return Err(AdminError::AuthorizationRequired {
                    command: format!(
                        "pkexec /home/.zerodeck/bin/zerodeck-authorize admin authorize --plan {plan_id}"
                    ),
                });
            }
            let status = tokio::process::Command::new("systemctl")
                .args(["start", "zerodeck-admin.service"])
                .status()
                .await
                .map_err(|error| AdminError::Rejected(error.to_string()))?;
            if !status.success() {
                return Err(AdminError::Rejected(
                    "zerodeck-admin.service could not start".to_owned(),
                ));
            }
            let operation = self.current_operation().await?;
            operation.ok_or_else(|| {
                AdminError::Rejected(format!(
                    "no uninstall operation recorded for plan {plan_id}"
                ))
            })
        })
    }
}
