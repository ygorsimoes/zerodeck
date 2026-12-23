//! `zerodeckd`: the `ZeroDeck` plugin loader daemon.

#![forbid(unsafe_code)]

mod admin;
mod install;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Parser;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;
use zerodeck_cef::{
    CefConfig, CefHandle, CefStatus, CefSupervisor, CefSupervisorConfig, CefTiming, LiveCefDriver,
    QamModeSnapshot, spawn_supervisor,
};
use zerodeck_core::{
    InstallerLimits, OutboundHttpPolicy, PluginManager, SettingsManager, discover_plugins,
    start_debug_watcher,
};
use zerodeck_platform::PlatformPaths;
use zerodeck_plugin_host::{PythonHostConfig, SupervisorConfig};
use zerodeck_protocol::{QamPhase, QamRuntimeStatus, QamSurface, WsMessageType};
use zerodeck_server::{AppState, ServerConfig, serve};
#[derive(Debug, Parser)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent command-line switches, not a state machine"
)]
#[command(name = "zerodeckd", version, about = "ZeroDeck plugin loader daemon")]
struct Cli {
    /// Validate environment paths, settings, and plugin manifests then exit.
    #[arg(long)]
    check_config: bool,

    /// Probe the running daemon's /healthz endpoint (on --host/--port) and exit with status 0/1.
    #[arg(long)]
    healthcheck: bool,

    /// Bind host for the HTTP/WebSocket server: an IPv4/IPv6 address or a hostname.
    #[arg(long, env = "SERVER_HOST", default_value = "127.0.0.1")]
    host: String,

    /// Bind port for HTTP/WebSocket server.
    #[arg(long, env = "SERVER_PORT", default_value_t = 1337)]
    port: u16,

    /// Allow binding to a non-loopback address. This exposes the auth token endpoint to that
    /// network; only enable it behind a trusted port mapping or firewall.
    #[arg(
        long,
        env = "ZERODECK_ALLOW_NON_LOOPBACK",
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    allow_non_loopback: bool,

    /// Start `"root"` plugins even when a non-root user can modify their files. Development only:
    /// it hands root to whoever can write the plugin tree.
    #[arg(
        long,
        env = "ZERODECK_ALLOW_UNSAFE_ROOT_PLUGINS",
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    allow_unsafe_root_plugins: bool,

    /// Recovery mode: discover plugins but do not execute their backends or load their frontends.
    #[arg(
        long,
        env = "ZERODECK_SAFE_MODE",
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    safe_mode: bool,

    /// Internal: serve one immutable managed generation selected by systemd.
    #[arg(long, value_name = "PATH", hide = true)]
    managed_generation: Option<PathBuf>,
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .init();
}

/// Directories searched for `zerodeck_py_host`, in order. Release builds only look at install
/// locations: the working directory (`~/homebrew/services` under systemd) and the build tree may be
/// writable by the unprivileged user, and root plugins import this module.
fn python_host_candidates(exe_dir: Option<&Path>) -> Vec<PathBuf> {
    install_candidates(exe_dir, "python", "hosts/python")
}

/// Directories searched for the `@zerodeck/frontend` bundle, in order (same policy as
/// [`python_host_candidates`]).
fn frontend_candidates(exe_dir: Option<&Path>) -> Vec<PathBuf> {
    install_candidates(exe_dir, "frontend", "frontend/dist")
}

fn install_candidates(exe_dir: Option<&Path>, installed: &str, repo: &str) -> Vec<PathBuf> {
    let mut candidates = vec![Path::new("/opt/zerodeck").join(installed)];
    if let Some(dir) = exe_dir {
        candidates.push(dir.join("..").join(installed));
    }
    #[cfg(debug_assertions)]
    {
        candidates.push(PathBuf::from(repo));
        candidates.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(repo),
        );
    }
    #[cfg(not(debug_assertions))]
    let _ = repo;
    candidates
}

fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

const PYTHON_HOST_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Returns why `python3 -c "import zerodeck_py_host"` fails with the resolved `PYTHONPATH`, or
/// `None` when the worker host is importable.
async fn probe_python_host(cfg: &PythonHostConfig) -> Option<String> {
    let python = &cfg.python_bin;
    let python_path = cfg
        .host_module_path
        .clone()
        .or_else(|| std::env::var("PYTHONPATH").ok().filter(|v| !v.is_empty()));
    let mut cmd = tokio::process::Command::new(python);
    cmd.args(["-c", "import zerodeck_py_host"])
        .env_clear()
        // `-c` puts the working directory on `sys.path`: probe from `/` so a planted module in a
        // user-writable working directory is never imported by a root daemon.
        .current_dir("/")
        // A root daemon must not leave root-owned `__pycache__` in the worker host's directory.
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    if let Some(path) = &python_path {
        cmd.env("PYTHONPATH", path);
    }
    let shown_path = python_path.as_deref().unwrap_or("<unset>");

    let output = match tokio::time::timeout(PYTHON_HOST_PROBE_TIMEOUT, cmd.output()).await {
        Err(_) => {
            return Some(format!(
                "`{python} -c \"import zerodeck_py_host\"` did not finish within \
                 {PYTHON_HOST_PROBE_TIMEOUT:?} (PYTHONPATH={shown_path})"
            ));
        }
        Ok(Err(err)) => {
            return Some(format!(
                "cannot run `{python}` for the Python worker host: {err}"
            ));
        }
        Ok(Ok(output)) => output,
    };
    if output.status.success() {
        return None;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no error output");
    Some(format!(
        "the Python worker host `zerodeck_py_host` is not importable by `{python}` \
         (PYTHONPATH={shown_path}): {detail}"
    ))
}

/// Resolves the `zerodeck_py_host` module search path from `PYTHONPATH` or standard install/repo
/// locations.
fn resolve_python_host_path() -> Option<String> {
    if let Ok(env_path) = std::env::var("PYTHONPATH")
        && !env_path.is_empty()
    {
        return Some(env_path);
    }

    python_host_candidates(current_exe_dir().as_deref())
        .into_iter()
        .find(|dir| dir.join("zerodeck_py_host").is_dir())
        .map(|dir| dir.canonicalize().unwrap_or(dir).display().to_string())
}

/// Resolves the packaged `@zerodeck/frontend` directory from `ZERODECK_FRONTEND_DIR` or standard
/// install/repo locations.
fn resolve_frontend_path() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("ZERODECK_FRONTEND_DIR")
        && !env_dir.is_empty()
    {
        let dir = PathBuf::from(&env_dir);
        if dir.is_dir() {
            return Some(dir.canonicalize().unwrap_or(dir));
        }
        warn!(path = %env_dir, "ZERODECK_FRONTEND_DIR does not point to a directory");
        return None;
    }

    frontend_candidates(current_exe_dir().as_deref())
        .into_iter()
        .find(|dir| dir.is_dir())
        .map(|dir| dir.canonicalize().unwrap_or(dir))
}

/// Resolves `host:port` (IP literal or hostname) to socket addresses.
async fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .with_context(|| format!("resolve listen address {host}:{port}"))?
        .collect();
    if addrs.is_empty() {
        bail!("listen address {host}:{port} resolved to no addresses");
    }
    Ok(addrs)
}

/// Refuses to bind anything but loopback addresses unless the operator opted in explicitly.
fn check_bind_policy(addrs: &[SocketAddr], allow_non_loopback: bool) -> Result<()> {
    let exposed: Vec<String> = addrs
        .iter()
        .filter(|addr| !addr.ip().is_loopback())
        .map(ToString::to_string)
        .collect();
    if exposed.is_empty() {
        return Ok(());
    }
    let exposed = exposed.join(", ");
    if allow_non_loopback {
        warn!(addresses = %exposed, "binding to a non-loopback address; the auth token is reachable from that network");
        return Ok(());
    }
    bail!(
        "refusing to bind non-loopback address(es) {exposed}: the daemon serves its auth token \
         over HTTP, so exposing it to a network allows remote code execution. Pass \
         --allow-non-loopback (or set ZERODECK_ALLOW_NON_LOOPBACK=1) to override"
    )
}

/// Maps a wildcard bind address (`0.0.0.0` / `::`) to the matching loopback address to probe.
fn probe_target(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), addr.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), addr.port())
        }
        _ => addr,
    }
}

/// Binds the first address that accepts a listener (e.g. `localhost` may resolve to `::1` on a host
/// without IPv6, in which case `127.0.0.1` is used instead).
async fn bind_first(addrs: &[SocketAddr]) -> Result<TcpListener> {
    let mut last_error = None;
    for addr in addrs {
        match TcpListener::bind(addr).await {
            Ok(listener) => return Ok(listener),
            Err(err) => last_error = Some(anyhow::Error::new(err).context(format!("bind {addr}"))),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("no address to bind")))
}

async fn run_healthcheck(host: &str, port: u16) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .context("build healthcheck HTTP client")?;

    let mut last_error = None;
    for addr in resolve(host, port).await? {
        let url = format!("http://{}/healthz", probe_target(addr));
        match client.get(&url).send().await {
            Ok(response) if response.status().is_success() => return Ok(()),
            Ok(response) => {
                last_error = Some(anyhow::anyhow!(
                    "{url} returned status {}",
                    response.status()
                ));
            }
            Err(err) => last_error = Some(anyhow::Error::new(err).context(format!("probe {url}"))),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("no address to probe")))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    info!("received shutdown signal, draining ZeroDeck server");
}

/// Warns when the configured plugin root cannot be used for privileged workers.
#[cfg(unix)]
fn warn_about_writable_ancestors(paths: &PlatformPaths) {
    if zerodeck_platform::current_process_identity().euid != 0 {
        return;
    }
    let flagged = zerodeck_platform::non_root_writable_ancestors(paths.privileged_root());
    if flagged.is_empty() {
        return;
    }
    let flagged = flagged
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    warn!(
        paths = %flagged,
        "PRIVILEGED_PATH or its parents are writable by a non-root user; \
         the default launch policy will refuse root plugins here"
    );
}

/// Root that holds controller-owned state (`/home/.zerodeck` by default).
fn qam_state_root() -> PathBuf {
    std::env::var_os("ZERODECK_UPDATE_ROOT")
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from("/home/.zerodeck"), PathBuf::from)
}

/// Runtime QAM status written by the daemon for `zerodeck qam status` observability.
fn qam_runtime_path() -> PathBuf {
    qam_state_root().join("state/qam-mode-runtime.json")
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Effective native QAM mode: explicit environment first, then the root-owned controller state.
fn qam_mode() -> String {
    if let Ok(value) = std::env::var("ZERODECK_QAM_NATIVE")
        && matches!(value.as_str(), "off" | "auto" | "on")
    {
        return value;
    }
    let path = qam_state_root().join("state/qam-mode.json");
    let Ok(bytes) = std::fs::read(path) else {
        return "auto".to_owned();
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return "auto".to_owned();
    };
    match value.as_str() {
        Some("off" | "auto" | "on") => value.as_str().unwrap_or("auto").to_owned(),
        _ => "auto".to_owned(),
    }
}

/// Snapshot the controller writes when `zerodeckctl update --check-only` verifies the catalog.
///
/// The daemon only reads it (or reports `never`); `/home/.zerodeck` is the stock controller root.
fn update_check_path() -> PathBuf {
    std::env::var_os("ZERODECK_UPDATE_ROOT")
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from("/home/.zerodeck"), PathBuf::from)
        .join("state")
        .join("update-check.json")
}

/// Python host, frontend bundle and identity the daemon serves with.
struct LoaderPaths {
    python_host: PythonHostConfig,
    frontend_dir: Option<PathBuf>,
    version: String,
    build_id: String,
}

fn resolve_loader_paths(managed: Option<&install::ManagedGeneration>) -> LoaderPaths {
    if let Some(managed) = managed {
        info!(
            generation = %managed.root().display(),
            binary = %managed.binary().display(),
            release_version = %managed.release_version(),
            embedded_build_id = %zerodeck_server::build_id(),
            "serving one immutable managed loader generation"
        );
        LoaderPaths {
            python_host: PythonHostConfig {
                host_module_path: Some(managed.python_host_path().to_owned()),
                ..PythonHostConfig::default()
            },
            frontend_dir: Some(managed.frontend_dir().to_path_buf()),
            version: managed.release_version().to_owned(),
            build_id: zerodeck_server::build_id().to_owned(),
        }
    } else {
        LoaderPaths {
            python_host: PythonHostConfig {
                host_module_path: resolve_python_host_path(),
                ..PythonHostConfig::default()
            },
            frontend_dir: resolve_frontend_path(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            build_id: zerodeck_server::build_id().to_owned(),
        }
    }
}

/// Running CEF supervisor plus the task that persists safe mode across daemon restarts.
struct CefRuntime {
    handle: CefHandle,
    persistence: JoinHandle<()>,
    qam_status: JoinHandle<()>,
}

/// Starts Steam integration without making daemon startup depend on Steam being present.
fn start_cef(
    marker: PathBuf,
    frontend_base_url: String,
    config: &CefConfig,
) -> Option<(Arc<CefSupervisor>, CefRuntime)> {
    if std::env::var("ZERODECK_DISABLE_CEF").is_ok_and(|value| value == "1") {
        info!("CEF supervisor disabled by ZERODECK_DISABLE_CEF");
        return None;
    }
    if let Err(err) = config.validate() {
        warn!(error = %err, "CEF supervisor disabled");
        return None;
    }
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
    {
        Ok(client) => client,
        Err(err) => {
            warn!(error = %err, "failed to build the CEF HTTP client; supervisor disabled");
            return None;
        }
    };
    let driver = match LiveCefDriver::new(client, config.clone(), Duration::from_secs(5)) {
        Ok(driver) => driver,
        Err(err) => {
            warn!(error = %err, "CEF driver disabled");
            return None;
        }
    };
    let supervisor = match CefSupervisor::new(CefSupervisorConfig {
        daemon_instance: Uuid::new_v4().to_string(),
        frontend_base_url,
        timing: CefTiming::default(),
        enabled: true,
        qam_mode: qam_mode(),
    }) {
        Ok(supervisor) => Arc::new(supervisor),
        Err(err) => {
            warn!(error = %err, "CEF supervisor disabled");
            return None;
        }
    };
    // Re-read the effective mode on every supervisor iteration so `zerodeck qam off|auto|on`
    // reaches the running supervisor and an active page without a restart. The environment
    // override keeps priority because `qam_mode` checks it first.
    supervisor.set_qam_mode_source(qam_mode);
    if let Ok(raw) = std::fs::read(&marker)
        && let Some(value) = matching_safe_mode_marker(&raw)
    {
        let document = Some(value);
        let reason = document
            .as_ref()
            .and_then(|value| value.get("reason"))
            .and_then(|reason| reason.as_str())
            .map_or_else(|| "persisted CEF safe mode".to_owned(), str::to_owned);
        let failure = document
            .as_ref()
            .and_then(|value| value.get("last_failure"))
            .and_then(|failure| serde_json::from_value(failure.clone()).ok());
        supervisor.restore_safe_mode(reason, failure);
    }
    let persistence = spawn_cef_persistence(supervisor.subscribe(), marker);
    let qam_status = spawn_qam_runtime_status(
        supervisor.subscribe(),
        Arc::clone(&supervisor),
        qam_runtime_path(),
    );
    let handle = spawn_supervisor(Arc::new(driver), Arc::clone(&supervisor));
    info!(state = %supervisor.status().state, "CEF supervisor started");
    Some((
        supervisor,
        CefRuntime {
            handle,
            persistence,
            qam_status,
        },
    ))
}

fn qam_surface_name(surface: QamSurface) -> &'static str {
    match surface {
        QamSurface::None => "none",
        QamSurface::Native => "native",
        QamSurface::Overlay => "overlay",
    }
}

fn qam_phase_name(phase: QamPhase) -> &'static str {
    match phase {
        QamPhase::Waiting => "waiting",
        QamPhase::Prepared => "prepared",
        QamPhase::Ready => "ready",
        QamPhase::Degraded => "degraded",
        QamPhase::Failed => "failed",
    }
}

/// Builds one daemon runtime snapshot from the live supervisor view.
fn qam_runtime_payload(
    pid: u32,
    daemon_instance: &str,
    snapshot: &QamModeSnapshot,
    current: &CefStatus,
    updated_at: u64,
) -> QamRuntimeStatus {
    QamRuntimeStatus {
        schema: 1,
        pid,
        daemon_instance: daemon_instance.to_owned(),
        updated_at,
        mode: snapshot.active.clone(),
        desired: snapshot.desired.clone(),
        pending: snapshot.pending,
        surface: qam_surface_name(current.qam.surface).to_owned(),
        phase: qam_phase_name(current.qam.phase).to_owned(),
        state: current.state.clone(),
    }
}

/// Serializes the persisted fields without the observation timestamp, so an unchanged status does
/// not rewrite the runtime file.
fn qam_runtime_fingerprint(payload: &QamRuntimeStatus) -> String {
    let mut content = payload.clone();
    content.updated_at = 0;
    serde_json::to_string(&content).unwrap_or_default()
}

/// Persists the active mode and effective surface so `zerodeck qam status` can show whether a
/// saved preference has been applied by the running daemon.
fn spawn_qam_runtime_status(
    mut status: watch::Receiver<CefStatus>,
    supervisor: Arc<CefSupervisor>,
    path: PathBuf,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let pid = std::process::id();
        let daemon_instance = supervisor.daemon_instance();
        let mut last_payload: Option<String> = None;
        loop {
            let snapshot = supervisor.qam_mode_snapshot();
            let current = status.borrow().clone();
            let mut payload = qam_runtime_payload(pid, &daemon_instance, &snapshot, &current, 0);
            let fingerprint = qam_runtime_fingerprint(&payload);
            if last_payload.as_deref() != Some(fingerprint.as_str()) {
                last_payload = Some(fingerprint);
                payload.updated_at = unix_timestamp();
                let bytes = serde_json::to_string(&payload).unwrap_or_default();
                let write_path = path.clone();
                match tokio::task::spawn_blocking(move || {
                    zerodeck_platform::atomic_write_mode(&write_path, bytes.as_bytes(), 0o600)
                })
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => {
                        warn!(error = %err, path = %path.display(), "failed to persist QAM runtime status");
                    }
                    Err(err) => {
                        warn!(error = %err, path = %path.display(), "QAM runtime status task failed");
                    }
                }
            }
            if status.changed().await.is_err() {
                break;
            }
        }
    })
}

/// Parses a persisted safe-mode marker only when it belongs to this daemon build.
fn matching_safe_mode_marker(raw: &[u8]) -> Option<serde_json::Value> {
    let value = serde_json::from_slice::<serde_json::Value>(raw).ok()?;
    (value["build_id"].as_str() == Some(zerodeck_server::build_id())).then_some(value)
}

/// Persists safe mode while it is active and clears the marker once the operator resets it.
fn spawn_cef_persistence(
    mut status: watch::Receiver<CefStatus>,
    marker: PathBuf,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_payload: Option<String> = None;
        let mut cleared_marker = false;
        loop {
            let current = status.borrow().clone();
            if current.state == "safe_mode" {
                let payload = serde_json::json!({
                    "build_id":zerodeck_server::build_id(),
                    "reason": current.reason,
                    "state": current.state,
                    "last_failure": current.last_failure,
                })
                .to_string();
                if last_payload.as_deref() != Some(payload.as_str()) {
                    let marker_path = marker.clone();
                    let bytes = payload.clone();
                    match tokio::task::spawn_blocking(move || {
                        zerodeck_platform::atomic_write(&marker_path, bytes.as_bytes())
                    })
                    .await
                    {
                        Ok(Ok(())) => {
                            last_payload = Some(payload);
                            cleared_marker = false;
                        }
                        Ok(Err(err)) => {
                            warn!(error = %err, path = %marker.display(), "failed to persist CEF safe mode");
                        }
                        Err(err) => {
                            warn!(error = %err, path = %marker.display(), "CEF safe mode persistence task failed");
                        }
                    }
                }
            } else if !cleared_marker {
                last_payload = None;
                match tokio::fs::remove_file(&marker).await {
                    Ok(()) => cleared_marker = true,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        cleared_marker = true;
                    }
                    Err(err) => {
                        warn!(error = %err, path = %marker.display(), "failed to clear CEF safe-mode marker");
                    }
                }
            }
            if status.changed().await.is_err() {
                break;
            }
        }
    })
}

fn build_app_state(
    config: ServerConfig,
    manager: &Arc<PluginManager>,
    cef_supervisor: Option<Arc<CefSupervisor>>,
) -> Result<AppState> {
    let admin = admin::ControllerAdmin::from_env(config.version.clone(), config.build_id.clone());
    let mut builder = AppState::builder(config)
        .manager(Arc::clone(manager))
        .admin_backend(Arc::new(admin))
        .http_client(manager.http_client().clone());
    if let Some(supervisor) = cef_supervisor {
        builder = builder.cef_supervisor(supervisor);
    }
    builder.build().context("initialize server state")
}

/// Reads `ZERODECK_RPC_TIMEOUT_SECS`, falling back to the supervisor's default call budget.
fn rpc_call_timeout() -> Duration {
    let default = SupervisorConfig::default().call_timeout;
    let Some(raw) = std::env::var_os("ZERODECK_RPC_TIMEOUT_SECS") else {
        return default;
    };
    let parsed = raw
        .to_str()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0);
    if let Some(secs) = parsed {
        Duration::from_secs(secs)
    } else {
        warn!(
            value = ?raw,
            "ignoring invalid ZERODECK_RPC_TIMEOUT_SECS; using the default plugin call timeout"
        );
        default
    }
}

async fn start_plugin_manager(
    config: &ServerConfig,
    paths: PlatformPaths,
    settings: SettingsManager,
    plugins: Vec<zerodeck_core::DiscoveredPlugin>,
    python_host: PythonHostConfig,
    python_host_missing: Option<String>,
    policy: StartupPolicy,
) -> Result<Arc<PluginManager>> {
    let http_client = OutboundHttpPolicy::production()
        .with_timeouts(
            Some(config.fetch_connect_timeout),
            Some(config.fetch_response_timeout),
        )
        .build_checked_client()
        .context("initialize outbound HTTP client")?;
    let installer_limits = InstallerLimits {
        max_zip_download_bytes: config.max_zip_download_bytes,
        max_remote_binary_bytes: config.max_remote_binary_bytes,
        ..InstallerLimits::default()
    };
    let sup_config = SupervisorConfig {
        python_host,
        call_timeout: rpc_call_timeout(),
        ..SupervisorConfig::default()
    };
    let manager = Arc::new(
        PluginManager::builder(paths, settings)
            .plugins(plugins)
            .supervisor_config(sup_config)
            .loader_version(env!("CARGO_PKG_VERSION"))
            .http_client(http_client)
            .installer_limits(installer_limits)
            .safe_mode(policy.safe_mode)
            .build()
            .context("initialize plugin manager")?,
    );
    if let Some(reason) = python_host_missing {
        error!(reason = %reason, "Python worker host unavailable; backend plugins will not start");
        manager.set_python_host_missing(Some(reason));
    }
    if policy.allow_unsafe_root_plugins {
        warn!("--allow-unsafe-root-plugins is set: root plugins skip the ownership check");
        manager.set_allow_unsafe_root_plugins(true);
    }
    if let Err(err) = manager.start_all().await {
        warn!(error = %err, "one or more plugins failed during startup");
    }
    Ok(manager)
}

/// Boolean startup switches that come from the daemon's own command line or environment.
#[derive(Debug, Clone, Copy)]
struct StartupPolicy {
    allow_unsafe_root_plugins: bool,
    safe_mode: bool,
}

async fn run_daemon(
    cli: Cli,
    paths: PlatformPaths,
    settings: SettingsManager,
    plugins: Vec<zerodeck_core::DiscoveredPlugin>,
    generation: Option<install::ManagedGeneration>,
) -> Result<()> {
    let addrs = resolve(&cli.host, cli.port).await?;
    check_bind_policy(&addrs, cli.allow_non_loopback)?;
    #[cfg(unix)]
    warn_about_writable_ancestors(&paths);
    let cef_marker = paths.settings_dir().join("cef-safe-mode.json");

    let LoaderPaths {
        python_host,
        frontend_dir,
        version,
        build_id,
    } = resolve_loader_paths(generation.as_ref());
    let python_host_missing = probe_python_host(&python_host).await;
    let config = ServerConfig {
        host: cli.host,
        port: cli.port,
        cef: CefConfig::default(),
        python_host: python_host.clone(),
        frontend_dir,
        version,
        build_id,
        python_host_ready: python_host_missing.is_none(),
        safe_mode: cli.safe_mode,
        update_status_path: Some(update_check_path()),
        // systemd sets this for every service process and the updater compares it with the unit's
        // current `InvocationID` before accepting `/readyz` as the freshly started daemon.
        invocation_id: std::env::var("INVOCATION_ID").unwrap_or_default(),
        rpc_timeout: rpc_call_timeout(),
        ..ServerConfig::default()
    };
    let manager = start_plugin_manager(
        &config,
        paths,
        settings,
        plugins,
        python_host,
        python_host_missing,
        StartupPolicy {
            allow_unsafe_root_plugins: cli.allow_unsafe_root_plugins,
            safe_mode: cli.safe_mode,
        },
    )
    .await?;

    let listener = match bind_first(&addrs).await {
        Ok(listener) => listener,
        Err(err) => {
            manager.shutdown_all().await;
            return Err(err);
        }
    };
    let addr = listener.local_addr().context("read bound address")?;
    let cef = start_cef(
        cef_marker,
        format!("http://{}", probe_target(addr)),
        &config.cef,
    );
    let (cef_supervisor, cef_runtime) = match cef {
        Some((supervisor, runtime)) => (Some(supervisor), Some(runtime)),
        None => (None, None),
    };
    // Safe mode must not reload plugins or emit frontend reload events; skip the watcher
    // outright (the manager also hides debug plugins while safe mode is active).
    let watcher = if cli.safe_mode {
        None
    } else {
        match start_debug_watcher(Arc::clone(&manager)) {
            Ok(handle) => Some(handle),
            Err(err) => {
                warn!(error = %err, "failed to start debug hot-reload watcher");
                None
            }
        }
    };
    let frontend_dir = config
        .frontend_dir
        .as_ref()
        .map(|p| p.display().to_string());
    let state = build_app_state(config, &manager, cef_supervisor)?;

    info!(listen = %addr, frontend_dir = ?frontend_dir, "ZeroDeck daemon listening");
    if let Err(error) = sd_notify::notify(&[sd_notify::NotifyState::Ready]) {
        warn!(error = %error, "failed to notify systemd that the daemon is ready");
    }
    serve_until_shutdown(listener, state, Arc::clone(&manager), cef_runtime, watcher).await
}

/// Drains the server, active calls and administrative operations under one deadline that leaves
/// margin below the systemd unit's 15 s `TimeoutStopSec`, then tears down workers and helpers.
async fn serve_until_shutdown(
    listener: TcpListener,
    state: AppState,
    manager: Arc<PluginManager>,
    mut cef_runtime: Option<CefRuntime>,
    watcher: Option<zerodeck_core::DebugWatcherHandle>,
) -> Result<()> {
    // Stop admissions as soon as the termination signal arrives, then give the server, RPCs,
    // operations and teardown one shared budget instead of sequential timeouts that can exceed
    // the systemd stop deadline.
    let (shutdown_started_tx, shutdown_started_rx) = watch::channel(false);
    let mut shutdown_signal_rx = shutdown_started_tx.subscribe();
    let shutdown_state = state.clone();
    let signal_task = tokio::spawn(async move {
        shutdown_signal().await;
        shutdown_state.begin_shutdown();
        let _ = shutdown_started_tx.send(true);
    });
    let axum_shutdown = async move {
        let mut rx = shutdown_started_rx;
        while !*rx.borrow() {
            if rx.changed().await.is_err() {
                break;
            }
        }
    };
    let mut serve_future = Box::pin(serve(listener, state.clone(), axum_shutdown));
    let (serve_result, deadline) = tokio::select! {
        result = &mut serve_future => (
            result.context("serve HTTP/WS"),
            tokio::time::Instant::now() + Duration::from_secs(12),
        ),
        () = async {
            while !*shutdown_signal_rx.borrow() {
                if shutdown_signal_rx.changed().await.is_err() {
                    break;
                }
            }
        } => {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
            let result = if let Ok(result) =
                tokio::time::timeout_at(deadline, &mut serve_future).await
            {
                result.context("serve HTTP/WS")
            } else {
                warn!("HTTP/WebSocket server did not drain within the shutdown budget");
                Ok(())
            };
            (result, deadline)
        }
    };
    signal_task.abort();

    state.begin_shutdown();
    let tasks_finished =
        tokio::time::timeout_at(deadline, state.wait_for_tasks(Duration::from_secs(4)))
            .await
            .unwrap_or(false);
    if !tasks_finished {
        warn!("daemon shutting down with in-flight server calls still running");
    }
    let operations_finished = tokio::time::timeout_at(
        deadline,
        manager.wait_for_operations(Duration::from_secs(4)),
    )
    .await
    .unwrap_or(false);
    if !operations_finished {
        warn!("daemon shutting down with active plugin administrative operations still running");
    }
    let teardown = async {
        if let Some(runtime) = cef_runtime.take() {
            runtime.handle.shutdown().await;
            runtime.persistence.abort();
            runtime.qam_status.abort();
            let _ = tokio::fs::remove_file(qam_runtime_path()).await;
        }
        if let Some(watcher) = watcher {
            watcher.stop().await;
        }
        manager.shutdown_all().await;
    };
    if tokio::time::timeout_at(deadline, teardown).await.is_err() {
        warn!("daemon shutdown exceeded its common deadline; exiting with teardown pending");
    }
    serve_result
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    init_tracing();

    if cli.healthcheck {
        return run_healthcheck(&cli.host, cli.port).await;
    }

    let managed = match cli.managed_generation.as_deref() {
        Some(root) => {
            let managed = install::ManagedGeneration::resolve_from_env(root)?;
            managed.verify_running_binary()?;
            Some(managed)
        }
        None => None,
    };

    let paths = PlatformPaths::from_env();
    let settings = SettingsManager::open(paths.settings_dir().join("loader.json"))
        .context("load loader settings")?;
    // Repair an interrupted plugin replacement before discovery decides what is installed. The
    // validation-only mode stays read-only. Failure is fatal: starting with an unconfirmed or
    // ambiguous candidate would silently promote code the loader never validated.
    if !cli.check_config {
        zerodeck_core::reconcile_plugin_installations(&paths.plugins_dir())
            .context("reconcile interrupted plugin installations")?;
    }
    let plugins = discover_plugins(&paths.plugins_dir()).context("discover plugins")?;

    info!(
        version = env!("CARGO_PKG_VERSION"),
        protocol_call_code = WsMessageType::Call.as_i16(),
        plugins_dir = %paths.plugins_dir().display(),
        discovered_plugins = plugins.len(),
        settings_path = %settings.path().display(),
        "ZeroDeck configuration validated"
    );

    if cli.check_config {
        let addrs = resolve(&cli.host, cli.port).await?;
        check_bind_policy(&addrs, cli.allow_non_loopback)?;
        // A managed generation is only installable if its bundled worker host imports. Check the
        // same resolved path the daemon will hand to every plugin worker. Standalone installs
        // keep checking the bind policy only.
        if managed.is_some() {
            let loader = resolve_loader_paths(managed.as_ref());
            if let Some(reason) = probe_python_host(&loader.python_host).await {
                bail!("configuration check failed: {reason}");
            }
        }
        return Ok(());
    }

    run_daemon(cli, paths, settings, plugins, managed).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addrs(list: &[&str]) -> Vec<SocketAddr> {
        list.iter()
            .map(|a| a.parse().expect("socket addr"))
            .collect()
    }

    const EXE_DIR: &str = "/usr/local/bin";

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_candidates_exclude_cwd_and_manifest_dir() {
        let exe_dir = Path::new(EXE_DIR);
        assert_eq!(
            python_host_candidates(Some(exe_dir)),
            vec![
                PathBuf::from("/opt/zerodeck/python"),
                exe_dir.join("../python")
            ]
        );
        assert_eq!(
            frontend_candidates(Some(exe_dir)),
            vec![
                PathBuf::from("/opt/zerodeck/frontend"),
                exe_dir.join("../frontend")
            ]
        );
        assert_eq!(
            python_host_candidates(None),
            vec![PathBuf::from("/opt/zerodeck/python")]
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn debug_candidates_include_repo_paths() {
        let exe_dir = Path::new(EXE_DIR);
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(
            python_host_candidates(Some(exe_dir)),
            vec![
                PathBuf::from("/opt/zerodeck/python"),
                exe_dir.join("../python"),
                PathBuf::from("hosts/python"),
                manifest_dir.join("../../hosts/python"),
            ]
        );
        assert_eq!(
            frontend_candidates(Some(exe_dir)),
            vec![
                PathBuf::from("/opt/zerodeck/frontend"),
                exe_dir.join("../frontend"),
                PathBuf::from("frontend/dist"),
                manifest_dir.join("../../frontend/dist"),
            ]
        );
    }

    #[tokio::test]
    async fn probe_python_host_accepts_importable_host() {
        let host = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../hosts/python");
        let cfg = PythonHostConfig {
            host_module_path: Some(host.display().to_string()),
            ..PythonHostConfig::default()
        };
        assert_eq!(probe_python_host(&cfg).await, None);
    }

    #[tokio::test]
    async fn probe_python_host_reports_why_it_fails() {
        let missing_module = PythonHostConfig {
            host_module_path: Some("/nonexistent/zerodeck/python".to_owned()),
            ..PythonHostConfig::default()
        };
        let reason = probe_python_host(&missing_module)
            .await
            .expect("module outside PYTHONPATH is missing");
        assert!(reason.contains("zerodeck_py_host"), "{reason}");
        assert!(reason.contains("/nonexistent/zerodeck/python"), "{reason}");

        let missing_python = PythonHostConfig {
            python_bin: "/nonexistent/python3".to_owned(),
            host_module_path: None,
        };
        let reason = probe_python_host(&missing_python)
            .await
            .expect("missing interpreter");
        assert!(reason.contains("/nonexistent/python3"), "{reason}");
    }

    #[test]
    fn bind_policy_accepts_loopback_addresses() {
        for list in [
            &["127.0.0.1:1337"][..],
            &["[::1]:1337"],
            &["127.0.0.1:1337", "[::1]:1337"],
        ] {
            check_bind_policy(&addrs(list), false).expect("loopback is allowed");
        }
    }

    #[tokio::test]
    async fn bind_policy_accepts_resolved_localhost() {
        let resolved = resolve("localhost", 1337).await.expect("resolve localhost");
        check_bind_policy(&resolved, false).expect("localhost resolves to loopback only");
    }

    #[test]
    fn bind_policy_rejects_unspecified_and_lan_without_opt_in() {
        for list in [
            &["0.0.0.0:1337"][..],
            &["[::]:1337"],
            &["192.168.1.10:1337"],
            &["127.0.0.1:1337", "192.168.1.10:1337"],
        ] {
            let err = check_bind_policy(&addrs(list), false)
                .expect_err("non-loopback must be refused")
                .to_string();
            assert!(err.contains("--allow-non-loopback"), "{err}");
            assert!(err.contains("ZERODECK_ALLOW_NON_LOOPBACK"), "{err}");
        }
    }

    #[test]
    fn bind_policy_allows_any_address_with_opt_in() {
        for list in [
            &["0.0.0.0:1337"][..],
            &["[::]:1337"],
            &["192.168.1.10:1337"],
            &["127.0.0.1:1337", "192.168.1.10:1337"],
        ] {
            check_bind_policy(&addrs(list), true).expect("opt-in allows any address");
        }
    }

    #[tokio::test]
    async fn cef_safe_mode_marker_is_persisted_and_cleared() {
        let dir = std::env::temp_dir().join(format!("zd-cef-marker-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let marker = dir.join("cef-safe-mode.json");
        let status = |state: &str, reason: Option<&str>| CefStatus {
            state: state.to_owned(),
            reason: reason.map(str::to_owned),
            reason_code: None,
            attempt: None,
            context: None,
            qam_ready: false,
            qam: zerodeck_protocol::QamStatus::default(),
            consecutive_failures: 0,
            retry_in_ms: None,
            client: zerodeck_cef::CefClientStatus::default(),
            last_failure: None,
        };
        let (tx, rx) = watch::channel(status("waiting_for_steam", None));
        let task = spawn_cef_persistence(rx, marker.clone());

        tx.send(status("safe_mode", Some("repeated failures")))
            .expect("send safe mode");
        tokio::time::timeout(Duration::from_secs(2), async {
            while !marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("marker written");
        let raw = std::fs::read_to_string(&marker).expect("read marker");
        assert!(raw.contains("repeated failures"), "{raw}");
        assert!(
            raw.contains(zerodeck_server::build_id()),
            "safe mode must be scoped to the daemon build: {raw}"
        );

        tx.send(status("waiting_for_steam", None))
            .expect("send waiting");
        tokio::time::timeout(Duration::from_secs(2), async {
            while marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("marker cleared");

        task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cef_safe_mode_persistence_skips_redundant_writes() {
        let dir = std::env::temp_dir().join(format!("zd-cef-dedup-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let marker = dir.join("cef-safe-mode.json");
        let status = |state: &str, reason: Option<&str>, failures: usize| CefStatus {
            state: state.to_owned(),
            reason: reason.map(str::to_owned),
            reason_code: None,
            attempt: None,
            context: None,
            qam_ready: false,
            qam: zerodeck_protocol::QamStatus::default(),
            consecutive_failures: failures,
            retry_in_ms: None,
            client: zerodeck_cef::CefClientStatus::default(),
            last_failure: None,
        };
        let (tx, rx) = watch::channel(status("safe_mode", Some("first"), 1));
        let task = spawn_cef_persistence(rx, marker.clone());

        tokio::time::timeout(Duration::from_secs(2), async {
            while !marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("initial marker written");

        // Replace marker contents; an update whose persisted fields didn't change must not rewrite.
        std::fs::write(&marker, b"sentinel").expect("write sentinel");
        tx.send(status("safe_mode", Some("first"), 2))
            .expect("send unchanged safe-mode payload");
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(
            std::fs::read_to_string(&marker).expect("read sentinel"),
            "sentinel"
        );

        // Changing the persisted reason must rewrite the marker.
        tx.send(status("safe_mode", Some("second"), 3))
            .expect("send updated safe-mode payload");
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(raw) = std::fs::read_to_string(&marker)
                    && raw.contains("second")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("marker updated on payload change");

        task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn qam_runtime_payload_includes_the_cef_state_and_ignores_the_timestamp() {
        let snapshot = QamModeSnapshot {
            desired: "auto".to_owned(),
            active: Some("auto".to_owned()),
            pending: false,
        };
        let status = CefStatus {
            state: "active".to_owned(),
            reason: None,
            reason_code: None,
            attempt: Some("attempt-1".to_owned()),
            context: Some("ctx-1".to_owned()),
            qam_ready: true,
            qam: zerodeck_protocol::QamStatus {
                surface: QamSurface::Native,
                phase: QamPhase::Ready,
                registered: true,
                mounted: true,
                visible: false,
                reason: None,
            },
            consecutive_failures: 0,
            retry_in_ms: None,
            client: zerodeck_cef::CefClientStatus::default(),
            last_failure: None,
        };
        let first = qam_runtime_payload(42, "daemon-1", &snapshot, &status, 1_700_000_000);
        let value = serde_json::to_value(&first).expect("serialize runtime payload");
        assert_eq!(value["state"], "active");
        assert_eq!(value["mode"], "auto");
        assert_eq!(value["desired"], "auto");
        assert_eq!(value["pending"], false);
        assert_eq!(value["surface"], "native");
        assert_eq!(value["phase"], "ready");

        let second = qam_runtime_payload(42, "daemon-1", &snapshot, &status, 1_700_000_001);
        assert_eq!(
            qam_runtime_fingerprint(&first),
            qam_runtime_fingerprint(&second),
            "updated_at alone must not trigger a rewrite"
        );
    }

    #[test]
    fn safe_mode_marker_from_another_build_is_ignored() {
        let current = serde_json::json!({"build_id": zerodeck_server::build_id(), "reason": "x"});
        assert!(matching_safe_mode_marker(current.to_string().as_bytes()).is_some());
        let other = serde_json::json!({"build_id": "other-build", "reason": "x"});
        assert!(matching_safe_mode_marker(other.to_string().as_bytes()).is_none());
        assert!(matching_safe_mode_marker(b"not json").is_none());
    }
}
