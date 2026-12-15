//! Read-only diagnostics for a managed installation (`zerodeckctl doctor`).
//!
//! Every check reports `ok`, `warn` or `fail`; only `fail` makes the command exit non-zero.
//! Nothing here writes to disk, restarts a service or signs anything.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;

use crate::{GenerationStore, IntegrityState, StateStore};

const HEALTH_PATH: &str = "/healthz";
const READY_PATH: &str = "/readyz";
const CEF_PATH: &str = "/cef/status";
const TOKEN_PATH: &str = "/auth/token";

/// Packaged systemd units a managed installation is expected to ship.
pub const EXPECTED_UNITS: &[&str] = &crate::host::UNITS;

/// Inputs for one read-only doctor run.
#[derive(Debug, Clone)]
pub struct DoctorOptions {
    /// Root-owned update root (`current`, `generations/`, `state/`).
    pub root: PathBuf,
    /// Base URL of the running daemon.
    pub ready_url: String,
    /// Directory containing the packaged systemd units.
    pub systemd_dir: PathBuf,
    /// Plugin store that contains `plugins/`.
    pub plugins_dir: PathBuf,
    /// Host user home used to read the Steam client channel and PID.
    pub steam_home: PathBuf,
    /// Per-request timeout for the daemon probes.
    pub timeout: Duration,
}

/// Outcome of a single check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    /// The check passed.
    Ok,
    /// The installation can work but deserves attention.
    Warn,
    /// The installation is broken or incomplete.
    Fail,
}

impl CheckStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }

    /// Stable machine-readable status used by `--json`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// One named check and its outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
    /// Stable machine-readable category, when the check has one (`--json` `code`).
    pub code: Option<String>,
}

impl Check {
    fn new(name: impl Into<String>, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status,
            detail: detail.into(),
            code: None,
        }
    }

    fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }
}

/// Result of a doctor run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    pub checks: Vec<Check>,
}

impl DoctorReport {
    /// Number of checks that failed.
    #[must_use]
    pub fn failures(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == CheckStatus::Fail)
            .count()
    }

    /// Number of checks that warned.
    #[must_use]
    pub fn warnings(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == CheckStatus::Warn)
            .count()
    }

    /// `true` when no check failed. Warnings do not make an installation unhealthy.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.failures() == 0
    }

    /// Renders the report as one line per check plus a summary line.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for check in &self.checks {
            let _ = writeln!(
                out,
                "{} {}: {}",
                check.status.label(),
                check.name,
                check.detail
            );
        }
        let _ = writeln!(
            out,
            "doctor: {} ok, {} warn, {} fail",
            self.checks.len() - self.failures() - self.warnings(),
            self.warnings(),
            self.failures()
        );
        out
    }

    /// Renders the report as JSON for tooling and support bundles.
    #[must_use]
    pub fn render_json(&self) -> String {
        let checks: Vec<serde_json::Value> = self
            .checks
            .iter()
            .map(|check| {
                let mut value = serde_json::json!({
                    "name": check.name,
                    "status": check.status.as_str(),
                    "detail": check.detail,
                });
                if let Some(code) = &check.code {
                    value["code"] = serde_json::Value::String(code.clone());
                }
                value
            })
            .collect();
        serde_json::to_string_pretty(&serde_json::json!({
            "healthy": self.is_healthy(),
            "checks": checks,
        }))
        .unwrap_or_else(|_| "{}".to_owned())
    }
}

/// Runs every read-only check and returns the report.
pub async fn run_doctor(options: DoctorOptions) -> DoctorReport {
    let mut checks = vec![
        check_update_root(&options.root),
        check_environment(&options.steam_home),
    ];

    let store = GenerationStore::open_existing(&options.root);
    let active = match &store {
        Ok(store) => match store.current_reference() {
            Ok(active) => {
                checks.push(match &active {
                    Some(generation) => {
                        Check::new("active generation", CheckStatus::Ok, generation.to_string())
                    }
                    None => Check::new(
                        "active generation",
                        CheckStatus::Fail,
                        "current reference is absent",
                    ),
                });
                active
            }
            Err(err) => {
                checks.push(Check::new(
                    "active generation",
                    CheckStatus::Fail,
                    err.to_string(),
                ));
                None
            }
        },
        Err(err) => {
            checks.push(Check::new(
                "active generation",
                CheckStatus::Fail,
                err.to_string(),
            ));
            None
        }
    };

    if let Some(generation) = &active {
        checks.push(check_generation_files(&options.root, generation));
        if let Ok(store) = &store {
            checks.push(check_generation_integrity(store, generation));
        }
    }
    checks.extend(check_update_state(&options.root, active.as_ref()));
    checks.push(check_plugin_leftovers(&options.plugins_dir));
    checks.push(check_privileged_plugins(&options.plugins_dir));
    checks.push(check_systemd_units(&options.systemd_dir));
    let expected_build = active
        .as_ref()
        .and_then(|generation| active_build_id(&options.root, generation));
    checks.extend(
        check_daemon(
            &options.ready_url,
            options.timeout,
            expected_build.as_deref(),
        )
        .await,
    );

    DoctorReport { checks }
}

/// Build identity recorded by the active generation, when `release.json` is readable.
fn active_build_id(root: &Path, generation: &crate::GenerationId) -> Option<String> {
    let raw = fs::read(
        root.join("generations")
            .join(generation.as_str())
            .join("release.json"),
    )
    .ok()?;
    let value: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    value
        .get("build_id")
        .and_then(|build| build.as_str())
        .map(str::to_owned)
}

fn check_update_root(root: &Path) -> Check {
    if root.is_dir() {
        Check::new("update root", CheckStatus::Ok, root.display().to_string())
    } else {
        Check::new(
            "update root",
            CheckStatus::Fail,
            format!("{} is not a directory", root.display()),
        )
    }
}

fn check_environment(home: &Path) -> Check {
    let environment = zerodeck_platform::detect_steam_environment(home);
    let steamos = environment
        .os
        .as_ref()
        .is_some_and(|release| release.id == "steamos");
    let marker_absent = environment.cef_marker == zerodeck_protocol::CefMarkerState::Absent;
    let marker_invalid = environment.cef_marker == zerodeck_protocol::CefMarkerState::Invalid;
    let status = if steamos && !marker_absent && !marker_invalid {
        CheckStatus::Ok
    } else {
        CheckStatus::Warn
    };
    let mut detail = environment.summary();
    if marker_absent {
        detail.push_str(
            " · next: enable Steam CEF debugging (installer opt-in or Steam developer settings) and restart Steam",
        );
    }
    if marker_invalid {
        detail.push_str(
            " · next: the marker path exists but is not a regular file; inspect it before enabling CEF debugging",
        );
    }
    let check = Check::new("environment", status, detail);
    if marker_absent {
        check.with_code("marker_absent")
    } else if marker_invalid {
        check.with_code("marker_invalid")
    } else {
        check
    }
}

fn check_generation_integrity(store: &GenerationStore, generation: &crate::GenerationId) -> Check {
    match store.verify_integrity(generation) {
        Ok((_, IntegrityState::Verified)) => Check::new(
            "generation integrity",
            CheckStatus::Ok,
            "content matches authenticated inventory",
        ),
        Ok((_, IntegrityState::LegacyUnverified)) => Check::new(
            "generation integrity",
            CheckStatus::Warn,
            "legacy generation has no authenticated integrity inventory; content is not proven",
        )
        .with_code("integrity_unverified"),
        Err(error) => Check::new("generation integrity", CheckStatus::Fail, error.to_string())
            .with_code("integrity_mismatch"),
    }
}

fn check_generation_files(root: &Path, generation: &crate::GenerationId) -> Check {
    use std::os::unix::fs::PermissionsExt;

    let dir = root.join("generations").join(generation.as_str());
    let required = [
        "release.json",
        "bin/zerodeckd",
        "frontend/index.js",
        "python/zerodeck_py_host/__init__.py",
    ];
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|relative| !dir.join(relative).is_file())
        .collect();
    let not_executable: Vec<&str> = ["bin/zerodeckd"]
        .iter()
        .copied()
        .filter(|binary| {
            fs::metadata(dir.join(binary)).is_ok_and(|meta| meta.permissions().mode() & 0o111 == 0)
        })
        .collect();
    if missing.is_empty() && not_executable.is_empty() {
        Check::new(
            "generation files",
            CheckStatus::Ok,
            format!("{} entries present", required.len()),
        )
    } else {
        let mut problems = Vec::new();
        if !missing.is_empty() {
            problems.push(format!("missing: {}", missing.join(", ")));
        }
        if !not_executable.is_empty() {
            problems.push(format!("not executable: {}", not_executable.join(", ")));
        }
        Check::new(
            "generation files",
            CheckStatus::Fail,
            format!("{} under {}", problems.join("; "), dir.display()),
        )
    }
}

fn check_update_state(root: &Path, active: Option<&crate::GenerationId>) -> Vec<Check> {
    let state = StateStore::new(root.join("state/update.json"));
    let persisted = match state.read() {
        Ok(persisted) => persisted,
        Err(err) if is_permission_denied(&err) => match crate::public_status::read_status(root) {
            Ok(Some(public)) => return checks_from_public(root, active, &public),
            _ => {
                return vec![Check::new(
                    "update state",
                    CheckStatus::Warn,
                    "private state is not readable and no public snapshot exists; run with sudo for full detail",
                )];
            }
        },
        Err(err) => {
            return vec![Check::new(
                "update state",
                CheckStatus::Fail,
                err.to_string(),
            )];
        }
    };

    let mut checks = Vec::new();
    match &persisted.pending {
        Some(pending) => checks.push(Check::new(
            "pending transaction",
            CheckStatus::Warn,
            format!("candidate {} ({:?})", pending.candidate(), pending.phase),
        )),
        None => checks.push(Check::new("pending transaction", CheckStatus::Ok, "none")),
    }
    if persisted.quarantined.is_empty() {
        checks.push(Check::new("quarantine", CheckStatus::Ok, "none"));
    } else {
        checks.push(Check::new(
            "quarantine",
            CheckStatus::Warn,
            format!("{} generation(s) need review", persisted.quarantined.len()),
        ));
    }
    if let Some(error) = &persisted.last_error {
        checks.push(Check::new(
            "last update error",
            CheckStatus::Warn,
            error.clone(),
        ));
    }
    if let Some(active) = active {
        checks.push(check_confirmation(
            active,
            persisted.confirmed_generation(),
            persisted.pending.is_some(),
        ));
    }
    checks
}

fn is_permission_denied(error: &crate::UpdateError) -> bool {
    matches!(
        error,
        crate::UpdateError::Io { source, .. }
            if source.kind() == std::io::ErrorKind::PermissionDenied
    )
}

fn checks_from_public(
    root: &Path,
    active: Option<&crate::GenerationId>,
    public: &crate::PublicStatus,
) -> Vec<Check> {
    let mut checks = vec![Check::new(
        "update state",
        CheckStatus::Warn,
        "private state is not readable; reporting the public snapshot (run with sudo for full detail)",
    )];
    check_public_sidecar(root, "public status", &mut checks);
    match &public.pending {
        Some(pending) => checks.push(Check::new(
            "pending transaction",
            CheckStatus::Warn,
            format!(
                "candidate {} ({})",
                pending
                    .candidate
                    .as_ref()
                    .map_or_else(|| "host".to_owned(), ToString::to_string),
                pending.phase
            ),
        )),
        None => checks.push(Check::new("pending transaction", CheckStatus::Ok, "none")),
    }
    if public.quarantined == 0 {
        checks.push(Check::new("quarantine", CheckStatus::Ok, "none"));
    } else {
        checks.push(Check::new(
            "quarantine",
            CheckStatus::Warn,
            format!("{} generation(s) need review", public.quarantined),
        ));
    }
    if let Some(active) = active {
        checks.push(check_confirmation(
            active,
            public.last_confirmed.as_ref(),
            public.pending.is_some(),
        ));
    }
    checks
}

fn check_public_sidecar(root: &Path, label: &str, checks: &mut Vec<Check>) {
    if let Ok(metadata) = fs::metadata(crate::public_status::root_public_path(root))
        && metadata.permissions().mode() & 0o004 == 0
    {
        checks.push(Check::new(
            label,
            CheckStatus::Warn,
            "the public status snapshot is not readable by other users",
        ));
    }
}

fn check_confirmation(
    active: &crate::GenerationId,
    confirmed: Option<&crate::GenerationId>,
    pending: bool,
) -> Check {
    match confirmed {
        Some(confirmed) if confirmed == active => Check::new(
            "generation confirmation",
            CheckStatus::Ok,
            "current is the last confirmed generation",
        ),
        Some(_) if pending => Check::new(
            "generation confirmation",
            CheckStatus::Warn,
            "an activation is in progress",
        ),
        Some(confirmed) => Check::new(
            "generation confirmation",
            CheckStatus::Warn,
            format!("current {active} is not the last confirmed generation {confirmed}"),
        ),
        None => Check::new(
            "generation confirmation",
            CheckStatus::Warn,
            "no confirmed generation is recorded",
        ),
    }
}

fn check_privileged_plugins(plugins_dir: &Path) -> Check {
    if !plugins_dir.is_dir() {
        return Check::new(
            "privileged plugins",
            CheckStatus::Ok,
            "plugin store is not present",
        );
    }
    if zerodeck_platform::current_process_identity().euid != 0 {
        return Check::new(
            "privileged plugins",
            CheckStatus::Ok,
            "not running as root; ownership policy is not checked",
        );
    }
    match zerodeck_platform::check_secure_ancestors(plugins_dir)
        .and_then(|()| zerodeck_platform::check_root_only_tree(plugins_dir))
    {
        Ok(()) => Check::new(
            "privileged plugins",
            CheckStatus::Ok,
            "the plugin tree is root-controlled",
        ),
        Err(violation) => Check::new(
            "privileged plugins",
            CheckStatus::Warn,
            format!("root plugins will be refused: {violation}"),
        ),
    }
}

fn check_plugin_leftovers(plugins_dir: &Path) -> Check {
    if !plugins_dir.is_dir() {
        return Check::new(
            "plugin store",
            CheckStatus::Warn,
            format!("{} does not exist", plugins_dir.display()),
        );
    }
    let mut replacements = 0usize;
    let mut staging = 0usize;
    let mut downloads = 0usize;
    if let Ok(entries) = std::fs::read_dir(plugins_dir) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(hidden) = name.strip_prefix('.') else {
                continue;
            };
            if hidden.contains(".previous-") {
                replacements += 1;
            } else if hidden.ends_with(".extract-staging") {
                staging += 1;
            } else if hidden.starts_with("download-")
                && std::path::Path::new(hidden)
                    .extension()
                    .is_some_and(|ext| ext == "zip")
            {
                downloads += 1;
            }
        }
    }
    let leftovers = replacements + staging + downloads;
    if leftovers == 0 {
        Check::new(
            "plugin store",
            CheckStatus::Ok,
            plugins_dir.display().to_string(),
        )
    } else {
        Check::new(
            "plugin store",
            CheckStatus::Warn,
            format!(
                "interrupted replacements: {replacements}; staging trees: {staging}; abandoned \
                 downloads: {downloads} (the daemon removes them on its next start)"
            ),
        )
    }
}

fn check_systemd_units(dir: &Path) -> Check {
    let missing: Vec<&str> = EXPECTED_UNITS
        .iter()
        .copied()
        .filter(|unit| !dir.join(unit).is_file())
        .collect();
    if missing.is_empty() {
        Check::new(
            "systemd units",
            CheckStatus::Ok,
            format!("{} units", EXPECTED_UNITS.len()),
        )
    } else {
        Check::new(
            "systemd units",
            CheckStatus::Warn,
            format!("missing in {}: {}", dir.display(), missing.join(", ")),
        )
    }
}

async fn check_daemon(base: &str, timeout: Duration, expected_build: Option<&str>) -> Vec<Check> {
    let base = base.trim_end_matches('/');
    let client = match Client::builder().timeout(timeout).build() {
        Ok(client) => client,
        Err(err) => {
            return vec![Check::new(
                "daemon",
                CheckStatus::Fail,
                format!("cannot build HTTP client: {err}"),
            )];
        }
    };

    let health = client.get(format!("{base}{HEALTH_PATH}")).send().await;
    let health = match health {
        Ok(response) if response.status().is_success() => {
            Check::new("daemon", CheckStatus::Ok, base.to_owned())
        }
        Ok(response) => {
            return vec![Check::new(
                "daemon",
                CheckStatus::Fail,
                format!("{HEALTH_PATH} answered HTTP {}", response.status()),
            )];
        }
        Err(err) => {
            return vec![Check::new(
                "daemon",
                CheckStatus::Fail,
                format!("{HEALTH_PATH} failed: {err}"),
            )];
        }
    };

    let mut checks = vec![health];
    let token = match client.get(format!("{base}{TOKEN_PATH}")).send().await {
        Ok(response) if response.status().is_success() => response.text().await.unwrap_or_default(),
        _ => String::new(),
    };
    if token.trim().is_empty() {
        checks.push(Check::new(
            "daemon readiness",
            CheckStatus::Fail,
            format!("{TOKEN_PATH} did not return a token"),
        ));
        return checks;
    }
    let token = token.trim().to_owned();
    checks.push(check_readiness(&client, base, &token, expected_build).await);
    checks.push(check_steam(&client, base, &token).await);
    checks
}

async fn check_readiness(
    client: &Client,
    base: &str,
    token: &str,
    expected_build: Option<&str>,
) -> Check {
    match client
        .get(format!("{base}{READY_PATH}"))
        .header("X-Decky-Auth", token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let version = body["version"].as_str().unwrap_or("unknown");
            let build = body["build_id"].as_str().unwrap_or("unknown");
            if body["python_host_ready"].as_bool() == Some(false) {
                return Check::new(
                    "daemon readiness",
                    CheckStatus::Fail,
                    format!("v{version} cannot import the Python worker host"),
                );
            }
            if let Some(expected) = expected_build
                && build != expected
            {
                return Check::new(
                    "daemon readiness",
                    CheckStatus::Fail,
                    format!(
                        "the running daemon reports build {build}, but the active generation is \
                         {expected}; restart the service"
                    ),
                );
            }
            if body["safe_mode"].as_bool() == Some(true) {
                Check::new(
                    "daemon readiness",
                    CheckStatus::Warn,
                    format!("v{version}; safe mode is active (plugins are not running)"),
                )
            } else {
                Check::new(
                    "daemon readiness",
                    CheckStatus::Ok,
                    format!("v{version} (build {build})"),
                )
            }
        }
        Ok(response) => Check::new(
            "daemon readiness",
            CheckStatus::Fail,
            format!("{READY_PATH} answered HTTP {}", response.status()),
        ),
        Err(err) => Check::new(
            "daemon readiness",
            CheckStatus::Fail,
            format!("{READY_PATH} failed: {err}"),
        ),
    }
}

/// What a person should try next for a `/cef/status` reason code.
///
/// The daemon owns the codes; the CLI owns the wording, so a daemon update never ships user copy
/// and an older daemon still produces a runnable plan.
fn cef_next_action(code: &str) -> Option<&'static str> {
    match code {
        "debugger_unavailable" => Some(
            "start Steam, then confirm the local debugger is reachable on 127.0.0.1:8080 and reopen the panel",
        ),
        "debugger_timeout" => {
            Some("Steam's debugger did not answer; wait for Steam to finish starting, then retry")
        }
        "no_eligible_context" => {
            Some("Steam is reachable but its GamepadUI context is not; open Gaming Mode and retry")
        }
        "context_gone" => Some("wait for the Gaming Mode UI, then open the panel again"),
        "bootstrap_failed" => {
            Some("restart Steam and reopen the panel; repeated failures consume the attempt budget")
        }
        "confirmation_timeout" => Some(
            "the page loaded the bundle but did not mount; wait for Steam to become idle and reopen the panel",
        ),
        "waiting_for_qam_mount" => Some("the bundle connected; wait a moment or reopen the panel"),
        "heartbeat_lost" => Some("the mounted panel stopped responding; reopen it"),
        "runtime_incompatible" => Some(
            "this Steam client cannot bootstrap the loader; restart Steam or use a supported client",
        ),
        "safe_mode" => Some("fix the reported cause, then run zerodeck reset-cef"),
        _ => None,
    }
}

async fn check_steam(client: &Client, base: &str, token: &str) -> Check {
    match client
        .get(format!("{base}{CEF_PATH}"))
        .header("X-Decky-Auth", token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let state = body["state"].as_str().unwrap_or("unknown");
            let runtime = body["client"]["runtime"].as_str().unwrap_or("unknown");
            let code = body["reason_code"].as_str().map(str::to_owned);
            let mut detail = state.to_owned();
            if let Some(strategy) = body["client"]["strategy"].as_str() {
                detail = format!("{detail} · {strategy}");
            }
            if let Some(reason) = body["reason"].as_str() {
                // The top-level reason explains discovery and supervision failures, not only an
                // incompatible runtime; omitting it left the physical failure with no next step.
                detail = format!("{detail} · {reason}");
            } else if runtime == "incompatible"
                && let Some(reason) = body["client"]["reason"].as_str()
            {
                detail = format!("{detail} · {reason}");
            }
            if let Some(qam) = body.get("qam") {
                let surface = qam["surface"].as_str().unwrap_or("unknown");
                let phase = qam["phase"].as_str().unwrap_or("unknown");
                let registered = qam["registered"].as_bool().unwrap_or(false);
                let mounted = qam["mounted"].as_bool().unwrap_or(false);
                let visible = qam["visible"].as_bool().unwrap_or(false);
                detail = format!(
                    "{detail} · qam {surface}/{phase} registered={registered} mounted={mounted} visible={visible}"
                );
            }
            if let Some(action) = code.as_deref().and_then(cef_next_action) {
                detail = format!("{detail} · next: {action}");
            }
            let status = if state == "active" {
                CheckStatus::Ok
            } else {
                CheckStatus::Warn
            };
            let check = Check::new("steam integration", status, detail);
            match code {
                Some(code) => check.with_code(code),
                None => check,
            }
        }
        Ok(response) => Check::new(
            "steam integration",
            CheckStatus::Warn,
            format!(
                "{CEF_PATH} answered HTTP {} (the CEF supervisor is disabled or unavailable)",
                response.status()
            ),
        )
        .with_code("cef_status_unavailable"),
        Err(err) => Check::new(
            "steam integration",
            CheckStatus::Warn,
            format!("{CEF_PATH} failed: {err}"),
        )
        .with_code("cef_status_unavailable"),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-doctor-{label}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    #[test]
    fn an_invalid_marker_path_is_reported_with_its_own_code() {
        let home = TempDir::new("invalid-marker");
        let root = home.0.join(".steam/steam");
        std::fs::create_dir_all(root.join(".cef-enable-remote-debugging"))
            .expect("directory marker");

        let check = super::check_environment(&home.0);

        assert_eq!(check.code.as_deref(), Some("marker_invalid"));
        assert!(check.detail.contains("not a regular file"));
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Serves the daemon endpoints doctor probes, with `health_status` controlling `/healthz` and
    /// `build_id` reported by `/readyz`.
    fn fake_daemon(health_status: &'static str, build_id: &'static str) -> String {
        fake_daemon_with_cef(health_status, build_id, "200 OK", r#"{"state":"active"}"#)
    }

    fn fake_daemon_with_cef(
        health_status: &'static str,
        build_id: &'static str,
        cef_status: &'static str,
        cef_body: &'static str,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake daemon");
        let port = listener.local_addr().expect("addr").port();
        thread::spawn(move || {
            for stream in listener.incoming().take(8) {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, body) = match path {
                    "/healthz" => (health_status, r#"{"status":"ok"}"#.to_owned()),
                    "/auth/token" => ("200 OK", "token".to_owned()),
                    "/readyz" => (
                        "200 OK",
                        format!(
                            r#"{{"version":"0.1.1","build_id":"{build_id}","python_host_ready":true,"safe_mode":false,"invocation_id":"i"}}"#
                        ),
                    ),
                    "/cef/status" => (cef_status, cef_body.to_owned()),
                    _ => ("404 Not Found", "{}".to_owned()),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    fn write_generation(root: &Path) -> String {
        use std::os::unix::fs::PermissionsExt;

        let generation = "a".repeat(64);
        let dir = root.join("generations").join(&generation);
        std::fs::create_dir_all(dir.join("bin")).expect("bin");
        std::fs::create_dir_all(dir.join("frontend")).expect("frontend");
        std::fs::create_dir_all(dir.join("python/zerodeck_py_host")).expect("python");
        std::fs::write(
            dir.join("release.json"),
            r#"{"schema":1,"version":"0.1.1","build_id":"b"}"#,
        )
        .expect("release.json");
        {
            let binary = "bin/zerodeckd";
            std::fs::write(dir.join(binary), "").expect("binary");
            std::fs::set_permissions(dir.join(binary), std::fs::Permissions::from_mode(0o755))
                .expect("chmod binary");
        }
        std::fs::write(dir.join("frontend/index.js"), "").expect("frontend");
        std::fs::write(dir.join("python/zerodeck_py_host/__init__.py"), "").expect("python host");
        std::fs::write(root.join("current"), &generation).expect("current");
        std::fs::create_dir_all(root.join("state")).expect("state dir");
        std::fs::write(
            root.join("state/update.json"),
            format!(r#"{{"schema":1,"last_confirmed":"{generation}"}}"#),
        )
        .expect("update state");
        generation
    }

    #[test]
    fn generation_integrity_distinguishes_verified_legacy_and_tampered() {
        let dir = TempDir::new("integrity");
        let generation = write_generation(&dir.0);
        let store = GenerationStore::new(&dir.0).expect("open store");
        let id = crate::GenerationId::new(generation).expect("generation id");

        let legacy = super::check_generation_integrity(&store, &id);
        assert_eq!(legacy.status, CheckStatus::Warn);
        assert_eq!(legacy.code.as_deref(), Some("integrity_unverified"));

        store
            .record_authenticated_tree(&id, &store.generation_dir(&id))
            .expect("record inventory");
        let verified = super::check_generation_integrity(&store, &id);
        assert_eq!(verified.status, CheckStatus::Ok);

        std::fs::write(
            store.generation_dir(&id).join("frontend/index.js"),
            b"tampered",
        )
        .expect("tamper generation");
        let tampered = super::check_generation_integrity(&store, &id);
        assert_eq!(tampered.status, CheckStatus::Fail);
        assert_eq!(tampered.code.as_deref(), Some("integrity_mismatch"));
    }

    #[test]
    fn healthy_installation_reports_ok() {
        let dir = TempDir::new("healthy");
        let generation = write_generation(&dir.0);
        let plugins = dir.0.join("plugins");
        std::fs::create_dir_all(&plugins).expect("plugins");
        let units = dir.0.join("units");
        std::fs::create_dir_all(&units).expect("units");
        for unit in EXPECTED_UNITS {
            std::fs::write(units.join(unit), "").expect("unit");
        }

        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: fake_daemon("200 OK", "b"),
                systemd_dir: units,
                plugins_dir: plugins,
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_secs(2),
            }));

        assert!(report.is_healthy(), "{}", report.render());
        assert_eq!(report.failures(), 0);
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.name == "active generation" && check.detail == generation)
        );
    }

    #[test]
    fn unreachable_daemon_fails() {
        let dir = TempDir::new("no-daemon");
        write_generation(&dir.0);
        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: "http://127.0.0.1:1".to_owned(),
                systemd_dir: dir.0.join("units"),
                plugins_dir: dir.0.join("plugins"),
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_millis(200),
            }));

        assert!(!report.is_healthy());
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.name == "daemon" && check.status == CheckStatus::Fail)
        );
    }

    #[test]
    fn parked_plugin_trees_and_missing_units_warn() {
        let dir = TempDir::new("warnings");
        write_generation(&dir.0);
        let plugins = dir.0.join("plugins");
        std::fs::create_dir_all(plugins.join(".demo.previous-0000")).expect("parked tree");
        std::fs::write(plugins.join(".download-1234.zip"), "").expect("abandoned download");

        let leftovers = check_plugin_leftovers(&plugins);
        assert_eq!(leftovers.status, CheckStatus::Warn);
        assert!(leftovers.detail.contains("abandoned downloads: 1"));
        assert!(leftovers.detail.contains("interrupted replacements: 1"));

        let units = check_systemd_units(&dir.0.join("missing-units"));
        assert_eq!(units.status, CheckStatus::Warn);
    }

    #[test]
    fn stale_running_daemon_build_fails() {
        let dir = TempDir::new("stale-build");
        write_generation(&dir.0);
        let plugins = dir.0.join("plugins");
        std::fs::create_dir_all(&plugins).expect("plugins");
        let units = dir.0.join("units");
        std::fs::create_dir_all(&units).expect("units");
        for unit in EXPECTED_UNITS {
            std::fs::write(units.join(unit), "").expect("unit");
        }

        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: fake_daemon("200 OK", "older-build"),
                systemd_dir: units,
                plugins_dir: plugins,
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_secs(2),
            }));

        assert!(!report.is_healthy());
        let readiness = report
            .checks
            .iter()
            .find(|check| check.name == "daemon readiness")
            .expect("readiness check");
        assert_eq!(readiness.status, CheckStatus::Fail);
        assert!(readiness.detail.contains("restart the service"));
    }

    #[test]
    fn json_report_lists_every_check() {
        let dir = TempDir::new("json");
        write_generation(&dir.0);
        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: "http://127.0.0.1:1".to_owned(),
                systemd_dir: dir.0.join("units"),
                plugins_dir: dir.0.join("plugins"),
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_millis(200),
            }));

        let value: serde_json::Value =
            serde_json::from_str(&report.render_json()).expect("json report");
        assert_eq!(value["healthy"], serde_json::json!(false));
        let checks = value["checks"].as_array().expect("checks array");
        assert_eq!(checks.len(), report.checks.len());
        assert!(checks.iter().all(|check| {
            check["name"].is_string()
                && matches!(check["status"].as_str(), Some("ok" | "warn" | "fail"))
                && check["detail"].is_string()
        }));
    }

    #[test]
    fn steam_discovery_reason_is_shown_with_a_next_action() {
        let dir = TempDir::new("steam-reason");
        write_generation(&dir.0);
        let plugins = dir.0.join("plugins");
        std::fs::create_dir_all(&plugins).expect("plugins");
        let units = dir.0.join("units");
        std::fs::create_dir_all(&units).expect("units");
        for unit in EXPECTED_UNITS {
            std::fs::write(units.join(unit), "").expect("unit");
        }

        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: fake_daemon_with_cef(
                    "200 OK",
                    "b",
                    "200 OK",
                    r#"{"state":"waiting_for_steam","reason":"Steam CEF debugger unavailable: connection refused","reason_code":"debugger_unavailable","client":{"runtime":"unknown"}}"#,
                ),
                systemd_dir: units,
                plugins_dir: plugins,
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_secs(2),
            }));

        let steam = report
            .checks
            .iter()
            .find(|check| check.name == "steam integration")
            .expect("steam check");
        assert_eq!(steam.status, CheckStatus::Warn);
        assert!(
            steam.detail.contains("connection refused"),
            "{}",
            steam.detail
        );
        assert!(steam.detail.contains("next:"), "{}", steam.detail);
        assert_eq!(steam.code.as_deref(), Some("debugger_unavailable"));

        let value: serde_json::Value =
            serde_json::from_str(&report.render_json()).expect("json report");
        let json_steam = value["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .find(|check| check["name"] == "steam integration")
            .expect("json steam");
        assert_eq!(json_steam["code"].as_str(), Some("debugger_unavailable"));
    }

    #[test]
    fn prepared_qam_is_reported_without_claiming_the_panel_is_ready() {
        let dir = TempDir::new("steam-qam-prepared");
        write_generation(&dir.0);
        let plugins = dir.0.join("plugins");
        std::fs::create_dir_all(&plugins).expect("plugins");
        let units = dir.0.join("units");
        std::fs::create_dir_all(&units).expect("units");
        for unit in EXPECTED_UNITS {
            std::fs::write(units.join(unit), "").expect("unit");
        }

        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: fake_daemon_with_cef(
                    "200 OK",
                    "q",
                    "200 OK",
                    r#"{"state":"active","qam":{"surface":"native","phase":"prepared","registered":false,"mounted":false,"visible":false},"client":{"runtime":"ready"}}"#,
                ),
                systemd_dir: units,
                plugins_dir: plugins,
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_secs(2),
            }));

        let steam = report
            .checks
            .iter()
            .find(|check| check.name == "steam integration")
            .expect("steam check");
        assert!(
            steam.detail.contains("qam native/prepared"),
            "{}",
            steam.detail
        );
        assert!(!steam.detail.contains("qam_ready=true"), "{}", steam.detail);
    }

    #[test]
    fn unavailable_cef_supervisor_is_not_reported_as_steam_closed() {
        let dir = TempDir::new("steam-disabled");
        write_generation(&dir.0);
        let plugins = dir.0.join("plugins");
        std::fs::create_dir_all(&plugins).expect("plugins");
        let units = dir.0.join("units");
        std::fs::create_dir_all(&units).expect("units");
        for unit in EXPECTED_UNITS {
            std::fs::write(units.join(unit), "").expect("unit");
        }

        let report = tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(run_doctor(DoctorOptions {
                root: dir.0.clone(),
                ready_url: fake_daemon_with_cef(
                    "200 OK",
                    "b",
                    "503 Service Unavailable",
                    "CEF supervisor is unavailable",
                ),
                systemd_dir: units,
                plugins_dir: plugins,
                steam_home: dir.0.join("steam-home"),
                timeout: Duration::from_secs(2),
            }));

        let steam = report
            .checks
            .iter()
            .find(|check| check.name == "steam integration")
            .expect("steam check");
        assert!(steam.detail.contains("disabled or unavailable"));
        assert_eq!(steam.code.as_deref(), Some("cef_status_unavailable"));
    }

    #[test]
    fn current_generation_without_confirmation_warns() {
        let generation = crate::GenerationId::new("a".repeat(64)).expect("generation id");
        assert_eq!(
            check_confirmation(&generation, Some(&generation), false).status,
            CheckStatus::Ok
        );
        assert_eq!(
            check_confirmation(&generation, None, false).status,
            CheckStatus::Warn
        );
        let other = crate::GenerationId::new("b".repeat(64)).expect("generation id");
        let pending = check_confirmation(&generation, Some(&other), true);
        assert_eq!(pending.status, CheckStatus::Warn);
        assert!(pending.detail.contains("in progress"));
    }
}
