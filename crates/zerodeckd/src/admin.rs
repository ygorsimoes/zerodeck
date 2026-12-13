//! Controller-backed implementation of the typed QAM administration seam.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;
use zerodeck_protocol::{
    ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminCheckResult, AdminOperation, AdminPhase,
    AdminPlan, InstalledIdentity, PlannedTarget, QamStatus, ReleaseTarget, SystemStatus,
};
use zerodeck_server::{AdminBackend, AdminError, AdminFuture};

/// Must match `zerodeck_updater::admin::operation::OPERATION_LEASE_SECS`; the daemon cannot depend
/// on the updater crate, so the persisted lease is the shared contract.
const OPERATION_LEASE_SECS: u64 = 900;

/// Root-owned controller invoked with fixed, typed subcommands. It never receives shell text.
#[derive(Debug, Clone)]
pub struct ControllerAdmin {
    controller: PathBuf,
    root: PathBuf,
    version: String,
    build_id: String,
    admin_available: bool,
    mutation: Arc<tokio::sync::Mutex<()>>,
    last_plan: Arc<Mutex<Option<Instant>>>,
}

impl ControllerAdmin {
    /// Builds the adapter from the daemon's root-owned controller configuration.
    #[must_use]
    pub fn from_env(version: String, build_id: String) -> Self {
        let root = std::env::var_os("ZERODECK_UPDATE_ROOT")
            .filter(|value| !value.is_empty())
            .map_or_else(|| PathBuf::from("/home/.zerodeck"), PathBuf::from);
        let controller = std::env::var_os("ZERODECK_CONTROLLER")
            .filter(|value| !value.is_empty())
            .map_or_else(|| root.join("bin/zerodeckctl"), PathBuf::from);
        let admin_available = probe_admin(&controller);
        Self {
            controller,
            root,
            version,
            build_id,
            admin_available,
            mutation: Arc::new(tokio::sync::Mutex::new(())),
            last_plan: Arc::new(Mutex::new(None)),
        }
    }

    async fn run(&self, args: &[&str]) -> Result<serde_json::Value, AdminError> {
        self.run_with_timeout(args, Duration::from_secs(60)).await
    }

    async fn run_with_timeout(
        &self,
        args: &[&str],
        timeout: Duration,
    ) -> Result<serde_json::Value, AdminError> {
        let mut command = tokio::process::Command::new(&self.controller);
        command.args(args).arg("--root").arg(&self.root);
        command.kill_on_drop(true);
        let output = tokio::time::timeout(timeout, command.output())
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
        let mut command = tokio::process::Command::new(&self.controller);
        command.args(args).arg("--root").arg(&self.root);
        command.kill_on_drop(true);
        let output = tokio::time::timeout(Duration::from_secs(120), command.output())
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

    fn state_path(&self, name: &str) -> PathBuf {
        self.root.join("state").join(name)
    }

    fn read_plan_optional(&self) -> Option<AdminPlan> {
        let bytes = std::fs::read(self.state_path("admin-plan.json")).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn read_operation_optional(&self) -> Option<AdminOperation> {
        let bytes = std::fs::read(self.state_path("admin-operation.json")).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn read_operation(&self, id: Uuid) -> Option<AdminOperation> {
        self.read_operation_optional()
            .filter(|operation| operation.id == id)
    }

    /// Reads the committed transaction id written by the root updater after a journal commit.
    ///
    /// The daemon cannot depend on the updater crate, so it reads the same root-owned state file
    /// that `AdminOperationStore::active` uses to make a committed transaction win over the lease.
    fn committed_transaction(&self) -> Option<Uuid> {
        if let Ok(bytes) = std::fs::read(self.state_path("update.json"))
            && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes)
            && let Some(id) = value["last_committed_transaction"]
                .as_str()
                .and_then(|id| Uuid::parse_str(id).ok())
        {
            return Some(id);
        }
        // A preview return reuses the operation id as the journal transaction id. The durable
        // marker covers the window between the journal commit and the admin state write.
        std::fs::read_to_string(self.state_path("last-committed"))
            .ok()
            .and_then(|value| Uuid::parse_str(value.trim()).ok())
    }

    /// Reads the transaction id that the updater still considers pending.
    fn pending_transaction(&self) -> Option<Uuid> {
        let bytes = std::fs::read(self.state_path("update.json")).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        value["pending"]["id"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
    }

    fn public_status(&self) -> Option<serde_json::Value> {
        let bytes = std::fs::read(self.root.join("public-status.json")).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    async fn exclusive(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.mutation.lock().await
    }

    fn require_admin(&self) -> Result<(), AdminError> {
        if self.admin_available {
            Ok(())
        } else {
            Err(AdminError::Unavailable)
        }
    }

    fn rate_limit_plan(&self) -> Result<(), AdminError> {
        let mut last = self
            .last_plan
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        if last.is_some_and(|previous| now.duration_since(previous) < Duration::from_secs(1)) {
            return Err(AdminError::Rejected(
                "a plan was created less than a second ago; wait before trying again".to_owned(),
            ));
        }
        *last = Some(now);
        Ok(())
    }

    async fn start_admin_unit(&self, plan_id: Uuid) -> Result<(), AdminError> {
        // The packaged oneshot is bound to the stock root. A custom root must install a matching
        // unit; starting the stock one would read another root's env file and apply the wrong plan.
        if self.root != Path::new("/home/.zerodeck") {
            return Err(AdminError::Rejected(
                "the installed zerodeck-admin.service is bound to /home/.zerodeck; install a                  matching unit for this root or use `zerodeckctl admin apply`"
                    .to_owned(),
            ));
        }
        self.run(&[
            "admin",
            "verify",
            "--plan",
            &plan_id.to_string(),
            "--require-authorization",
            "--json",
        ])
        .await?;
        let request = self.state_path("admin-apply.env");
        let bytes = format!("ZERODECK_ADMIN_PLAN={plan_id}\n");
        atomic_write_mode(&request, bytes.as_bytes(), 0o600)
            .map_err(|error| AdminError::Rejected(error.to_string()))?;
        let mut command = tokio::process::Command::new("systemctl");
        command
            // A oneshot start would otherwise block this request for the whole apply budget.
            .args(["start", "--no-block", "zerodeck-admin.service"])
            .kill_on_drop(true);
        let status = command
            .status()
            .await
            .map_err(|error| AdminError::Rejected(error.to_string()))?;
        if !status.success() {
            return Err(AdminError::Rejected(
                "zerodeck-admin.service could not start".to_owned(),
            ));
        }
        Ok(())
    }

    async fn await_operation(&self, plan_id: Uuid) -> Result<AdminOperation, AdminError> {
        for _ in 0..50 {
            if let Some(operation) = self
                .read_operation_optional()
                .filter(|operation| operation.plan_id == plan_id)
            {
                return Ok(operation);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(AdminError::Rejected(format!(
            "no operation was recorded for plan {plan_id}"
        )))
    }

    fn authorization_command(&self, plan: &AdminPlan) -> String {
        match plan.authorization {
            AdminAuthorization::Polkit => format!(
                "pkexec {} admin authorize --plan {}",
                self.root.join("bin/zerodeck-authorize").display(),
                plan.id
            ),
            AdminAuthorization::CliOnly => format!(
                "sudo {} admin authorize --plan {} --root {}",
                self.controller.display(),
                plan.id,
                self.root.display()
            ),
            AdminAuthorization::Unavailable => String::new(),
        }
    }
}

fn pending_phase(public: &serde_json::Value) -> Option<AdminPhase> {
    match public["pending"]["phase"].as_str()? {
        "prepared" => Some(AdminPhase::Downloading),
        // A revert is still work in progress; success is only `confirmed` or the terminal store.
        "journaled" | "committing" | "stopped" | "switched" | "reverting" => {
            Some(AdminPhase::Applying)
        }
        "verifying" => Some(AdminPhase::Reconnecting),
        "confirmed" => Some(AdminPhase::Succeeded),
        "failed" => Some(AdminPhase::Failed),
        _ => None,
    }
}

/// Reconciles one persisted operation with the updater journal and the operation lease.
///
/// A committed transaction wins over an expired lease; a still-pending transaction keeps the
/// operation live. When the public status names a later activation phase, it is used only for the
/// operation that owns that pending transaction.
fn reconcile_operation(
    mut operation: Option<AdminOperation>,
    committed: Option<Uuid>,
    pending: Option<Uuid>,
    public: Option<&serde_json::Value>,
    now: u64,
) -> Option<AdminOperation> {
    if let Some(current) = &mut operation
        && operation_active(current.phase)
    {
        if committed == Some(current.id) {
            current.phase = AdminPhase::Succeeded;
            current.finished_at = Some(now);
            current.error = None;
        } else if pending == Some(current.id) {
            if current.phase == AdminPhase::Applying
                && let Some(public) = public
                && let Some(phase) = pending_phase(public)
            {
                current.phase = phase;
            }
        } else if current.started_at.saturating_add(OPERATION_LEASE_SECS) <= now {
            current.phase = AdminPhase::Failed;
            current.finished_at = Some(now);
            current.error = Some(
                "the administrative operation lease expired before a terminal result".to_owned(),
            );
        }
    }
    operation
}

fn operation_active(phase: AdminPhase) -> bool {
    matches!(
        phase,
        AdminPhase::Checking
            | AdminPhase::Downloading
            | AdminPhase::Verifying
            | AdminPhase::Applying
            | AdminPhase::Reconnecting
    )
}

/// Checks the installed controller, not just the daemon/frontend, for the admin contract.
///
/// A managed update can replace the daemon and frontend without replacing the host controller.
/// Advertising `qam-admin-v1` without this probe would let the QAM offer commands the host cannot
/// execute.
fn probe_admin(controller: &Path) -> bool {
    use std::io::Read as _;
    use std::process::Stdio;

    let Ok(mut child) = std::process::Command::new(controller)
        .args(["admin", "capabilities", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    // The probe runs during daemon startup. A controller that never exits must not keep the daemon
    // from serving the rest of the panel.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return false;
                }
                let Some(mut stdout) = child.stdout.take() else {
                    return false;
                };
                let mut bytes = Vec::new();
                if stdout.read_to_end(&mut bytes).is_err() {
                    return false;
                }
                let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                    return false;
                };
                return value["admin"].as_bool() == Some(true)
                    && value["commands"]
                        .as_array()
                        .is_some_and(|commands| commands.iter().any(|command| command == "apply"));
            }
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn detect_authorization(root: &Path) -> AdminAuthorization {
    match std::env::var("ZERODECK_ADMIN_AUTH").as_deref() {
        Ok("polkit") if std::env::var("ZERODECK_POLKIT_CONFIRMED").as_deref() == Ok("1") => {
            // A policy file alone is not a working prompt. Report Polkit only when the narrow
            // wrapper, the policy and pkexec are all installed.
            let wrapper = root.join("bin/zerodeck-authorize");
            // The policy must point at this exact wrapper. A policy left over from another root
            // would make pkexec execute a different path than the one the daemon advertises.
            let wrapper_path = wrapper.display().to_string();
            let policy = [
                Path::new("/etc/polkit-1/actions/com.zerodeck.admin.policy"),
                Path::new("/usr/share/polkit-1/actions/com.zerodeck.admin.policy"),
            ]
            .iter()
            .find(|path| path.is_file())
            .is_some_and(|path| {
                std::fs::read_to_string(path).is_ok_and(|contents| contents.contains(&wrapper_path))
            });
            let pkexec =
                Path::new("/usr/bin/pkexec").is_file() || Path::new("/bin/pkexec").is_file();
            if wrapper.is_file() && policy && pkexec {
                AdminAuthorization::Polkit
            } else {
                AdminAuthorization::Unavailable
            }
        }
        Ok("unavailable" | "polkit") => AdminAuthorization::Unavailable,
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
                ReleaseTarget::ExactVersion { version } => args.push(version.clone()),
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
            let public = self.public_status();
            let installed_version = public
                .as_ref()
                .and_then(|value| value["installed_version"].as_str())
                .unwrap_or(&self.version)
                .to_owned();
            let installed_digest = public
                .as_ref()
                .and_then(|value| value["installed_digest"].as_str())
                .map(str::to_owned);
            let installed_build = public
                .as_ref()
                .and_then(|value| value["installed_build_id"].as_str())
                .map_or_else(|| self.build_id.clone(), str::to_owned);
            let selected_channel = public
                .as_ref()
                .and_then(|value| value["selected_channel"].as_str())
                .map(str::to_owned);
            let available = public.as_ref().and_then(|value| {
                let update = &value["update"];
                Some(PlannedTarget {
                    version: update["available_version"].as_str()?.to_owned(),
                    channel: update["channel"].as_str().map(str::to_owned),
                    digest: update["available_digest"].as_str().map(str::to_owned),
                    host_digest: None,
                    preview: None,
                })
            });
            let now = unix_now();
            let operation = reconcile_operation(
                self.read_operation_optional(),
                self.committed_transaction(),
                self.pending_transaction(),
                public.as_ref(),
                now,
            );
            let preview = public.as_ref().and_then(|value| {
                let preview = &value["preview"];
                let pr = preview["pr"].as_u64()?;
                let commit = preview["tested_sha"].as_str()?.to_owned();
                let scope = if preview["scope"].as_str() == Some("full") {
                    zerodeck_protocol::PreviewScope::Full
                } else {
                    zerodeck_protocol::PreviewScope::Managed
                };
                Some(zerodeck_protocol::PreviewIdentity { pr, commit, scope })
            });
            Ok(SystemStatus {
                schema: ADMIN_SCHEMA,
                installed: Some(InstalledIdentity {
                    version: installed_version,
                    build_id: installed_build,
                    channel: selected_channel.clone(),
                    digest: installed_digest,
                }),
                selected_channel,
                available,
                rollback_available: public
                    .as_ref()
                    .is_some_and(|value| !value["rollback"].is_null()),
                pinned: public
                    .as_ref()
                    .and_then(|value| value["pinned"].as_bool())
                    .unwrap_or(false),
                preview,
                operation,
                pending_plan: self.read_plan_optional().filter(|plan| {
                    !plan.consumed && zerodeck_protocol::validate_admin_plan(plan, now).is_ok()
                }),
                qam: QamStatus::default(),
                admin_authorization: if self.admin_available {
                    detect_authorization(&self.root)
                } else {
                    AdminAuthorization::Unavailable
                },
                capabilities: if self.admin_available {
                    vec!["qam-status-v2".to_owned(), "qam-admin-v1".to_owned()]
                } else {
                    vec!["qam-status-v2".to_owned()]
                },
            })
        })
    }

    fn check(&self) -> AdminFuture<'_, AdminCheckResult> {
        Box::pin(async move {
            self.require_admin()?;
            let _guard = self.exclusive().await;
            // Run the signed-catalog check first; its human output is deliberately discarded.
            self.run_ignoring_stdout(&["update", "--check-only"])
                .await?;
            let value = self.run(&["admin", "check", "--json"]).await?;
            serde_json::from_value(value).map_err(|error| AdminError::Rejected(error.to_string()))
        })
    }

    fn plan(&self, action: AdminAction) -> AdminFuture<'_, AdminPlan> {
        Box::pin(async move {
            self.require_admin()?;
            let _guard = self.exclusive().await;
            self.rate_limit_plan()?;
            let mut args = plan_args(&action)?;
            let authorization = match detect_authorization(&self.root) {
                AdminAuthorization::Polkit => "polkit",
                AdminAuthorization::Unavailable => "unavailable",
                AdminAuthorization::CliOnly => "cli-only",
            };
            args.push("--authorization".to_owned());
            args.push(authorization.to_owned());
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            // A plan may refresh the signed catalog and stage a release before binding the target.
            let value = self
                .run_with_timeout(&refs, Duration::from_secs(120))
                .await?;
            serde_json::from_value(value).map_err(|error| AdminError::Rejected(error.to_string()))
        })
    }

    fn authorize(&self, plan_id: Uuid) -> AdminFuture<'_, AdminPlan> {
        Box::pin(async move {
            self.require_admin()?;
            let plan = self
                .read_plan_optional()
                .ok_or_else(|| AdminError::Rejected("no admin plan is stored".to_owned()))?;
            if plan.id != plan_id {
                return Err(AdminError::Rejected(
                    "the requested plan is no longer the stored plan".to_owned(),
                ));
            }
            zerodeck_protocol::validate_admin_plan(&plan, unix_now())
                .map_err(|error| AdminError::Rejected(error.to_string()))?;
            if plan.consumed {
                return Err(AdminError::Rejected(
                    "the plan was already consumed".to_owned(),
                ));
            }
            if plan.authorized_at.is_some() {
                return Ok(plan);
            }
            if plan.authorization == AdminAuthorization::Unavailable {
                return Err(AdminError::Rejected(
                    "no administrative authorization mechanism is available".to_owned(),
                ));
            }
            // Never run the authorizer as root from the daemon: that would bypass the OS prompt.
            Err(AdminError::AuthorizationRequired {
                command: self.authorization_command(&plan),
            })
        })
    }

    fn apply(&self, plan_id: Uuid) -> AdminFuture<'_, AdminOperation> {
        Box::pin(async move {
            self.require_admin()?;
            let _guard = self.exclusive().await;
            let plan = self
                .read_plan_optional()
                .ok_or_else(|| AdminError::Rejected("no admin plan is stored".to_owned()))?;
            if plan.id != plan_id {
                return Err(AdminError::Rejected(
                    "the requested plan is no longer the stored plan".to_owned(),
                ));
            }
            zerodeck_protocol::validate_admin_plan(&plan, unix_now())
                .map_err(|error| AdminError::Rejected(error.to_string()))?;
            if plan.consumed {
                return Err(AdminError::Rejected(
                    "the plan was already consumed".to_owned(),
                ));
            }
            if plan.authorization == AdminAuthorization::Unavailable {
                return Err(AdminError::Unavailable);
            }
            if plan.authorized_at.is_none() {
                return Err(AdminError::AuthorizationRequired {
                    command: self.authorization_command(&plan),
                });
            }
            self.start_admin_unit(plan_id).await?;
            self.await_operation(plan_id).await
        })
    }

    fn operation(&self, id: Uuid) -> AdminFuture<'_, Option<AdminOperation>> {
        Box::pin(async move {
            let now = unix_now();
            Ok(reconcile_operation(
                self.read_operation(id),
                self.committed_transaction(),
                self.pending_transaction(),
                None,
                now,
            ))
        })
    }

    fn cancel(&self, plan_id: Uuid) -> AdminFuture<'_, bool> {
        Box::pin(async move {
            self.require_admin()?;
            let _guard = self.exclusive().await;
            let value = self
                .run(&["admin", "cancel", &plan_id.to_string(), "--json"])
                .await?;
            value["cancelled"].as_bool().ok_or_else(|| {
                AdminError::Rejected("controller returned no cancel result".to_owned())
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::probe_admin;

    #[test]
    fn an_old_controller_without_capabilities_is_not_advertised() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("zd-admin-probe-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let controller = dir.join("zerodeckctl");
        std::fs::write(
            &controller,
            "#!/bin/sh\nprintf '%s' '{\"admin\":true,\"commands\":[\"apply\"]}'\n",
        )
        .expect("script");
        std::fs::set_permissions(&controller, std::fs::Permissions::from_mode(0o755))
            .expect("mode");
        assert!(probe_admin(&controller));
        std::fs::write(&controller, "#!/bin/sh\nexit 1\n").expect("old script");
        assert!(!probe_admin(&controller));
        let _ = std::fs::remove_dir_all(dir);
    }
}
