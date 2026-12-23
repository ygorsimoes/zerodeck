//! Server configuration and shared application state.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::{Notify, Semaphore, broadcast, watch};
use uuid::Uuid;
use zerodeck_cef::{CefConfig, CefSupervisor};
use zerodeck_core::{
    CheckedHttpClient, DEFAULT_MAX_REMOTE_BINARY_BYTES, DEFAULT_MAX_ZIP_DOWNLOAD_BYTES,
    DiscoveredPlugin, LoaderEvent, OutboundHttpPolicy, PluginManager,
};
use zerodeck_plugin_host::{PluginEvent, PythonHostConfig};

use crate::ServerError;
use crate::admin::AdminBackend;
use crate::ws_sync::WsSyncCache;

/// Build identity compiled into this binary (`ZERODECK_BUILD_ID`, or `dev` for local builds).
#[must_use]
pub fn build_id() -> &'static str {
    match option_env!("ZERODECK_BUILD_ID") {
        Some(build_id) if !build_id.is_empty() => build_id,
        _ => "dev",
    }
}

/// Runtime configuration for the `ZeroDeck` HTTP/WebSocket server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub cef: CefConfig,
    pub python_host: PythonHostConfig,
    /// Interval between server keepalive pings; a client that misses one pong is disconnected.
    pub ws_ping_interval: Duration,
    /// Maximum size of a single inbound WebSocket message (and frame), in bytes.
    pub ws_max_message_bytes: usize,
    /// Optional path to the packaged `@zerodeck/frontend` dist directory.
    pub frontend_dir: Option<PathBuf>,
    /// Loader version reported by `/readyz`.
    pub version: String,
    /// Embedded loader build identity reported by `/readyz`.
    pub build_id: String,
    /// Whether the Python worker host was importable during startup.
    pub python_host_ready: bool,
    /// Whether the daemon is running in recovery mode without executing plugins.
    pub safe_mode: bool,
    /// systemd invocation identity of this daemon process, reported by `/readyz`.
    ///
    /// The updater compares it with `systemctl show -p InvocationID` so an old process or an
    /// unrelated endpoint cannot satisfy activation readiness.
    pub invocation_id: String,
    /// Snapshot written by `zerodeckctl update --check-only`, served by `zerodeck/update_status`.
    ///
    /// Read-only: the daemon never creates, locks or rewrites this file. `None` reports that no
    /// check has been recorded.
    pub update_status_path: Option<PathBuf>,
    /// Maximum compressed plugin ZIP archive size accepted by the installer.
    pub max_zip_download_bytes: usize,
    /// Maximum size of a single `remote_binary` download.
    pub max_remote_binary_bytes: usize,
    /// Connect timeout for outbound `/fetch` proxy requests.
    pub fetch_connect_timeout: Duration,
    /// Total response timeout for outbound `/fetch` proxy requests.
    pub fetch_response_timeout: Duration,
    /// Maximum number of completed unacknowledged replies kept in [`WsSyncCache`].
    pub ws_sync_cache_capacity: usize,
    /// Time-to-live for completed [`WsSyncCache`] entries.
    pub ws_sync_cache_ttl: Duration,
    /// Maximum number of calls one WebSocket connection runs at the same time.
    pub ws_max_in_flight_calls: usize,
    /// Maximum number of calls one connection may have waiting for a free slot; calls beyond
    /// in-flight + queued are rejected with `TooManyPendingCalls`.
    pub ws_max_queued_calls: usize,
    /// Maximum number of calls across every WebSocket connection.
    pub ws_max_in_flight_calls_global: usize,
    /// End-to-end deadline for one WebSocket or legacy HTTP call, including admission and queueing.
    pub rpc_timeout: Duration,
    /// Deadline for install/uninstall administration calls, which legitimately download and
    /// extract large archives and must not be cancelled by the short plugin-call budget.
    pub install_timeout: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 1337,
            cef: CefConfig::default(),
            python_host: PythonHostConfig::default(),
            ws_ping_interval: Duration::from_secs(30),
            ws_max_message_bytes: 16 * 1024 * 1024,
            frontend_dir: None,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            build_id: build_id().to_owned(),
            python_host_ready: false,
            safe_mode: false,
            invocation_id: String::new(),
            update_status_path: None,
            max_zip_download_bytes: DEFAULT_MAX_ZIP_DOWNLOAD_BYTES,
            max_remote_binary_bytes: DEFAULT_MAX_REMOTE_BINARY_BYTES,
            fetch_connect_timeout: Duration::from_secs(10),
            fetch_response_timeout: Duration::from_secs(60),
            ws_sync_cache_capacity: 256,
            ws_sync_cache_ttl: Duration::from_secs(300),
            ws_max_in_flight_calls: 64,
            ws_max_queued_calls: 1024,
            ws_max_in_flight_calls_global: 256,
            rpc_timeout: Duration::from_secs(60),
            install_timeout: Duration::from_mins(30),
        }
    }
}

/// Shared application state passed across Axum handlers and middleware.
#[derive(Debug, Clone)]
pub struct AppState {
    inner: Arc<AppStateInner>,
}

#[derive(Debug)]
pub(crate) enum PluginBackend {
    Static(Vec<DiscoveredPlugin>),
    Live(Arc<PluginManager>),
}

#[derive(Debug, Default)]
struct ActiveTasks {
    count: AtomicUsize,
    idle: Notify,
}

impl ActiveTasks {
    fn track(self: &Arc<Self>) -> ActiveTaskGuard {
        self.count.fetch_add(1, Ordering::AcqRel);
        ActiveTaskGuard {
            tracker: Arc::clone(self),
        }
    }

    async fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.idle.notified();
            if self.count.load(Ordering::Acquire) == 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.count.load(Ordering::Acquire) == 0;
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct ActiveTaskGuard {
    tracker: Arc<ActiveTasks>,
}

impl Drop for ActiveTaskGuard {
    fn drop(&mut self) {
        if self.tracker.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.tracker.idle.notify_waiters();
        }
    }
}

#[derive(Debug)]
struct AppStateInner {
    csrf_token: String,
    config: ServerConfig,
    backend: PluginBackend,
    http_client: CheckedHttpClient,
    ws_sync_cache: Arc<WsSyncCache>,
    global_call_slots: Arc<Semaphore>,
    cef_supervisor: Option<Arc<CefSupervisor>>,
    admin_backend: Option<Arc<dyn AdminBackend>>,
    shutdown_tx: watch::Sender<bool>,
    active_tasks: Arc<ActiveTasks>,
}

/// Builds an [`AppState`]. See [`AppState::builder`].
#[derive(Debug)]
pub struct AppStateBuilder {
    config: ServerConfig,
    backend: PluginBackend,
    http_client: Option<CheckedHttpClient>,
    cef_supervisor: Option<Arc<CefSupervisor>>,
    admin_backend: Option<Arc<dyn AdminBackend>>,
}

impl AppStateBuilder {
    /// Serves plugins and RPC from a live [`PluginManager`].
    #[must_use]
    pub fn manager(mut self, manager: Arc<PluginManager>) -> Self {
        self.backend = PluginBackend::Live(manager);
        self
    }

    /// Outbound client for `/fetch` (defaults to the production SSRF policy with the configured
    /// timeouts).
    #[must_use]
    pub fn http_client(mut self, client: CheckedHttpClient) -> Self {
        self.http_client = Some(client);
        self
    }

    /// Exposes the Steam CEF supervisor status and confirmation routes.
    #[must_use]
    pub fn cef_supervisor(mut self, supervisor: Arc<CefSupervisor>) -> Self {
        self.cef_supervisor = Some(supervisor);
        self
    }

    /// Exposes the typed QAM administration backend.
    #[must_use]
    pub fn admin_backend(mut self, backend: Arc<dyn AdminBackend>) -> Self {
        self.admin_backend = Some(backend);
        self
    }

    /// Creates the state with a fresh ephemeral auth token.
    pub fn build(self) -> Result<AppState, ServerError> {
        let http_client = match self.http_client {
            Some(client) => client,
            None => OutboundHttpPolicy::production()
                .with_timeouts(
                    Some(self.config.fetch_connect_timeout),
                    Some(self.config.fetch_response_timeout),
                )
                .build_checked_client()?,
        };
        Ok(AppState::from_parts(
            self.config,
            self.backend,
            http_client,
            self.cef_supervisor,
            self.admin_backend,
        ))
    }
}

impl AppState {
    /// Starts an [`AppStateBuilder`]; without a manager the state serves a static, empty plugin
    /// list, and without an HTTP client it builds one with the production SSRF policy.
    #[must_use]
    pub fn builder(config: ServerConfig) -> AppStateBuilder {
        AppStateBuilder {
            config,
            backend: PluginBackend::Static(Vec::new()),
            http_client: None,
            cef_supervisor: None,
            admin_backend: None,
        }
    }

    fn from_parts(
        config: ServerConfig,
        backend: PluginBackend,
        http_client: CheckedHttpClient,
        cef_supervisor: Option<Arc<CefSupervisor>>,
        admin_backend: Option<Arc<dyn AdminBackend>>,
    ) -> Self {
        let ws_sync_cache = Arc::new(WsSyncCache::new(
            config.ws_sync_cache_capacity,
            config.ws_sync_cache_ttl,
        ));
        let global_call_slots =
            Arc::new(Semaphore::new(config.ws_max_in_flight_calls_global.max(1)));
        let (shutdown_tx, _) = watch::channel(false);
        let active_tasks = Arc::new(ActiveTasks::default());
        Self {
            inner: Arc::new(AppStateInner {
                csrf_token: Uuid::new_v4().to_string(),
                config,
                backend,
                http_client,
                ws_sync_cache,
                global_call_slots,
                cef_supervisor,
                admin_backend,
                shutdown_tx,
                active_tasks,
            }),
        }
    }

    /// Returns the daemon's active CSRF token.
    #[must_use]
    pub fn csrf_token(&self) -> &str {
        &self.inner.csrf_token
    }

    /// Plugin metadata source: a live manager or a static discovered list.
    pub(crate) fn backend(&self) -> &PluginBackend {
        &self.inner.backend
    }

    /// Returns the active server configuration.
    #[must_use]
    pub fn config(&self) -> &ServerConfig {
        &self.inner.config
    }

    pub(crate) fn http_client(&self) -> &CheckedHttpClient {
        &self.inner.http_client
    }

    pub(crate) fn ws_sync_cache(&self) -> &Arc<WsSyncCache> {
        &self.inner.ws_sync_cache
    }

    pub(crate) fn global_call_slots(&self) -> Arc<Semaphore> {
        Arc::clone(&self.inner.global_call_slots)
    }

    /// Steam CEF supervisor when the daemon started one.
    pub(crate) fn cef_supervisor(&self) -> Option<&Arc<CefSupervisor>> {
        self.inner.cef_supervisor.as_ref()
    }

    /// Typed QAM administration backend, when one was installed.
    pub(crate) fn admin_backend(&self) -> Option<&Arc<dyn AdminBackend>> {
        self.inner.admin_backend.as_ref()
    }

    /// Signal open WebSocket sessions and server background tasks to shut down gracefully.
    pub fn begin_shutdown(&self) {
        let _ = self.inner.shutdown_tx.send(true);
    }

    /// Whether shutdown has begun; new admissions are refused while this is true.
    pub(crate) fn is_shutting_down(&self) -> bool {
        *self.inner.shutdown_tx.borrow()
    }

    /// Returns the current inventory revision and plugin summaries.
    ///
    /// The revision is monotonic within the live manager; static mode has no mutations and uses
    /// revision 0.
    pub(crate) fn inventory_snapshot(&self) -> (u64, Vec<zerodeck_protocol::PluginSummary>) {
        match &self.inner.backend {
            PluginBackend::Live(manager) => {
                let (revision, summaries) = manager.inventory_snapshot();
                (
                    revision,
                    summaries
                        .iter()
                        .map(crate::ws::dispatch::plugin_summary_dto)
                        .collect(),
                )
            }
            PluginBackend::Static(plugins) => {
                let safe_mode = self.inner.config.safe_mode;
                (
                    0,
                    plugins
                        .iter()
                        .map(|plugin| crate::ws::dispatch::static_plugin_summary(plugin, safe_mode))
                        .collect(),
                )
            }
        }
    }

    /// Subscribe to server shutdown signals.
    pub(crate) fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.inner.shutdown_tx.subscribe()
    }

    /// Track an active WebSocket RPC task for graceful shutdown draining.
    pub(crate) fn track_task(&self) -> ActiveTaskGuard {
        self.inner.active_tasks.track()
    }

    /// Wait up to `timeout` for all tracked in-flight server RPC tasks to finish.
    pub async fn wait_for_tasks(&self, timeout: Duration) -> bool {
        self.inner.active_tasks.wait_idle(timeout).await
    }

    pub(crate) fn subscribe_plugin_events(&self) -> Option<broadcast::Receiver<PluginEvent>> {
        match &self.inner.backend {
            PluginBackend::Static(_) => None,
            PluginBackend::Live(manager) => Some(manager.subscribe_events()),
        }
    }

    pub(crate) fn subscribe_loader_events(&self) -> Option<broadcast::Receiver<LoaderEvent>> {
        match &self.inner.backend {
            PluginBackend::Static(_) => None,
            PluginBackend::Live(manager) => Some(manager.subscribe_loader_events()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppState, PluginBackend, ServerConfig};

    #[test]
    fn app_state_builder_defaults_to_static_empty_backend() {
        let state = AppState::builder(ServerConfig::default())
            .build()
            .expect("build app state");
        assert!(matches!(state.backend(), PluginBackend::Static(plugins) if plugins.is_empty()));
        assert!(
            state
                .http_client()
                .policy()
                .validate_url("http://127.0.0.1:1337/")
                .is_err(),
            "the default client must use the production SSRF policy"
        );
    }
}
