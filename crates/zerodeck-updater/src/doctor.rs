//! Read-only diagnostics for a managed installation (`zerodeckctl doctor`).
//!
//! Every check reports `ok`, `warn` or `fail`; only `fail` makes the command exit non-zero.
//! Nothing here writes to disk, restarts a service or signs anything.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;

use crate::{GenerationStore, StateStore};

const HEALTH_PATH: &str = "/healthz";
const READY_PATH: &str = "/readyz";
const CEF_PATH: &str = "/cef/status";
const TOKEN_PATH: &str = "/auth/token";

/// Packaged systemd units a managed installation is expected to ship.
pub const EXPECTED_UNITS: &[&str] = &[
    "zerodeck.service",
    "zerodeck-apply.service",
    "zerodeck-recovery.service",
    "zerodeck-check.timer",
];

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
}

/// One named check and its outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
}

impl Check {
    fn new(name: impl Into<String>, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status,
            detail: detail.into(),
        }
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
}

/// Runs every read-only check and returns the report.
pub async fn run_doctor(options: DoctorOptions) -> DoctorReport {
    let mut checks = vec![check_update_root(&options.root)];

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
    }
    checks.extend(check_update_state(&options.root));
    checks.push(check_plugin_leftovers(&options.plugins_dir));
    checks.push(check_systemd_units(&options.systemd_dir));
    checks.extend(check_daemon(&options.ready_url, options.timeout).await);

    DoctorReport { checks }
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

fn check_generation_files(root: &Path, generation: &crate::GenerationId) -> Check {
    let dir = root.join("generations").join(generation.as_str());
    let required = [
        "release.json",
        "bin/zerodeckctl",
        "frontend/index.js",
        "python/zerodeck_py_host/__init__.py",
    ];
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|relative| !dir.join(relative).is_file())
        .collect();
    if missing.is_empty() {
        Check::new(
            "generation files",
            CheckStatus::Ok,
            format!("{} entries present", required.len()),
        )
    } else {
        Check::new(
            "generation files",
            CheckStatus::Fail,
            format!("missing under {}: {}", dir.display(), missing.join(", ")),
        )
    }
}

fn check_update_state(root: &Path) -> Vec<Check> {
    let state = StateStore::new(root.join("state/update.json"));
    let persisted = match state.read() {
        Ok(persisted) => persisted,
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
            format!("candidate {} ({:?})", pending.candidate, pending.phase),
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
    checks
}

fn check_plugin_leftovers(plugins_dir: &Path) -> Check {
    if !plugins_dir.is_dir() {
        return Check::new(
            "plugin store",
            CheckStatus::Warn,
            format!("{} does not exist", plugins_dir.display()),
        );
    }
    let leftovers = std::fs::read_dir(plugins_dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
            .count()
    });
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
                "{leftovers} hidden entr(y/ies) left by an interrupted operation; the daemon \
                 reconciles them on its next start"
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

async fn check_daemon(base: &str, timeout: Duration) -> Vec<Check> {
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
    checks.push(check_readiness(&client, base, &token).await);
    checks.push(check_steam(&client, base, &token).await);
    checks
}

async fn check_readiness(client: &Client, base: &str, token: &str) -> Check {
    match client
        .get(format!("{base}{READY_PATH}"))
        .header("X-Decky-Auth", token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let version = body["version"].as_str().unwrap_or("unknown");
            if body["safe_mode"].as_bool() == Some(true) {
                Check::new(
                    "daemon readiness",
                    CheckStatus::Warn,
                    format!("v{version}; safe mode is active (plugins are not running)"),
                )
            } else {
                Check::new("daemon readiness", CheckStatus::Ok, format!("v{version}"))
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
            let status = if state == "active" {
                CheckStatus::Ok
            } else {
                CheckStatus::Warn
            };
            Check::new("steam integration", status, state)
        }
        Ok(response) => Check::new(
            "steam integration",
            CheckStatus::Warn,
            format!("{CEF_PATH} answered HTTP {}", response.status()),
        ),
        Err(err) => Check::new(
            "steam integration",
            CheckStatus::Warn,
            format!("{CEF_PATH} failed: {err}"),
        ),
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

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Serves the daemon endpoints doctor probes, with `health_status` controlling `/healthz`.
    fn fake_daemon(health_status: &'static str) -> String {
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
                        r#"{"version":"0.1.1","build_id":"b","python_host_ready":true,"safe_mode":false,"invocation_id":"i"}"#.to_owned(),
                    ),
                    "/cef/status" => ("200 OK", r#"{"state":"active"}"#.to_owned()),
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
        let generation = "a".repeat(64);
        let dir = root.join("generations").join(&generation);
        std::fs::create_dir_all(dir.join("bin")).expect("bin");
        std::fs::create_dir_all(dir.join("frontend")).expect("frontend");
        std::fs::create_dir_all(dir.join("python/zerodeck_py_host")).expect("python");
        std::fs::write(dir.join("release.json"), "{}").expect("release.json");
        std::fs::write(dir.join("bin/zerodeckctl"), "").expect("controller");
        std::fs::write(dir.join("frontend/index.js"), "").expect("frontend");
        std::fs::write(dir.join("python/zerodeck_py_host/__init__.py"), "").expect("python host");
        std::fs::write(root.join("current"), &generation).expect("current");
        generation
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
                ready_url: fake_daemon("200 OK"),
                systemd_dir: units,
                plugins_dir: plugins,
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

        let leftovers = check_plugin_leftovers(&plugins);
        assert_eq!(leftovers.status, CheckStatus::Warn);

        let units = check_systemd_units(&dir.0.join("missing-units"));
        assert_eq!(units.status, CheckStatus::Warn);
    }
}
