use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tracing::{debug, error, info, warn};
use zerodeck_platform::{PlatformPaths, PrivilegeTarget, lock_unpoisoned};
use zerodeck_protocol::{PluginIpcFromWorker, PluginIpcToWorker, WorkerStartup};

#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::{AsRawFd, BorrowedFd};
#[cfg(unix)]
use zerodeck_platform::{
    HostUserIdentity, check_root_only_tree, check_secure_ancestors, current_process_identity,
    ensure_owned_dir,
};

use crate::runtime::apply_base_env;
use crate::{BoxHostFuture, HostError, PluginRuntime, PluginSpawnSpec, PythonHostConfig};

/// Maximum newline-delimited JSON line accepted from a worker (4 MiB, matching `zerodeck-py-host`).
const MAX_IPC_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_LOG_LINE_BYTES: usize = 16 * 1024;
const STARTUP_OBSERVATION: Duration = Duration::from_secs(2);
const OBSERVATION_PROBE_TIMEOUT: Duration = Duration::from_secs(1);
/// Native SDK has no startup probe. Observe the process briefly after it connects so a
/// connect-then-exit backend is not confirmed as ready.
const NATIVE_READINESS_WINDOW: Duration = Duration::from_millis(250);
const INITIAL_PROBE: u8 = 0;
const OBSERVATION_PROBE: u8 = 1;

/// Lifecycle state of a supervised plugin worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginState {
    Stopped,
    Starting,
    Running,
    BackingOff,
    Failed,
    Stopping,
}

#[derive(Debug, Clone)]
struct WorkerStatus {
    state: PluginState,
    confirmed: bool,
    ever_confirmed: bool,
    initial_failure: Option<String>,
    failure: Option<String>,
}

impl WorkerStatus {
    fn new(state: PluginState) -> Self {
        Self {
            state,
            confirmed: false,
            ever_confirmed: false,
            initial_failure: None,
            failure: None,
        }
    }
}

/// Asynchronous event emitted by a plugin worker via `decky.emit(...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginEvent {
    pub plugin: String,
    pub event: String,
    pub args: Vec<Value>,
}

/// Tuning parameters for [`PluginSupervisor`] and worker lifecycle management.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorConfig {
    pub python_host: PythonHostConfig,
    pub startup_timeout: Duration,
    pub shutdown_timeout: Duration,
    /// Maximum time a single plugin call may take, including waiting for a worker slot, queued
    /// IPC bytes, and the reply. The worker keeps running when a call times out.
    pub call_timeout: Duration,
    /// Maximum number of calls one plugin may execute or queue concurrently.
    pub max_concurrent_calls: usize,
    /// Maximum caller bytes outstanding for one plugin (queued or executing).
    pub max_queued_call_bytes: usize,
    pub crash_window: Duration,
    pub max_crashes_in_window: usize,
    pub stability_window: Duration,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            python_host: PythonHostConfig::default(),
            startup_timeout: Duration::from_secs(15),
            shutdown_timeout: Duration::from_secs(5),
            call_timeout: Duration::from_secs(60),
            max_concurrent_calls: 16,
            max_queued_call_bytes: 8 * 1024 * 1024,
            crash_window: Duration::from_secs(60),
            max_crashes_in_window: 5,
            stability_window: Duration::from_secs(30),
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
        }
    }
}

/// Supervises out-of-process plugin workers, IPC channels, restarts, and shutdowns.
#[derive(Debug)]
pub struct PluginSupervisor {
    paths: PlatformPaths,
    config: SupervisorConfig,
    #[cfg(unix)]
    host_user: HostUserIdentity,
    #[cfg(not(unix))]
    fallback_home: PathBuf,
    events_tx: broadcast::Sender<PluginEvent>,
    plugins: Mutex<HashMap<String, Arc<ManagedPlugin>>>,
    lifecycle_lock: tokio::sync::Mutex<()>,
    shutting_down: Arc<AtomicBool>,
    allow_unsafe_root_plugins: Arc<AtomicBool>,
}

impl PluginSupervisor {
    /// Creates a new [`PluginSupervisor`] and resolves the unprivileged host identity.
    pub fn new(paths: PlatformPaths, config: SupervisorConfig) -> Result<Self, HostError> {
        #[cfg(unix)]
        let host_user = HostUserIdentity::resolve(&paths)?;
        #[cfg(not(unix))]
        let fallback_home = paths.user_home().to_path_buf();
        let (events_tx, _) = broadcast::channel(1024);
        Ok(Self {
            paths,
            config,
            #[cfg(unix)]
            host_user,
            #[cfg(not(unix))]
            fallback_home,
            events_tx,
            plugins: Mutex::new(HashMap::new()),
            lifecycle_lock: tokio::sync::Mutex::new(()),
            shutting_down: Arc::new(AtomicBool::new(false)),
            allow_unsafe_root_plugins: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Subscribes to asynchronous [`PluginEvent`] broadcasts from all workers.
    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<PluginEvent> {
        self.events_tx.subscribe()
    }

    /// Sets the daemon's explicit development override for privileged worker launches.
    pub fn set_allow_unsafe_root_plugins(&self, allow: bool) {
        self.allow_unsafe_root_plugins
            .store(allow, Ordering::Relaxed);
    }

    /// Returns the resolved unprivileged host username (used when building plugin envs).
    #[must_use]
    pub fn host_username(&self) -> &str {
        #[cfg(unix)]
        {
            &self.host_user.username
        }
        #[cfg(not(unix))]
        {
            "deck"
        }
    }

    /// Returns the resolved unprivileged host home directory (`DECKY_USER_HOME`).
    #[must_use]
    pub fn host_home_dir(&self) -> &Path {
        #[cfg(unix)]
        {
            &self.host_user.home_dir
        }
        #[cfg(not(unix))]
        {
            &self.fallback_home
        }
    }

    /// Spawns and begins supervising an active plugin worker, replacing any prior worker with the
    /// same manifest name.
    pub async fn spawn_plugin(
        &self,
        spec: PluginSpawnSpec,
    ) -> Result<Arc<ManagedPlugin>, HostError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.spawn_plugin_locked(spec).await
    }

    async fn spawn_plugin_locked(
        &self,
        spec: PluginSpawnSpec,
    ) -> Result<Arc<ManagedPlugin>, HostError> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(HostError::WorkerStopped);
        }

        let existing = {
            let mut guard = lock_unpoisoned(&self.plugins);
            guard.remove(&spec.manifest.name)
        };
        if let Some(old) = existing {
            let _ = old.shutdown(false).await;
        }

        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(HostError::WorkerStopped);
        }

        let managed = ManagedPlugin::start(
            spec.clone(),
            self.paths.clone(),
            self.config.clone(),
            #[cfg(unix)]
            self.host_user.clone(),
            self.events_tx.clone(),
            Arc::clone(&self.allow_unsafe_root_plugins),
            Arc::clone(&self.shutting_down),
        )
        .await?;

        let mut guard = lock_unpoisoned(&self.plugins);
        guard.insert(spec.manifest.name, Arc::clone(&managed));
        Ok(managed)
    }

    /// Invokes a method on a supervised plugin worker by `manifest.name`.
    pub async fn call_method(
        &self,
        plugin_name: &str,
        method: &str,
        args: Value,
        legacy: bool,
    ) -> Result<Value, HostError> {
        let managed = {
            let guard = lock_unpoisoned(&self.plugins);
            guard.get(plugin_name).cloned()
        }
        .ok_or_else(|| HostError::PluginNotFound(plugin_name.to_owned()))?;

        managed.call_method(method, args, legacy).await
    }

    /// Returns the current [`PluginState`] for a supervised plugin if registered.
    #[must_use]
    pub fn plugin_state(&self, plugin_name: &str) -> Option<PluginState> {
        self.plugin_status(plugin_name).map(|(state, _)| state)
    }

    /// Maximum time a worker gets to reach its ready observation.
    #[must_use]
    pub fn startup_timeout(&self) -> Duration {
        self.config.startup_timeout
    }

    /// Resource samples for every supervised worker, ordered by plugin name.
    #[must_use]
    pub fn plugin_resources(&self) -> Vec<(String, crate::proc_stats::WorkerResources)> {
        let guard = lock_unpoisoned(&self.plugins);
        let mut resources: Vec<_> = guard
            .iter()
            .filter_map(|(name, managed)| managed.resources().map(|sample| (name.clone(), sample)))
            .collect();
        resources.sort_by(|left, right| left.0.cmp(&right.0));
        resources
    }

    /// Returns the current state and startup failure, if any, from one worker snapshot.
    #[must_use]
    pub fn plugin_status(&self, plugin_name: &str) -> Option<(PluginState, Option<String>)> {
        let managed = lock_unpoisoned(&self.plugins).get(plugin_name).cloned()?;
        let status = managed.state_rx.borrow();
        Some((status.state, status.failure.clone()))
    }

    /// Gracefully stops a single supervised plugin (running `_uninstall` when `uninstall` is true).
    pub async fn shutdown_plugin(
        &self,
        plugin_name: &str,
        uninstall: bool,
    ) -> Result<(), HostError> {
        let _guard = self.lifecycle_lock.lock().await;
        let managed = {
            let mut guard = lock_unpoisoned(&self.plugins);
            guard.remove(plugin_name)
        }
        .ok_or_else(|| HostError::PluginNotFound(plugin_name.to_owned()))?;
        managed.shutdown(uninstall).await
    }

    /// Restarts a supervised plugin cleanly.
    pub async fn reload_plugin(&self, plugin_name: &str) -> Result<Arc<ManagedPlugin>, HostError> {
        let _guard = self.lifecycle_lock.lock().await;
        let spec = {
            let guard = lock_unpoisoned(&self.plugins);
            guard
                .get(plugin_name)
                .map(|m| m.spec.clone())
                .ok_or_else(|| HostError::PluginNotFound(plugin_name.to_owned()))?
        };
        self.spawn_plugin_locked(spec).await
    }

    /// Gracefully shuts down all supervised plugin workers concurrently.
    pub async fn shutdown_all(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let _guard = self.lifecycle_lock.lock().await;
        let all: Vec<Arc<ManagedPlugin>> = {
            let mut guard = lock_unpoisoned(&self.plugins);
            guard.drain().map(|(_, v)| v).collect()
        };

        let mut set = JoinSet::new();
        for plugin in all {
            set.spawn(async move {
                if let Err(err) = plugin.shutdown(false).await {
                    warn!(plugin = %plugin.spec.manifest.name, error = %err, "error shutting down plugin");
                }
            });
        }
        while set.join_next().await.is_some() {}
    }
}

#[derive(Debug, Default)]
struct PendingCalls {
    closed: bool,
    waiters: HashMap<String, oneshot::Sender<Result<Value, HostError>>>,
}

type SharedPendingCalls = Arc<Mutex<PendingCalls>>;

/// Removes a pending waiter when its call future is dropped, completing, cancelled or timed out.
#[derive(Debug)]
struct PendingWaiterGuard {
    pending: SharedPendingCalls,
    call_id: String,
}

impl Drop for PendingWaiterGuard {
    fn drop(&mut self) {
        lock_unpoisoned(&self.pending).waiters.remove(&self.call_id);
    }
}

/// Byte budget for caller data waiting in one worker's IPC writer queue.
#[derive(Debug)]
struct QueuedBytes {
    limit: usize,
    used: AtomicUsize,
    notify: Notify,
}

impl QueuedBytes {
    fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            used: AtomicUsize::new(0),
            notify: Notify::new(),
        }
    }

    /// Reserves `bytes` or waits until `deadline`. Returns `false` when the deadline expires.
    async fn reserve(&self, bytes: usize, deadline: tokio::time::Instant) -> bool {
        let bytes = bytes.min(self.limit);
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let used = self.used.load(Ordering::Acquire);
            if used.saturating_add(bytes) <= self.limit
                && self
                    .used
                    .compare_exchange(used, used + bytes, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return false;
            }
        }
    }

    fn release(&self, bytes: usize) {
        self.used.fetch_sub(bytes.min(self.limit), Ordering::AcqRel);
        self.notify.notify_waiters();
    }
}

/// One JSON line waiting for the worker writer, with the bytes reserved for it.
#[derive(Debug)]
struct QueuedLine {
    line: String,
    reserved: usize,
}

#[derive(Debug)]
struct ActiveWorker {
    write_tx: mpsc::Sender<QueuedLine>,
    pending: SharedPendingCalls,
    queued_bytes: Arc<QueuedBytes>,
    pid: u32,
}

enum SupervisorCmd {
    Shutdown {
        uninstall: bool,
        done: oneshot::Sender<Result<(), HostError>>,
    },
}

/// Handle to one supervised plugin worker process.
#[derive(Debug)]
pub struct ManagedPlugin {
    spec: PluginSpawnSpec,
    state_rx: watch::Receiver<WorkerStatus>,
    active: Arc<Mutex<Option<ActiveWorker>>>,
    cmd_tx: mpsc::Sender<SupervisorCmd>,
    startup_timeout: Duration,
    call_timeout: Duration,
    call_slots: Arc<tokio::sync::Semaphore>,
}

impl ManagedPlugin {
    async fn start(
        spec: PluginSpawnSpec,
        paths: PlatformPaths,
        config: SupervisorConfig,
        #[cfg(unix)] host_user: HostUserIdentity,
        events_tx: broadcast::Sender<PluginEvent>,
        allow_unsafe_root_plugins: Arc<AtomicBool>,
        shutting_down: Arc<AtomicBool>,
    ) -> Result<Arc<Self>, HostError> {
        let (state_tx, state_rx) = watch::channel(WorkerStatus::new(PluginState::Starting));
        let active = Arc::new(Mutex::new(None));
        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let (ready_tx, ready_rx) = oneshot::channel();

        let managed = Arc::new(Self {
            spec: spec.clone(),
            state_rx,
            active: Arc::clone(&active),
            cmd_tx,
            startup_timeout: config.startup_timeout,
            call_timeout: config.call_timeout,
            call_slots: Arc::new(tokio::sync::Semaphore::new(
                config.max_concurrent_calls.max(1),
            )),
        });

        let ctx = SupervisorTaskCtx {
            spec,
            paths,
            config,
            #[cfg(unix)]
            host_user,
            events_tx,
            state_tx,
            active,
            cmd_rx,
            allow_unsafe_root_plugins,
            shutting_down,
        };
        tokio::spawn(run_supervisor_loop(ctx, ready_tx));

        ready_rx.await.map_err(|_| HostError::WorkerStopped)??;
        Ok(managed)
    }

    /// Current resource sample for this worker, when it is running.
    #[must_use]
    pub fn resources(&self) -> Option<crate::proc_stats::WorkerResources> {
        let guard = lock_unpoisoned(&self.active);
        let worker = guard.as_ref()?;
        Some(crate::proc_stats::sample(worker.pid))
    }

    /// Current lifecycle state of this plugin worker.
    #[must_use]
    pub fn state(&self) -> PluginState {
        self.state_rx.borrow().state
    }

    /// Number of calls still waiting for a worker reply, for tests that must prove cleanup.
    #[cfg(test)]
    pub(crate) fn pending_calls_for_tests(&self) -> usize {
        let Some(worker) = lock_unpoisoned(&self.active)
            .as_ref()
            .map(|w| w.pending.clone())
        else {
            return 0;
        };
        lock_unpoisoned(&worker).waiters.len()
    }

    /// Waits for this generation to finish startup and its observation window.
    pub async fn wait_ready(
        &self,
        expected_generation: &str,
        timeout: Duration,
    ) -> Result<(), HostError> {
        if expected_generation != self.spec.generation {
            return Err(HostError::GenerationMismatch);
        }
        let mut rx = self.state_rx.clone();
        tokio::time::timeout(timeout, async {
            loop {
                {
                    let current = rx.borrow_and_update();
                    if let Some(reason) = &current.initial_failure {
                        return Err(HostError::StartupFailed(reason.clone()));
                    }
                    if current.confirmed {
                        return Ok(());
                    }
                    if let Some(reason) = &current.failure {
                        return Err(HostError::StartupFailed(reason.clone()));
                    }
                    if !matches!(current.state, PluginState::Starting | PluginState::Running) {
                        return Err(HostError::WorkerStopped);
                    }
                }
                rx.changed().await.map_err(|_| HostError::WorkerStopped)?;
            }
        })
        .await
        .map_err(|_| HostError::StartupTimeout)?
    }

    async fn wait_for_active_worker(&self) -> Result<ActiveWorkerHandle, HostError> {
        let mut rx = self.state_rx.clone();
        let deadline = tokio::time::Instant::now() + self.startup_timeout;
        loop {
            let current = rx.borrow_and_update().state;
            match current {
                PluginState::Running => {
                    let guard = lock_unpoisoned(&self.active);
                    if let Some(worker) = guard.as_ref() {
                        return Ok(ActiveWorkerHandle {
                            write_tx: worker.write_tx.clone(),
                            pending: Arc::clone(&worker.pending),
                            queued_bytes: Arc::clone(&worker.queued_bytes),
                        });
                    }
                    return Err(HostError::WorkerStopped);
                }
                PluginState::Starting => {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        return Err(HostError::StartupTimeout);
                    }
                    match tokio::time::timeout(remaining, rx.changed()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(_)) => return Err(HostError::WorkerStopped),
                        Err(_) => return Err(HostError::StartupTimeout),
                    }
                }
                PluginState::Failed => {
                    return Err(HostError::PluginFailed(self.spec.manifest.name.clone()));
                }
                PluginState::BackingOff | PluginState::Stopped | PluginState::Stopping => {
                    return Err(HostError::WorkerStopped);
                }
            }
        }
    }
}

struct ActiveWorkerHandle {
    write_tx: mpsc::Sender<QueuedLine>,
    pending: SharedPendingCalls,
    queued_bytes: Arc<QueuedBytes>,
}

impl PluginRuntime for ManagedPlugin {
    fn call_method<'a>(
        &'a self,
        method: &'a str,
        args: Value,
        legacy: bool,
    ) -> BoxHostFuture<'a, Value> {
        Box::pin(async move {
            if method.is_empty() || method.starts_with('_') {
                return Err(HostError::InvalidMethodName(method.to_owned()));
            }

            let timeout = self.call_timeout;
            let deadline = tokio::time::Instant::now() + timeout;
            let _slot = match tokio::time::timeout_at(deadline, self.call_slots.acquire()).await {
                Ok(Ok(slot)) => slot,
                Ok(Err(_)) => return Err(HostError::WorkerStopped),
                Err(_) => {
                    return Err(HostError::CallTimeout {
                        method: method.to_owned(),
                        timeout,
                    });
                }
            };
            let worker =
                match tokio::time::timeout_at(deadline, self.wait_for_active_worker()).await {
                    Ok(result) => result?,
                    Err(_) => {
                        return Err(HostError::CallTimeout {
                            method: method.to_owned(),
                            timeout,
                        });
                    }
                };
            let call = PluginIpcToWorker::new_call(method, args, legacy);
            let call_id = match &call {
                PluginIpcToWorker::Call { id, .. } => id.clone(),
                PluginIpcToWorker::Control { .. } | PluginIpcToWorker::StartupProbe { .. } => {
                    unreachable!()
                }
            };
            let encoded =
                serde_json::to_string(&call).map_err(zerodeck_protocol::ProtocolError::from)?;
            if encoded.len() > MAX_IPC_LINE_BYTES {
                return Err(HostError::CallTooLarge {
                    method: method.to_owned(),
                    max_bytes: MAX_IPC_LINE_BYTES,
                });
            }
            let queued_len = encoded.len();
            if !worker.queued_bytes.reserve(queued_len, deadline).await {
                return Err(HostError::CallTimeout {
                    method: method.to_owned(),
                    timeout,
                });
            }
            let (tx, rx) = oneshot::channel();
            {
                let mut pending = lock_unpoisoned(&worker.pending);
                if pending.closed {
                    worker.queued_bytes.release(queued_len);
                    return Err(HostError::WorkerStopped);
                }
                pending.waiters.insert(call_id.clone(), tx);
            }
            // The guard forgets the waiter on every exit path, including cancellation by an outer
            // deadline. A late reply is then ignored instead of retained until the worker exits.
            // The worker itself keeps running: the method may still be executing inside it.
            let _waiter = PendingWaiterGuard {
                pending: Arc::clone(&worker.pending),
                call_id,
            };

            let queued = QueuedLine {
                line: encoded,
                reserved: queued_len,
            };
            match tokio::time::timeout_at(deadline, worker.write_tx.send(queued)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    worker.queued_bytes.release(queued_len);
                    return Err(HostError::WorkerStopped);
                }
                Err(_) => {
                    worker.queued_bytes.release(queued_len);
                    return Err(HostError::CallTimeout {
                        method: method.to_owned(),
                        timeout,
                    });
                }
            }

            match tokio::time::timeout_at(deadline, rx).await {
                Ok(Ok(res)) => res,
                Ok(Err(_)) => Err(HostError::WorkerStopped),
                Err(_) => Err(HostError::CallTimeout {
                    method: method.to_owned(),
                    timeout,
                }),
            }
        })
    }

    fn shutdown(&self, uninstall: bool) -> BoxHostFuture<'_, ()> {
        Box::pin(async move {
            let (done_tx, done_rx) = oneshot::channel();
            if self
                .cmd_tx
                .send(SupervisorCmd::Shutdown {
                    uninstall,
                    done: done_tx,
                })
                .await
                .is_err()
            {
                return Ok(());
            }
            done_rx.await.unwrap_or(Ok(()))
        })
    }
}

struct SupervisorTaskCtx {
    spec: PluginSpawnSpec,
    paths: PlatformPaths,
    config: SupervisorConfig,
    #[cfg(unix)]
    host_user: HostUserIdentity,
    events_tx: broadcast::Sender<PluginEvent>,
    state_tx: watch::Sender<WorkerStatus>,
    active: Arc<Mutex<Option<ActiveWorker>>>,
    cmd_rx: mpsc::Receiver<SupervisorCmd>,
    allow_unsafe_root_plugins: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
}

impl SupervisorTaskCtx {
    fn set_state(&self, next: PluginState) {
        self.state_tx.send_modify(|status| {
            status.state = next;
            status.confirmed = false;
            if next == PluginState::Starting {
                status.failure = None;
            }
        });
    }

    fn record_failure(&self, reason: String) {
        self.state_tx.send_modify(|status| {
            if !status.ever_confirmed && status.initial_failure.is_none() {
                status.initial_failure = Some(reason.clone());
            }
            status.failure = Some(reason);
        });
    }
}

async fn run_supervisor_loop(
    mut ctx: SupervisorTaskCtx,
    initial_ready: oneshot::Sender<Result<(), HostError>>,
) {
    let mut initial_ready = Some(initial_ready);
    let mut restart = RestartState {
        recent_crashes: VecDeque::new(),
        backoff: ctx.config.initial_backoff,
        startup_failures: 0,
    };
    let env_python_path = std::env::var("PYTHONPATH").ok();

    loop {
        ctx.set_state(PluginState::Starting);
        let validation = tokio::select! {
            biased;
            command = ctx.cmd_rx.recv() => {
                acknowledge_stopped(&ctx, command);
                return;
            }
            result = validate_worker_launch(
                &ctx.paths,
                &ctx.spec,
                &ctx.allow_unsafe_root_plugins,
                ctx.config.python_host.host_module_path.as_deref()
                    .or(env_python_path.as_deref()),
            ) => result,
        };
        if let Err(err) = validation {
            let reason = err.to_string();
            warn!(plugin = %ctx.spec.manifest.name, %reason, "plugin worker launch refused");
            if let Some(tx) = initial_ready.take() {
                let _ = tx.send(Err(err));
            } else {
                ctx.record_failure(reason);
                ctx.set_state(PluginState::Failed);
                wait_for_shutdown_only(&mut ctx).await;
            }
            return;
        }
        let spawned_at = Instant::now();
        let spawn_result = spawn_worker_process(&mut ctx).await;
        if let Some(tx) = initial_ready.take() {
            let _ = tx.send(Ok(()));
        }

        let mut running = match spawn_result {
            Ok(worker) => worker,
            Err(HostError::WorkerStopped) => {
                ctx.set_state(PluginState::Stopped);
                return;
            }
            Err(err) => {
                error!(plugin = %ctx.spec.manifest.name, error = %err, "failed to spawn plugin worker");
                ctx.record_failure(err.to_string());
                restart.startup_failures = restart.startup_failures.saturating_add(1);
                if handle_unexpected_exit(
                    &mut ctx,
                    spawned_at,
                    &mut restart.recent_crashes,
                    &mut restart.backoff,
                    restart.startup_failures,
                )
                .await
                {
                    return;
                }
                restart.backoff = next_backoff(restart.backoff, ctx.config.max_backoff);
                continue;
            }
        };

        let exit_reason = wait_worker_or_command(&mut ctx, &mut running).await;
        let confirmed = ctx.state_tx.borrow().confirmed;
        ctx.set_state(PluginState::Stopping);
        fail_pending_calls(&running.pending);
        *lock_unpoisoned(&ctx.active) = None;
        if handle_worker_exit(
            &mut ctx,
            exit_reason,
            running,
            confirmed,
            spawned_at,
            &mut restart,
        )
        .await
        {
            return;
        }
    }
}

struct RestartState {
    recent_crashes: VecDeque<Instant>,
    backoff: Duration,
    startup_failures: usize,
}

async fn handle_worker_exit(
    ctx: &mut SupervisorTaskCtx,
    exit_reason: WorkerExit,
    running: RunningWorkerProcess,
    confirmed: bool,
    spawned_at: Instant,
    restart: &mut RestartState,
) -> bool {
    if let Some(socket_path) = running.socket_path.as_deref() {
        let _ = std::fs::remove_file(socket_path);
    }
    let reason = match exit_reason {
        WorkerExit::Shutdown { uninstall, done } => {
            let res = terminate_worker(running, uninstall, ctx.config.shutdown_timeout).await;
            ctx.set_state(PluginState::Stopped);
            let _ = done.send(res);
            return true;
        }
        WorkerExit::IpcClosed => {
            ctx.record_failure("plugin IPC reader terminated".to_owned());
            let _ = terminate_worker(running, false, ctx.config.shutdown_timeout).await;
            "plugin IPC reader terminated".to_owned()
        }
        WorkerExit::StartupFailed(reason) => {
            ctx.record_failure(reason.clone());
            let _ = terminate_worker(running, false, ctx.config.shutdown_timeout).await;
            reason
        }
        WorkerExit::Crashed(reason) => reason,
    };
    warn!(plugin = %ctx.spec.manifest.name, %reason, "plugin worker exited unexpectedly");
    ctx.record_failure(reason);
    if confirmed {
        restart.startup_failures = 0;
    } else {
        restart.startup_failures = restart.startup_failures.saturating_add(1);
    }
    handle_unexpected_exit(
        ctx,
        spawned_at,
        &mut restart.recent_crashes,
        &mut restart.backoff,
        restart.startup_failures,
    )
    .await
}

/// Checks the actual executable tree for every launch, including supervisor-owned retries.
async fn validate_worker_launch(
    paths: &PlatformPaths,
    spec: &PluginSpawnSpec,
    allow_unsafe_root_plugins: &AtomicBool,
    python_path: Option<&str>,
) -> Result<(), HostError> {
    // Native backends are only supported for unprivileged plugins. Refuse before touching the
    // filesystem so a `root` + `backend` manifest can never reach a privileged `execve`.
    if spec.backend.is_some() && spec.privilege_target() == PrivilegeTarget::Root {
        return Err(HostError::NativeRootPlugin(spec.manifest.name.clone()));
    }
    // A root daemon refuses privileged code from a writable tree; an unprivileged daemon cannot
    // grant root at all. Refusing before the launch keeps a `root` plugin from running with fewer
    // privileges than it declared, which would surface as misleading partial failures.
    #[cfg(unix)]
    if spec.privilege_target() == PrivilegeTarget::Root && current_process_identity().euid != 0 {
        return Err(HostError::RootPluginRequiresPrivileges(
            spec.manifest.name.clone(),
        ));
    }
    #[cfg(unix)]
    if spec.privilege_target() == PrivilegeTarget::Root && current_process_identity().euid == 0 {
        if allow_unsafe_root_plugins.load(Ordering::Relaxed) {
            warn!(plugin = %spec.manifest.name, "--allow-unsafe-root-plugins skips the ownership check");
            return Ok(());
        }
        let directory = paths.plugins_dir().join(&spec.directory);
        let entrypoint = spec.entrypoint.clone();
        let plugin = spec.manifest.name.clone();
        let python_path = python_path.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            // Shared ancestors make both plugin import roots reachable through a trusted path.
            check_secure_ancestors(&entrypoint)?;
            // Python loads vendored modules from DECKY_PLUGIN_DIR and starts in the entrypoint's
            // parent. Both import roots must be trusted.
            check_root_only_tree(&directory)?;
            if let Some(parent) = entrypoint.parent().filter(|parent| *parent != directory) {
                check_root_only_tree(parent)?;
            }
            // A root worker also imports the Python host and any other PYTHONPATH modules. Never
            // let a user-writable entry shadow root-owned code.
            if let Some(path) = python_path {
                for entry in std::env::split_paths(&path) {
                    if entry.as_os_str().is_empty() {
                        continue;
                    }
                    check_secure_ancestors(&entry)?;
                    check_root_only_tree(&entry)?;
                }
            }
            Ok(())
        })
        .await
        .map_err(|err| HostError::StartupFailed(format!("cannot validate `{plugin}`: {err}")))?
        .map_err(HostError::UnsafeRootPlugin)?;
    }
    #[cfg(not(unix))]
    let _ = (paths, spec, allow_unsafe_root_plugins, python_path);
    Ok(())
}

async fn handle_unexpected_exit(
    ctx: &mut SupervisorTaskCtx,
    spawned_at: Instant,
    recent_crashes: &mut VecDeque<Instant>,
    backoff: &mut Duration,
    startup_failures: usize,
) -> bool {
    if spawned_at.elapsed() >= ctx.config.stability_window {
        *backoff = ctx.config.initial_backoff;
        recent_crashes.clear();
    }
    if startup_failures >= ctx.config.max_crashes_in_window
        || record_crash_and_check_trip(recent_crashes, &ctx.config)
    {
        error!(
            plugin = %ctx.spec.manifest.name,
            window_secs = ctx.config.crash_window.as_secs(),
            max_crashes = ctx.config.max_crashes_in_window,
            "plugin tripped crash-loop circuit breaker"
        );
        ctx.set_state(PluginState::Failed);
        wait_for_shutdown_only(ctx).await;
        return true;
    }
    ctx.set_state(PluginState::BackingOff);
    if wait_backoff_or_shutdown(ctx, *backoff).await {
        ctx.set_state(PluginState::Stopped);
        return true;
    }
    *backoff = next_backoff(*backoff, ctx.config.max_backoff);
    false
}

fn acknowledge_stopped(ctx: &SupervisorTaskCtx, command: Option<SupervisorCmd>) {
    ctx.set_state(PluginState::Stopped);
    if let Some(SupervisorCmd::Shutdown { done, .. }) = command {
        let _ = done.send(Ok(()));
    }
}

fn record_crash_and_check_trip(
    recent_crashes: &mut VecDeque<Instant>,
    config: &SupervisorConfig,
) -> bool {
    let now = Instant::now();
    recent_crashes.push_back(now);
    while let Some(&front) = recent_crashes.front() {
        if now.duration_since(front) > config.crash_window {
            recent_crashes.pop_front();
        } else {
            break;
        }
    }
    recent_crashes.len() >= config.max_crashes_in_window
}

fn next_backoff(current: Duration, max: Duration) -> Duration {
    current.saturating_mul(2).min(max)
}

async fn wait_backoff_or_shutdown(ctx: &mut SupervisorTaskCtx, delay: Duration) -> bool {
    tokio::select! {
        () = tokio::time::sleep(delay) => false,
        cmd = ctx.cmd_rx.recv() => {
            if let Some(SupervisorCmd::Shutdown { done, .. }) = cmd {
                let _ = done.send(Ok(()));
            }
            true
        }
    }
}

async fn wait_for_shutdown_only(ctx: &mut SupervisorTaskCtx) {
    if let Some(SupervisorCmd::Shutdown { done, .. }) = ctx.cmd_rx.recv().await {
        ctx.set_state(PluginState::Stopped);
        let _ = done.send(Ok(()));
    }
}

enum WorkerExit {
    Shutdown {
        uninstall: bool,
        done: oneshot::Sender<Result<(), HostError>>,
    },
    IpcClosed,
    StartupFailed(String),
    Crashed(String),
}

struct RunningWorkerProcess {
    plugin_name: String,
    child: tokio::process::Child,
    write_tx: mpsc::Sender<QueuedLine>,
    write_task: tokio::task::JoinHandle<()>,
    read_task: tokio::task::JoinHandle<()>,
    pending: SharedPendingCalls,
    startup_rx: watch::Receiver<Option<WorkerStartup>>,
    native: bool,
    socket_path: Option<PathBuf>,
}

#[derive(PartialEq, Eq)]
enum StartupPhase {
    Starting,
    Observing,
    Verifying,
    Confirmed,
}

fn send_startup_probe(
    running: &RunningWorkerProcess,
    generation: &str,
    probe: u8,
) -> Result<(), HostError> {
    let frame = serde_json::to_string(&PluginIpcToWorker::StartupProbe {
        generation: generation.to_owned(),
        probe,
    })
    .map_err(zerodeck_protocol::ProtocolError::from)?;
    running
        .write_tx
        .try_send(QueuedLine {
            line: frame,
            reserved: 0,
        })
        .map_err(|_| HostError::WorkerStopped)
}

async fn wait_worker_or_command(
    ctx: &mut SupervisorTaskCtx,
    running: &mut RunningWorkerProcess,
) -> WorkerExit {
    let deadline = tokio::time::sleep(ctx.config.startup_timeout);
    tokio::pin!(deadline);
    let mut phase = StartupPhase::Starting;
    let mut startup_open = true;
    if running.native {
        // The public native SDK has no Python `StartupProbe` handshake. A live process that
        // connected to `DECKY_PLUGIN_SOCKET` is already confirmed by `spawn_native_worker`, so
        // skip both probes and their observation deadline.
        phase = StartupPhase::Confirmed;
        startup_open = false;
    } else if let Err(err) = send_startup_probe(running, &ctx.spec.generation, INITIAL_PROBE) {
        return WorkerExit::StartupFailed(err.to_string());
    }
    loop {
        tokio::select! {
            biased;
            cmd = ctx.cmd_rx.recv() => {
                return match cmd {
                    Some(SupervisorCmd::Shutdown { uninstall, done }) => WorkerExit::Shutdown { uninstall, done },
                    None => {
                        let (done, _) = oneshot::channel();
                        WorkerExit::Shutdown { uninstall: false, done }
                    }
                };
            }
            changed = running.startup_rx.changed(), if startup_open && phase != StartupPhase::Confirmed => {
                startup_open = changed.is_ok();
                match running.startup_rx.borrow_and_update().as_ref() {
                    Some(WorkerStartup::StartupFailed { error }) => {
                        return WorkerExit::StartupFailed(error.clone());
                    }
                    Some(WorkerStartup::Ready { probe: INITIAL_PROBE }) if phase == StartupPhase::Starting && startup_open => {
                        if deadline.is_elapsed() {
                            return WorkerExit::StartupFailed(HostError::StartupTimeout.to_string());
                        }
                        phase = StartupPhase::Observing;
                        ctx.set_state(PluginState::Running);
                        info!(plugin = %ctx.spec.manifest.name, "plugin worker ready for IPC");
                        deadline.as_mut().reset(tokio::time::Instant::now() + STARTUP_OBSERVATION);
                    }
                    Some(WorkerStartup::Ready { probe: OBSERVATION_PROBE }) if phase == StartupPhase::Verifying && startup_open => {
                        if deadline.is_elapsed() {
                            return WorkerExit::StartupFailed(HostError::StartupTimeout.to_string());
                        }
                        phase = StartupPhase::Confirmed;
                        ctx.state_tx.send_modify(|status| {
                            status.confirmed = true;
                            status.ever_confirmed = true;
                        });
                    }
                    _ => {}
                }
            }
            _ = &mut running.read_task => return WorkerExit::IpcClosed,
            status = running.child.wait() => {
                let msg = match status {
                    Ok(exit) => format!("exit status {exit}"),
                    Err(err) => format!("wait error: {err}"),
                };
                return WorkerExit::Crashed(msg);
            }
            () = &mut deadline, if phase != StartupPhase::Confirmed => {
                if phase != StartupPhase::Observing {
                    return WorkerExit::StartupFailed(HostError::StartupTimeout.to_string());
                }
                if let Err(err) = send_startup_probe(running, &ctx.spec.generation, OBSERVATION_PROBE) {
                    return WorkerExit::StartupFailed(err.to_string());
                }
                phase = StartupPhase::Verifying;
                deadline.as_mut().reset(tokio::time::Instant::now() + OBSERVATION_PROBE_TIMEOUT);
            }
        }
    }
}

async fn terminate_worker(
    mut running: RunningWorkerProcess,
    uninstall: bool,
    grace: Duration,
) -> Result<(), HostError> {
    let deadline = tokio::time::Instant::now() + grace;
    if let Ok(encoded) = serde_json::to_string(&PluginIpcToWorker::Control { uninstall }) {
        let _ = tokio::time::timeout_at(
            deadline,
            running.write_tx.send(QueuedLine {
                line: encoded,
                reserved: 0,
            }),
        )
        .await;
    }

    // Dropping the sender signals the writer task to flush the Control frame and shut down
    // the socket write half, delivering clean EOF to `zerodeck-py-host`.
    drop(running.write_tx);
    if tokio::time::timeout_at(deadline, running.child.wait())
        .await
        .is_err()
    {
        warn!(plugin = %running.plugin_name, "plugin worker ignored graceful shutdown; sending SIGKILL");
        send_sigkill(&mut running.child);
        let _ = running.child.wait().await;
    }

    running.write_task.abort();
    running.read_task.abort();
    if let Some(socket_path) = running.socket_path.take() {
        let _ = std::fs::remove_file(socket_path);
    }
    Ok(())
}

#[cfg(unix)]
fn send_sigkill(child: &mut tokio::process::Child) {
    if let Some(pid_raw) = child.id()
        && let Ok(pid_i32) = i32::try_from(pid_raw)
        && let Some(pid) = rustix::process::Pid::from_raw(pid_i32)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    let _ = child.start_kill();
}

#[cfg(not(unix))]
fn send_sigkill(child: &mut tokio::process::Child) {
    let _ = child.start_kill();
}

#[cfg(unix)]
async fn spawn_worker_process(
    ctx: &mut SupervisorTaskCtx,
) -> Result<RunningWorkerProcess, HostError> {
    if ctx.spec.backend.is_some() {
        return spawn_native_worker(ctx).await;
    }
    spawn_python_worker(ctx)
}

#[cfg(unix)]
fn spawn_python_worker(ctx: &mut SupervisorTaskCtx) -> Result<RunningWorkerProcess, HostError> {
    ensure_plugin_dirs(ctx, None)?;
    let (parent_std, child_std) =
        std::os::unix::net::UnixStream::pair().map_err(|source| HostError::ProcessIo {
            plugin: ctx.spec.manifest.name.clone(),
            source,
        })?;
    parent_std
        .set_nonblocking(true)
        .map_err(|source| HostError::ProcessIo {
            plugin: ctx.spec.manifest.name.clone(),
            source,
        })?;
    let mut cmd = build_isolated_command(ctx, child_std.as_raw_fd());

    check_spawn_allowed(ctx)?;
    let child = cmd.spawn().map_err(|source| HostError::ProcessIo {
        plugin: ctx.spec.manifest.name.clone(),
        source,
    })?;
    // Close parent's copy of the child FD immediately so EOF triggers when the worker exits.
    drop(child_std);

    let tokio_stream =
        tokio::net::UnixStream::from_std(parent_std).map_err(|source| HostError::ProcessIo {
            plugin: ctx.spec.manifest.name.clone(),
            source,
        })?;
    Ok(wire_worker_io(ctx, child, tokio_stream, false, None))
}

/// Launches a compiled native backend and waits for its connection to `DECKY_PLUGIN_SOCKET`.
///
/// The public Decky native SDK transport is newline-delimited JSON over a Unix socket: the daemon
/// listens, the backend connects, calls arrive as `type: 0`, responses leave as `type: 1` and
/// events as `type: 2`. The SDK does not implement the Python host's `StartupProbe`, so a worker is
/// confirmed when the connection is accepted and the process is still alive.
#[cfg(unix)]
async fn spawn_native_worker(
    ctx: &mut SupervisorTaskCtx,
) -> Result<RunningWorkerProcess, HostError> {
    let plugin_name = ctx.spec.manifest.name.clone();
    let backend = ctx
        .spec
        .backend
        .clone()
        .expect("native spawn requires a backend path");
    ensure_plugin_dirs(ctx, Some(0o700))?;

    // A root daemon must not place the socket in a directory the plugin user can rename entries
    // in: the path-based chmod/chown below could then be redirected. Use a root-owned 0711
    // directory outside plugin data; an unprivileged daemon keeps the socket in plugin data
    // (same user, no privilege boundary crossed).
    let socket_dir = native_socket_dir(ctx)?;
    let socket_path = socket_dir.join("plugin.sock");
    remove_stale_socket(&socket_path, &plugin_name)?;
    let listener =
        tokio::net::UnixListener::bind(&socket_path).map_err(|source| HostError::ProcessIo {
            plugin: plugin_name.clone(),
            source,
        })?;
    if let Err(err) = secure_socket(&socket_path, ctx) {
        let _ = std::fs::remove_file(&socket_path);
        return Err(err);
    }

    let mut cmd = build_native_command(ctx, &backend, &socket_path);
    if let Err(err) = check_spawn_allowed(ctx) {
        let _ = std::fs::remove_file(&socket_path);
        return Err(err);
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(source) => {
            let _ = std::fs::remove_file(&socket_path);
            return Err(HostError::ProcessIo {
                plugin: plugin_name,
                source,
            });
        }
    };

    let stream = accept_verified_native_socket(&listener, ctx, &mut child, &socket_path).await?;
    tokio::time::sleep(NATIVE_READINESS_WINDOW).await;
    match child.try_wait() {
        Ok(None) => {}
        Ok(Some(status)) => {
            let _ = std::fs::remove_file(&socket_path);
            return Err(HostError::StartupFailed(format!(
                "native backend exited during startup with {status}"
            )));
        }
        Err(source) => {
            kill_child_and_wait(&mut child).await;
            let _ = std::fs::remove_file(&socket_path);
            return Err(HostError::ProcessIo {
                plugin: plugin_name,
                source,
            });
        }
    }

    ctx.set_state(PluginState::Running);
    ctx.state_tx.send_modify(|status| {
        status.confirmed = true;
        status.ever_confirmed = true;
    });
    info!(plugin = %plugin_name, "native plugin worker connected");

    Ok(wire_worker_io(ctx, child, stream, true, Some(socket_path)))
}

#[cfg(unix)]
async fn accept_verified_native_socket(
    listener: &tokio::net::UnixListener,
    ctx: &SupervisorTaskCtx,
    child: &mut tokio::process::Child,
    socket_path: &Path,
) -> Result<tokio::net::UnixStream, HostError> {
    let plugin_name = &ctx.spec.manifest.name;
    let stream = match tokio::time::timeout(ctx.config.startup_timeout, listener.accept()).await {
        Ok(Ok((stream, _))) => stream,
        Ok(Err(source)) => {
            kill_child_and_wait(child).await;
            let _ = std::fs::remove_file(socket_path);
            return Err(HostError::ProcessIo {
                plugin: plugin_name.clone(),
                source,
            });
        }
        Err(_) => {
            kill_child_and_wait(child).await;
            let _ = std::fs::remove_file(socket_path);
            return Err(HostError::StartupTimeout);
        }
    };
    let cred = match stream.peer_cred() {
        Ok(cred) => cred,
        Err(source) => {
            kill_child_and_wait(child).await;
            let _ = std::fs::remove_file(socket_path);
            return Err(HostError::ProcessIo {
                plugin: plugin_name.clone(),
                source,
            });
        }
    };
    let expected_uid = if current_process_identity().euid == 0
        && ctx.spec.privilege_target() == PrivilegeTarget::HostUser
    {
        ctx.host_user.uid
    } else {
        current_process_identity().uid
    };
    if let Err(err) = validate_native_peer_uid(plugin_name, cred.uid(), expected_uid) {
        kill_child_and_wait(child).await;
        let _ = std::fs::remove_file(socket_path);
        return Err(err);
    }
    Ok(stream)
}

#[cfg(unix)]
fn ensure_plugin_dirs(ctx: &SupervisorTaskCtx, data_mode: Option<u32>) -> Result<(), HostError> {
    let spec = &ctx.spec;
    let host_owner = Some((ctx.host_user.uid, ctx.host_user.gid));
    // Ensure shared parent directories are traversable even if a root plugin initializes first
    // under a restrictive UMask=0077 daemon.
    for base_dir in [
        ctx.paths.settings_dir(),
        ctx.paths.data_dir(),
        ctx.paths.logs_dir(),
    ] {
        if std::fs::symlink_metadata(&base_dir).is_err() {
            ensure_owned_dir(&base_dir, host_owner, Some(0o755))?;
        }
    }
    let owner = match spec.privilege_target() {
        PrivilegeTarget::Root => None,
        PrivilegeTarget::HostUser => host_owner,
    };
    ensure_owned_dir(&ctx.paths.settings_dir().join(&spec.directory), owner, None)?;
    ensure_owned_dir(
        &ctx.paths.data_dir().join(&spec.directory),
        owner,
        data_mode,
    )?;
    ensure_owned_dir(&ctx.paths.logs_dir().join(&spec.directory), owner, None)?;
    Ok(())
}

#[cfg(unix)]
fn check_spawn_allowed(ctx: &mut SupervisorTaskCtx) -> Result<(), HostError> {
    match ctx.cmd_rx.try_recv() {
        Ok(command) => {
            acknowledge_stopped(ctx, Some(command));
            Err(HostError::WorkerStopped)
        }
        Err(mpsc::error::TryRecvError::Disconnected) => Err(HostError::WorkerStopped),
        Err(mpsc::error::TryRecvError::Empty) => {
            if ctx.shutting_down.load(Ordering::SeqCst) {
                Err(HostError::WorkerStopped)
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(unix)]
fn remove_stale_socket(path: &Path, plugin: &str) -> Result<(), HostError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket() {
                return Err(HostError::ProcessIo {
                    plugin: plugin.to_owned(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        format!(
                            "refusing to replace non-socket native IPC path `{}`",
                            path.display()
                        ),
                    ),
                });
            }
            std::fs::remove_file(path).map_err(|source| HostError::ProcessIo {
                plugin: plugin.to_owned(),
                source,
            })
        }
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(HostError::ProcessIo {
            plugin: plugin.to_owned(),
            source,
        }),
    }
}

#[cfg(unix)]
fn root_native_socket_dir_path(base: &Path, uid: u32, plugin_dir: &str) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in plugin_dir.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    base.join(uid.to_string()).join(format!("p-{hash:016x}"))
}

#[cfg(unix)]
fn validate_native_peer_uid(
    plugin: &str,
    actual_uid: u32,
    expected_uid: u32,
) -> Result<(), HostError> {
    if actual_uid == expected_uid {
        return Ok(());
    }
    Err(HostError::StartupFailed(format!(
        "native backend `{plugin}` socket connection from uid {actual_uid}, expected {expected_uid}"
    )))
}

#[cfg(unix)]
fn native_socket_dir(ctx: &SupervisorTaskCtx) -> Result<PathBuf, HostError> {
    if current_process_identity().euid == 0
        && ctx.spec.privilege_target() == PrivilegeTarget::HostUser
    {
        // Root-owned, traversable but not writable by the plugin user. The socket itself is
        // `0600` and owned by that user, so it can connect but cannot replace the entry. Scoping
        // by plugin hash prevents collisions across native backends while keeping `sun_path` short.
        #[cfg(target_os = "linux")]
        let base = PathBuf::from("/run/zerodeck/ipc");
        #[cfg(not(target_os = "linux"))]
        let base = ctx.paths.privileged_root().join("ipc");
        let dir = root_native_socket_dir_path(&base, ctx.host_user.uid, &ctx.spec.directory);
        ensure_owned_dir(&dir, Some((0, 0)), Some(0o711))?;
        Ok(dir)
    } else {
        Ok(ctx.paths.data_dir().join(&ctx.spec.directory))
    }
}

#[cfg(unix)]
fn secure_socket(path: &Path, ctx: &SupervisorTaskCtx) -> Result<(), HostError> {
    let plugin = ctx.spec.manifest.name.clone();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|source| {
        HostError::ProcessIo {
            plugin: plugin.clone(),
            source,
        }
    })?;
    if current_process_identity().euid == 0
        && ctx.spec.privilege_target() == PrivilegeTarget::HostUser
    {
        std::os::unix::fs::chown(path, Some(ctx.host_user.uid), Some(ctx.host_user.gid))
            .map_err(|source| HostError::ProcessIo { plugin, source })?;
    }
    Ok(())
}

#[cfg(unix)]
async fn kill_child_and_wait(child: &mut tokio::process::Child) {
    send_sigkill(child);
    let _ = child.wait().await;
}

#[cfg(unix)]
fn build_isolated_command(
    ctx: &SupervisorTaskCtx,
    child_fd: std::os::unix::io::RawFd,
) -> tokio::process::Command {
    let spec = &ctx.spec;
    let mut cmd = ctx.config.python_host.build_command(spec, &ctx.paths);
    cmd.arg("--fd").arg(child_fd.to_string());
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.kill_on_drop(true);
    apply_process_isolation(ctx, &mut cmd, Some(child_fd));
    cmd
}

#[cfg(unix)]
fn build_native_command(
    ctx: &SupervisorTaskCtx,
    backend: &Path,
    socket_path: &Path,
) -> tokio::process::Command {
    let spec = &ctx.spec;
    let mut cmd = tokio::process::Command::new(backend);
    apply_base_env(&mut cmd, spec, &ctx.paths);
    cmd.env("DECKY_PLUGIN_SOCKET", socket_path);
    cmd.current_dir(ctx.paths.plugins_dir().join(&spec.directory));
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.kill_on_drop(true);
    apply_process_isolation(ctx, &mut cmd, None);
    cmd
}

/// Applies process-group, parent-death, privilege-drop, and FD inheritance rules shared by Python
/// and native plugin workers.
#[cfg(unix)]
fn apply_process_isolation(
    ctx: &SupervisorTaskCtx,
    cmd: &mut tokio::process::Command,
    inherit_fd: Option<std::os::unix::io::RawFd>,
) {
    let spec = &ctx.spec;
    let drop_privs = spec.privilege_target() == PrivilegeTarget::HostUser
        && current_process_identity().euid == 0;

    #[cfg(target_os = "linux")]
    let (user_id, group_id, target_groups) = {
        let uid = rustix::thread::Uid::from_raw(ctx.host_user.uid);
        let gid = rustix::thread::Gid::from_raw(ctx.host_user.gid);
        let groups: Vec<rustix::thread::Gid> = ctx
            .host_user
            .supplemental_gids
            .iter()
            .copied()
            .map(rustix::thread::Gid::from_raw)
            .collect();
        (uid, gid, groups)
    };

    #[cfg(all(unix, not(target_os = "linux")))]
    if drop_privs {
        cmd.uid(ctx.host_user.uid);
        cmd.gid(ctx.host_user.gid);
    }

    #[cfg(target_os = "linux")]
    let daemon_pid = rustix::process::getpid();

    // SAFETY: `pre_exec` runs after `fork` and before `execve` in a single-threaded child process.
    // All captured descriptors and IDs are pre-computed before `fork`, and the closure invokes
    // only async-signal-safe syscalls without allocating or locking. The parent-death signal is
    // set after the uid/gid change because Linux clears it on credential changes, and failing to
    // arm it fails the spawn (fail closed); the `getppid` check then catches a daemon that died
    // before the signal was armed. `PR_SET_PDEATHSIG` fires when the forking *thread* exits, not
    // the process, so workers must only be spawned from long-lived async runtime worker threads,
    // never from `spawn_blocking` or other blocking-pool threads that may be reaped while idle.
    #[allow(unsafe_code)]
    unsafe {
        cmd.pre_exec(move || {
            if let Some(child_fd) = inherit_fd {
                let borrowed = BorrowedFd::borrow_raw(child_fd);
                rustix::io::fcntl_setfd(borrowed, rustix::io::FdFlags::empty())
                    .map_err(|err| std::io::Error::from_raw_os_error(err.raw_os_error()))?;
            }

            let _ = rustix::process::setpgid(None, None);
            #[cfg(target_os = "linux")]
            {
                if drop_privs {
                    rustix::thread::set_thread_groups(&target_groups)
                        .map_err(|err| std::io::Error::from_raw_os_error(err.raw_os_error()))?;
                    rustix::thread::set_thread_res_gid(group_id, group_id, group_id)
                        .map_err(|err| std::io::Error::from_raw_os_error(err.raw_os_error()))?;
                    rustix::thread::set_thread_res_uid(user_id, user_id, user_id)
                        .map_err(|err| std::io::Error::from_raw_os_error(err.raw_os_error()))?;
                }
                rustix::process::set_parent_process_death_signal(Some(
                    rustix::process::Signal::TERM,
                ))
                .map_err(|err| std::io::Error::from_raw_os_error(err.raw_os_error()))?;
                if rustix::process::getppid() != Some(daemon_pid) {
                    return Err(std::io::Error::from_raw_os_error(
                        rustix::io::Errno::SRCH.raw_os_error(),
                    ));
                }
            }
            Ok(())
        });
    }
}

#[cfg(unix)]
fn wire_worker_io(
    ctx: &SupervisorTaskCtx,
    mut child: tokio::process::Child,
    stream: tokio::net::UnixStream,
    native: bool,
    socket_path: Option<PathBuf>,
) -> RunningWorkerProcess {
    let plugin_name = ctx.spec.manifest.name.clone();
    if let Some(stdout) = child.stdout.take() {
        spawn_log_reader(plugin_name.clone(), "stdout", stdout);
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_log_reader(plugin_name.clone(), "stderr", stderr);
    }

    let (read_half, mut write_half) = stream.into_split();

    let (write_tx, mut write_rx) = mpsc::channel::<QueuedLine>(128);
    let pending: SharedPendingCalls = Arc::new(Mutex::new(PendingCalls::default()));
    let queued_bytes = Arc::new(QueuedBytes::new(ctx.config.max_queued_call_bytes));
    let (startup_tx, startup_rx) = watch::channel(None);

    let write_plugin = plugin_name.clone();
    let write_budget = Arc::clone(&queued_bytes);
    let write_task = tokio::spawn(async move {
        while let Some(queued) = write_rx.recv().await {
            write_budget.release(queued.reserved);
            let mut line = queued.line;
            line.push('\n');
            if let Err(err) = write_half.write_all(line.as_bytes()).await {
                debug!(plugin = %write_plugin, error = %err, "worker IPC write failed");
                break;
            }
        }
        let _ = write_half.shutdown().await;
    });

    let read_plugin = plugin_name.clone();
    let read_pending = Arc::clone(&pending);
    let read_events = ctx.events_tx.clone();
    let generation = ctx.spec.generation.clone();
    let read_task = tokio::spawn(async move {
        run_ipc_reader(
            read_plugin,
            read_half,
            read_pending,
            read_events,
            generation,
            startup_tx,
        )
        .await;
    });

    let pid = child.id().unwrap_or_default();
    *lock_unpoisoned(&ctx.active) = Some(ActiveWorker {
        write_tx: write_tx.clone(),
        pending: Arc::clone(&pending),
        queued_bytes: Arc::clone(&queued_bytes),
        pid,
    });

    RunningWorkerProcess {
        plugin_name,
        child,
        write_tx,
        write_task,
        read_task,
        pending,
        startup_rx,
        native,
        socket_path,
    }
}

#[cfg(not(unix))]
async fn spawn_worker_process(
    ctx: &mut SupervisorTaskCtx,
) -> Result<RunningWorkerProcess, HostError> {
    Err(HostError::ProcessIo {
        plugin: ctx.spec.manifest.name.clone(),
        source: std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Unix socketpair plugin workers are only supported on Unix hosts",
        ),
    })
}

async fn run_ipc_reader<R: AsyncRead + Unpin>(
    plugin_name: String,
    reader: R,
    pending: SharedPendingCalls,
    events_tx: broadcast::Sender<PluginEvent>,
    expected_generation: String,
    startup_tx: watch::Sender<Option<WorkerStartup>>,
) {
    let mut buf = BufReader::new(reader);
    loop {
        match read_bounded_line(&mut buf, MAX_IPC_LINE_BYTES).await {
            Ok(None) => break,
            Ok(Some(line)) => {
                if line.trim().is_empty() {
                    continue;
                }
                match PluginIpcFromWorker::from_json_str(&line) {
                    Ok(PluginIpcFromWorker::Response {
                        id,
                        success,
                        res,
                        error,
                    }) => {
                        let waiter = {
                            let mut guard = lock_unpoisoned(&pending);
                            guard.waiters.remove(&id)
                        };
                        if let Some(tx) = waiter {
                            let outcome = if success {
                                Ok(res)
                            } else {
                                let message =
                                    res.as_str().map_or_else(|| res.to_string(), str::to_owned);
                                let (name, traceback) = match error {
                                    Some(detail) => (detail.name, detail.traceback),
                                    None => ("PluginError".to_owned(), None),
                                };
                                Err(HostError::PluginCallFailed {
                                    name,
                                    message,
                                    traceback,
                                })
                            };
                            let _ = tx.send(outcome);
                        }
                    }
                    Ok(PluginIpcFromWorker::Event { event, args }) => {
                        let _ = events_tx.send(PluginEvent {
                            plugin: plugin_name.clone(),
                            event,
                            args,
                        });
                    }
                    Ok(PluginIpcFromWorker::Startup { generation, status }) => {
                        if generation == expected_generation {
                            startup_tx.send_if_modified(|current| {
                                if matches!(current, Some(WorkerStartup::StartupFailed { .. }))
                                    || current.as_ref() == Some(&status)
                                {
                                    return false;
                                }
                                *current = Some(status);
                                true
                            });
                        }
                    }
                    Err(err) => {
                        warn!(plugin = %plugin_name, error = %err, "ignored malformed IPC line");
                    }
                }
            }
            Err(err) => {
                warn!(plugin = %plugin_name, error = %err, "worker IPC reader failed");
                break;
            }
        }
    }
    fail_pending_calls(&pending);
}

async fn read_bounded_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    max_bytes: usize,
) -> Result<Option<String>, HostError> {
    let mut bytes = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|source| HostError::ProcessIo {
                plugin: "ipc".to_owned(),
                source,
            })?;
        if available.is_empty() {
            if bytes.is_empty() {
                return Ok(None);
            }
            return Ok(Some(String::from_utf8_lossy(&bytes).into_owned()));
        }

        if let Some(pos) = available.iter().position(|b| *b == b'\n') {
            if bytes.len().saturating_add(pos) > max_bytes {
                return Err(HostError::FrameTooLarge);
            }
            bytes.extend_from_slice(&available[..pos]);
            reader.consume(pos + 1);
            return Ok(Some(String::from_utf8_lossy(&bytes).into_owned()));
        }

        if bytes.len().saturating_add(available.len()) > max_bytes {
            return Err(HostError::FrameTooLarge);
        }
        bytes.extend_from_slice(available);
        let len = available.len();
        reader.consume(len);
    }
}

async fn read_truncated_log_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    max_bytes: usize,
) -> std::io::Result<Option<(String, bool)>> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if bytes.is_empty() && !truncated {
                return Ok(None);
            }
            return Ok(Some((
                String::from_utf8_lossy(&bytes).into_owned(),
                truncated,
            )));
        }

        if let Some(pos) = available.iter().position(|b| *b == b'\n') {
            let room = max_bytes.saturating_sub(bytes.len());
            let take = pos.min(room);
            bytes.extend_from_slice(&available[..take]);
            if pos > room {
                truncated = true;
            }
            reader.consume(pos + 1);
            return Ok(Some((
                String::from_utf8_lossy(&bytes).into_owned(),
                truncated,
            )));
        }

        let room = max_bytes.saturating_sub(bytes.len());
        let take = available.len().min(room);
        bytes.extend_from_slice(&available[..take]);
        if available.len() > room {
            truncated = true;
        }
        let len = available.len();
        reader.consume(len);
    }
}

fn spawn_log_reader<R: AsyncRead + Unpin + Send + 'static>(
    plugin: String,
    stream: &'static str,
    reader: R,
) {
    tokio::spawn(async move {
        let mut buf = BufReader::new(reader);
        while let Ok(Some((line, truncated))) =
            read_truncated_log_line(&mut buf, MAX_LOG_LINE_BYTES).await
        {
            let trimmed = line.trim_end_matches('\r');
            if !trimmed.is_empty() || truncated {
                let suffix = if truncated { " ... [truncated]" } else { "" };
                if stream == "stderr" {
                    warn!(target: "zerodeck_plugin_host::worker", plugin = %plugin, stream, "{trimmed}{suffix}");
                } else {
                    info!(target: "zerodeck_plugin_host::worker", plugin = %plugin, stream, "{trimmed}{suffix}");
                }
            }
        }
    });
}

fn fail_pending_calls(pending: &SharedPendingCalls) {
    let waiters: Vec<_> = {
        let mut guard = lock_unpoisoned(pending);
        guard.closed = true;
        guard.waiters.drain().map(|(_, tx)| tx).collect()
    };
    for tx in waiters {
        let _ = tx.send(Err(HostError::WorkerStopped));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_calls_rejects_new_waiters_after_fail_pending_calls_closes() {
        let pending: SharedPendingCalls = Arc::new(Mutex::new(PendingCalls::default()));
        fail_pending_calls(&pending);

        let guard = lock_unpoisoned(&pending);
        assert!(guard.closed);
        assert!(guard.waiters.is_empty());
    }

    #[tokio::test]
    async fn ipc_discards_startup_reports_for_another_generation() {
        let (mut writer, reader) = tokio::io::duplex(1024);
        let (events, mut event_rx) = broadcast::channel(1);
        let (startup_tx, mut startup_rx) = watch::channel(None);
        let task = tokio::spawn(run_ipc_reader(
            "demo".to_owned(),
            reader,
            Arc::new(Mutex::new(PendingCalls::default())),
            events,
            "current".to_owned(),
            startup_tx,
        ));
        writer
            .write_all(
                b"{\"type\":3,\"generation\":\"older\",\"status\":\"ready\",\"probe\":0}\n\
                  {\"type\":2,\"event\":\"processed\",\"args\":[]}\n",
            )
            .await
            .expect("write startup and marker frames");
        assert_eq!(
            event_rx.recv().await.expect("marker event").event,
            "processed"
        );
        assert_eq!(*startup_rx.borrow(), None);
        writer
            .write_all(
                b"{\"type\":3,\"generation\":\"current\",\"status\":\"ready\",\"probe\":0}\n",
            )
            .await
            .expect("write current startup report");
        startup_rx.changed().await.expect("current report");
        assert_eq!(
            *startup_rx.borrow(),
            Some(WorkerStartup::Ready {
                probe: INITIAL_PROBE
            })
        );
        drop(writer);
        task.await.expect("IPC reader exits");
    }

    #[tokio::test]
    async fn wait_for_active_worker_observes_transition_without_lost_wakeup() {
        let (state_tx, state_rx) = watch::channel(WorkerStatus::new(PluginState::Starting));
        let active = Arc::new(Mutex::new(None));
        let (cmd_tx, _cmd_rx) = mpsc::channel(1);
        let (write_tx, _write_rx) = mpsc::channel(1);

        let managed = ManagedPlugin {
            spec: PluginSpawnSpec {
                generation: "test".to_owned(),
                directory: "demo".to_owned(),
                manifest: zerodeck_protocol::PluginManifest {
                    name: "Demo".to_owned(),
                    author: "Alice".to_owned(),
                    flags: vec![],
                    api_version: 1,
                    backend: None,
                },
                version: None,
                host_user: "deck".to_owned(),
                host_user_home: PathBuf::from("/home/deck"),
                loader_version: "0.1.0".to_owned(),
                entrypoint: PathBuf::from("/tmp/main.py"),
                backend: None,
            },
            state_rx,
            active: Arc::clone(&active),
            cmd_tx,
            startup_timeout: Duration::from_millis(500),
            call_timeout: Duration::from_secs(60),
            call_slots: Arc::new(tokio::sync::Semaphore::new(1)),
        };

        // Transition happens before `wait_for_active_worker()` is polled.
        *lock_unpoisoned(&active) = Some(ActiveWorker {
            write_tx,
            pending: Arc::new(Mutex::new(PendingCalls::default())),
            queued_bytes: Arc::new(QueuedBytes::new(1024)),
            pid: std::process::id(),
        });
        let _ = state_tx.send(WorkerStatus::new(PluginState::Running));

        let handle = managed
            .wait_for_active_worker()
            .await
            .expect("must observe Running without lost wakeup");
        assert!(!lock_unpoisoned(&handle.pending).closed);
    }

    #[tokio::test]
    async fn queued_bytes_blocks_until_capacity_is_released() {
        let budget = QueuedBytes::new(8);
        let now = tokio::time::Instant::now();
        assert!(budget.reserve(8, now + Duration::from_secs(1)).await);
        assert!(
            !budget.reserve(1, now + Duration::from_millis(20)).await,
            "a full byte budget must not over-admit"
        );
        budget.release(8);
        assert!(
            budget.reserve(8, now + Duration::from_secs(1)).await,
            "released capacity must wake a waiter"
        );
    }

    #[tokio::test]
    async fn call_method_releases_queued_bytes_when_pending_is_closed() {
        let (state_tx, state_rx) = watch::channel(WorkerStatus::new(PluginState::Running));
        let queued_bytes = Arc::new(QueuedBytes::new(1024));
        let pending = Arc::new(Mutex::new(PendingCalls::default()));
        fail_pending_calls(&pending);
        let (write_tx, _write_rx) = mpsc::channel(1);
        let active = Arc::new(Mutex::new(Some(ActiveWorker {
            write_tx,
            pending,
            queued_bytes: Arc::clone(&queued_bytes),
            pid: std::process::id(),
        })));
        let (cmd_tx, _cmd_rx) = mpsc::channel(1);
        let managed = ManagedPlugin {
            spec: PluginSpawnSpec {
                generation: "test".to_owned(),
                directory: "demo".to_owned(),
                manifest: zerodeck_protocol::PluginManifest {
                    name: "Demo".to_owned(),
                    author: "Alice".to_owned(),
                    flags: vec![],
                    api_version: 1,
                    backend: None,
                },
                version: None,
                host_user: "deck".to_owned(),
                host_user_home: PathBuf::from("/home/deck"),
                loader_version: "0.1.0".to_owned(),
                entrypoint: PathBuf::from("/tmp/main.py"),
                backend: None,
            },
            state_rx,
            active,
            cmd_tx,
            startup_timeout: Duration::from_millis(500),
            call_timeout: Duration::from_secs(5),
            call_slots: Arc::new(tokio::sync::Semaphore::new(4)),
        };

        let err = managed
            .call_method("echo", serde_json::json!([]), false)
            .await
            .expect_err("closed pending map must reject call");
        assert!(matches!(err, HostError::WorkerStopped));
        assert_eq!(
            queued_bytes.used.load(Ordering::Acquire),
            0,
            "queued_bytes must be released when pending map is closed"
        );
        drop(state_tx);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn queued_bytes_does_not_lose_wakeup_when_released_concurrently() {
        let budget = Arc::new(QueuedBytes::new(8));
        for _ in 0..200 {
            assert!(
                budget
                    .reserve(8, tokio::time::Instant::now() + Duration::from_millis(100))
                    .await
            );
            let releaser_budget = Arc::clone(&budget);
            let waiter_budget = Arc::clone(&budget);
            let releaser = tokio::spawn(async move {
                tokio::task::yield_now().await;
                releaser_budget.release(8);
            });
            let reserved = waiter_budget
                .reserve(8, tokio::time::Instant::now() + Duration::from_millis(200))
                .await;
            releaser.await.expect("releaser joins");
            assert!(reserved, "concurrent release must wake waiting reserve");
            budget.release(8);
        }
    }

    #[cfg(unix)]
    #[test]
    fn root_native_socket_dir_is_scoped_per_plugin() {
        let base = Path::new("/run/zerodeck/ipc");
        let a = root_native_socket_dir_path(base, 1000, "plugin-alpha");
        let b = root_native_socket_dir_path(base, 1000, "plugin-beta");
        assert_ne!(a, b, "distinct plugins must not share a socket directory");
        assert!(a.starts_with(base.join("1000")));
        assert!(
            a.join("plugin.sock").to_string_lossy().len() <= 96,
            "socket path must stay well within sun_path bounds"
        );
    }

    #[cfg(unix)]
    #[test]
    fn native_peer_uid_validation_rejects_mismatch() {
        assert!(validate_native_peer_uid("Demo", 1000, 1000).is_ok());
        let err = validate_native_peer_uid("Demo", 1001, 1000)
            .expect_err("mismatched peer uid must be rejected");
        assert!(matches!(err, HostError::StartupFailed(_)));
    }
}
