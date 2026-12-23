//! Single-flight supervisor that discovers Steam's `GamepadUI` context, injects the frontend
//! bootstrap and accepts only a confirmation bound to that exact daemon instance and attempt.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::driver::CefDriver;
use crate::state::{
    BootstrapReport, CefConfirmation, CefMachine, CefStatus, CefTiming, Decision, InjectionAttempt,
};
use crate::{CefError, is_loopback_http_url};

fn normalize_qam_mode(mode: &str) -> String {
    match mode {
        "off" | "on" => mode.to_owned(),
        _ => "auto".to_owned(),
    }
}

/// Supervisor configuration owned by the daemon.
#[derive(Debug, Clone)]
pub struct CefSupervisorConfig {
    /// Ephemeral daemon instance id embedded in every injection attempt.
    pub daemon_instance: String,
    /// Loopback base URL that serves the frontend bundle.
    pub frontend_base_url: String,
    /// Poll, confirmation, backoff and safe-mode timings.
    pub timing: CefTiming,
    /// Operator switch; when false the supervisor stays `disabled` and touches nothing.
    pub enabled: bool,
    /// Native QAM mode injected into the page bootstrap (`off`, `auto` or `on`).
    pub qam_mode: String,
}

/// Coherent view of the native QAM mode requested for and confirmed by the running supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QamModeSnapshot {
    /// Effective mode selected from the live source.
    pub desired: String,
    /// Mode confirmed by the injected frontend for the current active attempt.
    pub active: Option<String>,
    /// True while the desired mode is not confirmed on an active page.
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InjectionMode {
    attempt: String,
    mode: String,
}

type QamModeSource = Arc<dyn Fn() -> String + Send + Sync>;

struct QamModeState {
    mode: String,
    version: u64,
    injected: Option<InjectionMode>,
    confirmed: Option<InjectionMode>,
    pending_injection: Option<InjectionMode>,
    source: Option<QamModeSource>,
}

impl fmt::Debug for QamModeState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QamModeState")
            .field("mode", &self.mode)
            .field("version", &self.version)
            .field("injected", &self.injected)
            .field("confirmed", &self.confirmed)
            .field("pending_injection", &self.pending_injection)
            .field("has_source", &self.source.is_some())
            .finish()
    }
}

/// Shared supervisor state plus a watch channel for authenticated status consumers.
#[derive(Debug)]
pub struct CefSupervisor {
    machine: Mutex<CefMachine>,
    status_tx: watch::Sender<CefStatus>,
    changed: Notify,
    frontend_base_url: String,
    daemon_instance: String,
    qam_mode: Mutex<QamModeState>,
}

impl CefSupervisor {
    /// Creates a supervisor in `waiting_for_steam`.
    ///
    /// # Errors
    /// Returns [`CefError::InvalidConfig`] for an empty instance id or a non-loopback frontend URL.
    pub fn new(config: CefSupervisorConfig) -> Result<Self, CefError> {
        if config.daemon_instance.is_empty() {
            return Err(CefError::InvalidConfig(
                "daemon instance id must not be empty".to_owned(),
            ));
        }
        if !is_loopback_http_url(&config.frontend_base_url) {
            return Err(CefError::InvalidConfig(format!(
                "frontend base URL must be loopback http, got {:?}",
                config.frontend_base_url
            )));
        }
        let now = Instant::now();
        let daemon_instance = config.daemon_instance.clone();
        let machine = CefMachine::new(config.daemon_instance, config.timing, config.enabled, now);
        let (status_tx, _) = watch::channel(machine.status(now));
        Ok(Self {
            machine: Mutex::new(machine),
            status_tx,
            changed: Notify::new(),
            frontend_base_url: config.frontend_base_url.trim_end_matches('/').to_owned(),
            daemon_instance,
            qam_mode: Mutex::new(QamModeState {
                mode: normalize_qam_mode(&config.qam_mode),
                version: 0,
                injected: None,
                confirmed: None,
                pending_injection: None,
                source: None,
            }),
        })
    }

    /// Ephemeral daemon instance id embedded in every injection attempt.
    #[must_use]
    pub fn daemon_instance(&self) -> String {
        self.daemon_instance.clone()
    }

    /// Installs a live source for the native QAM mode. The source is evaluated by the supervisor
    /// loop so a controller change (`qam off|auto|on`) reaches both new contexts and an active page.
    pub fn set_qam_mode_source<F>(&self, source: F)
    where
        F: Fn() -> String + Send + Sync + 'static,
    {
        let source: QamModeSource = Arc::new(source);
        let mode = normalize_qam_mode(&source());
        {
            let mut state = self.qam_state();
            state.mode = mode;
            state.version = state.version.wrapping_add(1);
            state.source = Some(source);
        }
        self.changed.notify_waiters();
    }

    /// Updates the effective mode explicitly; used by embedders that watch the mode themselves.
    pub fn set_qam_mode(&self, mode: impl Into<String>) {
        let mode = normalize_qam_mode(&mode.into());
        {
            let mut state = self.qam_state();
            state.mode = mode;
            state.version = state.version.wrapping_add(1);
            state.source = None;
        }
        self.changed.notify_waiters();
    }

    /// Returns the mode the supervisor will inject into the next bootstrap attempt.
    #[must_use]
    pub fn effective_qam_mode(&self) -> String {
        self.refresh_qam_mode();
        self.qam_state().mode.clone()
    }

    /// Returns the mode confirmed by the injected frontend for the current active attempt, if any.
    #[must_use]
    pub fn active_qam_mode(&self) -> Option<String> {
        self.qam_mode_snapshot().active
    }

    /// Returns one coherent snapshot of the requested, active and pending native QAM mode.
    #[must_use]
    pub fn qam_mode_snapshot(&self) -> QamModeSnapshot {
        self.refresh_qam_mode();
        let state = self.qam_state();
        let status = self.machine().status(Instant::now());
        let active = state.confirmed.as_ref().and_then(|confirmed| {
            (status.state == "active"
                && status.attempt.as_deref() == Some(confirmed.attempt.as_str()))
            .then(|| confirmed.mode.clone())
        });
        let pending = active.as_deref() != Some(state.mode.as_str()) || status.state != "active";
        QamModeSnapshot {
            desired: state.mode.clone(),
            active,
            pending,
        }
    }

    fn refresh_qam_mode(&self) -> bool {
        for _ in 0..2 {
            let (source, version) = {
                let state = self.qam_state();
                (state.source.clone(), state.version)
            };
            let Some(source) = source else {
                return false;
            };
            let next = normalize_qam_mode(&source());
            let mut state = self.qam_state();
            if state.version != version {
                // Another refresh or explicit update won the race; discard this older read and
                // retry once with the newer source state.
                continue;
            }
            if state.mode == next {
                return false;
            }
            state.mode = next;
            state.version = state.version.wrapping_add(1);
            return true;
        }
        false
    }

    fn prepare_qam_mode_for_injection(&self, attempt: &InjectionAttempt) -> String {
        self.refresh_qam_mode();
        let mut state = self.qam_state();
        let mode = state.mode.clone();
        state.pending_injection = Some(InjectionMode {
            attempt: attempt.attempt.clone(),
            mode: mode.clone(),
        });
        mode
    }

    fn qam_state(&self) -> MutexGuard<'_, QamModeState> {
        self.qam_mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the current status. This never blocks on Steam or the network.
    #[must_use]
    pub fn status(&self) -> CefStatus {
        self.machine().status(Instant::now())
    }

    /// Subscribes to status changes, including safe-mode transitions the daemon persists.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<CefStatus> {
        self.status_tx.subscribe()
    }

    /// Accepts a frontend confirmation only for the current daemon instance, context and attempt.
    ///
    /// # Errors
    /// Returns [`CefError::StaleConfirmation`] for any mismatched or expired attempt.
    pub fn confirm(&self, confirmation: &CefConfirmation) -> Result<(), CefError> {
        let now = Instant::now();
        let confirmed_active = {
            let mut machine = self.machine();
            machine.confirm(confirmation, now)?;
            machine.status(now).state == "active"
        };
        if confirmed_active {
            let mut state = self.qam_state();
            if let Some(injected) = state.injected.as_ref()
                && injected.attempt == confirmation.attempt
            {
                state.confirmed = Some(injected.clone());
            }
        }
        self.publish();
        Ok(())
    }

    /// Refreshes the liveness deadline for the active attempt.
    ///
    /// # Errors
    /// Returns [`CefError::StaleConfirmation`] for an attempt that is no longer current.
    pub fn heartbeat(&self, confirmation: &CefConfirmation) -> Result<(), CefError> {
        {
            let mut machine = self.machine();
            machine.heartbeat(confirmation, Instant::now())?;
        }
        Ok(())
    }

    /// Records the runtime outcome reported by the injected bootstrap.
    ///
    /// The report is bound to the current instance, context and attempt. Incompatible runtimes
    /// leave the failure budget untouched and are retried on a context change or after the probe
    /// interval, so a Steam update can recover without a daemon restart.
    ///
    /// # Errors
    /// Returns [`CefError::StaleConfirmation`] for a report that does not belong to the current
    /// attempt or that would downgrade an active mount.
    pub fn report_bootstrap(&self, report: &BootstrapReport) -> Result<(), CefError> {
        {
            let mut machine = self.machine();
            machine.report_bootstrap(report, Instant::now())?;
        }
        self.publish();
        Ok(())
    }

    /// Clears safe mode and resumes discovery. Returns whether safe mode was active.
    pub fn reset_safe_mode(&self) -> bool {
        let changed = {
            let mut machine = self.machine();
            machine.reset_safe_mode(Instant::now())
        };
        if changed {
            self.publish();
        }
        changed
    }

    /// Enters safe mode with a reason; used for a persisted marker at startup.
    pub fn enter_safe_mode(&self, reason: impl Into<String>) {
        self.machine().enter_safe_mode(reason);
        self.publish();
    }

    /// Restores a persisted safe mode, including the structured last failure when the marker has it.
    pub fn restore_safe_mode(&self, reason: impl Into<String>, failure: Option<crate::CefFailure>) {
        self.machine().enter_safe_mode_with(reason, failure);
        self.publish();
    }

    /// Records a failure reported by the injected frontend and applies backoff or safe mode.
    pub fn report_failure(&self, reason: impl Into<String>) {
        self.machine().report_failure(reason, Instant::now());
        self.publish();
    }

    pub(crate) fn on_tabs(&self, tabs: &[crate::CdpTabDescriptor]) {
        {
            let mut machine = self.machine();
            machine.on_tabs(tabs, Instant::now());
        }
        self.publish();
    }

    pub(crate) fn on_discovery_error(&self, error: &str) {
        {
            let mut machine = self.machine();
            machine.on_discovery_error(error, Instant::now());
        }
        self.publish();
    }

    pub(crate) fn on_discovery_timeout(&self, error: &str) {
        {
            let mut machine = self.machine();
            machine.on_discovery_timeout(error, Instant::now());
        }
        self.publish();
    }

    pub(crate) fn on_injection_result(&self, result: Result<(), CefError>) {
        {
            let mut state = self.qam_state();
            if result.is_ok() {
                if let Some(injection) = state.pending_injection.take() {
                    state.injected = Some(injection);
                }
            } else {
                state.pending_injection = None;
            }
        }
        {
            let mut machine = self.machine();
            machine.on_injection_result(result, Instant::now());
        }
        self.publish();
    }

    pub(crate) fn next_decision(&self) -> Decision {
        let mode_changed = self.refresh_qam_mode();
        let needs_reinject = {
            let state = self.qam_state();
            state
                .injected
                .as_ref()
                .map(|injection| injection.mode.as_str())
                != Some(state.mode.as_str())
        };
        let now = Instant::now();
        let mut machine = self.machine();
        let before = machine.status(now);
        let reinjected = needs_reinject && machine.force_reinject(now);
        let decision = machine.next_decision(now);
        let after = machine.status(now);
        drop(machine);
        if before != after || mode_changed || reinjected {
            self.publish();
        }
        decision
    }

    fn bootstrap_script(&self, attempt: &InjectionAttempt) -> String {
        let base = serde_json::to_string(&format!("{}/frontend/", self.frontend_base_url))
            .unwrap_or_else(|_| "\"/frontend/\"".to_owned());
        let qam_mode = serde_json::to_string(&self.prepare_qam_mode_for_injection(attempt))
            .unwrap_or_else(|_| "\"auto\"".to_owned());
        let info = serde_json::json!({
            "instance": attempt.instance,
            "context": attempt.context,
            "attempt": attempt.attempt,
        })
        .to_string();
        // The page-side bootstrap is a checked-in file so the Node tests execute exactly what the
        // daemon injects: it reuses an active mount and replaces a pending or failed one.
        let page = include_str!("bootstrap-page.js");
        format!(
            r"(() => {{
  window.__zerodeckFrontendBase = {base};
  window.__zerodeckQamMode = {qam_mode};
  window.__zerodeckCef = {info};
{page}
  zerodeckBootstrap(window);
}})();"
        )
    }

    fn machine(&self) -> MutexGuard<'_, CefMachine> {
        self.machine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self) {
        // `send` drops the value when there are no receivers; `send_replace` keeps the latest
        // status for a persistence task that subscribes after an initial safe-mode restore.
        let _ = self.status_tx.send_replace(self.status());
        self.changed.notify_waiters();
    }
}

/// Handle for stopping the supervisor task.
#[derive(Debug)]
pub struct CefHandle {
    shutdown: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl CefHandle {
    /// Requests shutdown and waits for the loop to finish.
    pub async fn shutdown(self) {
        let _ = self.shutdown.send(true);
        let _ = self.task.await;
    }
}

/// Starts the supervisor loop. Only one discovery/injection runs at a time.
pub fn spawn_supervisor(driver: Arc<dyn CefDriver>, supervisor: Arc<CefSupervisor>) -> CefHandle {
    let (shutdown, mut shutdown_rx) = watch::channel(false);
    let task = tokio::spawn(async move {
        loop {
            match supervisor.next_decision() {
                Decision::Discover => {
                    let result = tokio::select! {
                        () = wait_shutdown(&mut shutdown_rx) => break,
                        result = driver.list_targets() => result,
                    };
                    match result {
                        Ok(tabs) => supervisor.on_tabs(&tabs),
                        Err(err) if err.is_timeout() => {
                            supervisor.on_discovery_timeout(&err.to_string());
                        }
                        Err(err) => supervisor.on_discovery_error(&err.to_string()),
                    }
                }
                Decision::Inject(attempt) => {
                    let script = supervisor.bootstrap_script(&attempt);
                    let result = tokio::select! {
                        () = wait_shutdown(&mut shutdown_rx) => break,
                        result = driver.inject(&attempt.websocket_url, &script) => result,
                    };
                    supervisor.on_injection_result(result);
                }
                Decision::Wait(delay) => {
                    tokio::select! {
                        () = wait_shutdown(&mut shutdown_rx) => break,
                        () = tokio::time::sleep(delay) => {}
                        () = supervisor.changed.notified() => {}
                    }
                }
                Decision::Idle => {
                    tokio::select! {
                        () = wait_shutdown(&mut shutdown_rx) => break,
                        () = supervisor.changed.notified() => {}
                    }
                }
            }
        }
    });
    CefHandle { shutdown, task }
}

async fn wait_shutdown(shutdown: &mut watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if shutdown.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{CefSupervisor, CefSupervisorConfig, spawn_supervisor};
    use crate::driver::{CefDriver, DriverFuture};
    use crate::state::{CefConfirmation, CefStatus, CefTiming};
    use crate::{CdpTabDescriptor, CefError};

    fn tab(id: &str) -> CdpTabDescriptor {
        CdpTabDescriptor {
            id: id.to_owned(),
            title: "SharedJSContext".to_owned(),
            url: "https://steamloopback.host/index.html".to_owned(),
            websocket_debugger_url: Some(format!("ws://127.0.0.1:8080/devtools/page/{id}")),
        }
    }

    #[derive(Default)]
    struct FakeDriver {
        targets: Mutex<Vec<CdpTabDescriptor>>,
        injections: Mutex<Vec<String>>,
        fail: AtomicBool,
    }

    impl FakeDriver {
        fn set_targets(&self, targets: Vec<CdpTabDescriptor>) {
            *self.targets.lock().expect("targets") = targets;
        }

        fn injection_count(&self) -> usize {
            self.injections.lock().expect("injections").len()
        }
    }

    impl CefDriver for FakeDriver {
        fn list_targets(&self) -> DriverFuture<'_, Vec<CdpTabDescriptor>> {
            let targets = self.targets.lock().expect("targets").clone();
            Box::pin(async move { Ok(targets) })
        }

        fn inject(&self, websocket_url: &str, script: &str) -> DriverFuture<'_, ()> {
            self.injections
                .lock()
                .expect("injections")
                .push(websocket_url.to_owned());
            assert!(script.contains("__zerodeckCef"));
            let fail = self.fail.load(Ordering::SeqCst);
            Box::pin(async move {
                if fail {
                    Err(CefError::CdpEvaluationFailed("injected failure".to_owned()))
                } else {
                    Ok(())
                }
            })
        }
    }

    fn supervisor(timing: CefTiming) -> Arc<CefSupervisor> {
        Arc::new(
            CefSupervisor::new(CefSupervisorConfig {
                daemon_instance: "daemon-a".to_owned(),
                frontend_base_url: "http://127.0.0.1:1337".to_owned(),
                timing,
                enabled: true,
                qam_mode: "auto".to_owned(),
            })
            .expect("supervisor"),
        )
    }

    fn fast_timing() -> CefTiming {
        CefTiming {
            poll_interval: Duration::from_millis(5),
            confirm_timeout: Duration::from_secs(1),
            heartbeat_timeout: Duration::from_secs(5),
            retry_base: Duration::from_millis(5),
            retry_max: Duration::from_millis(20),
            incompatible_probe: Duration::from_millis(50),
            failure_window: Duration::from_secs(1),
            failures_before_safe_mode: 3,
        }
    }

    async fn wait_for(
        supervisor: &CefSupervisor,
        predicate: impl Fn(&CefStatus) -> bool,
    ) -> CefStatus {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let status = supervisor.status();
                if predicate(&status) {
                    return status;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("status within timeout")
    }

    fn confirmation(status: &CefStatus, qam_ready: bool) -> CefConfirmation {
        CefConfirmation {
            instance: "daemon-a".to_owned(),
            context: status.context.clone().expect("context"),
            attempt: status.attempt.clone().expect("attempt"),
            qam_ready,
            qam: None,
        }
    }

    #[tokio::test]
    async fn runner_injects_once_confirms_and_reinjects_on_context_change() {
        let driver = Arc::new(FakeDriver::default());
        driver.set_targets(vec![tab("1")]);
        let supervisor = supervisor(fast_timing());
        let handle = spawn_supervisor(driver.clone(), Arc::clone(&supervisor));

        let first = wait_for(&supervisor, |s| s.state == "bootstrapping").await;
        assert_eq!(driver.injection_count(), 1);
        assert_eq!(first.context.as_deref(), Some("1"));
        supervisor
            .confirm(&confirmation(&first, true))
            .expect("confirm");
        assert_eq!(supervisor.status().state, "active");
        assert!(supervisor.status().qam_ready);

        driver.set_targets(vec![tab("2")]);
        let second = wait_for(&supervisor, |s| {
            s.state == "bootstrapping" && s.context.as_deref() == Some("2")
        })
        .await;
        assert_ne!(first.attempt, second.attempt);
        assert_eq!(driver.injection_count(), 2);
        assert!(matches!(
            supervisor.confirm(&confirmation(&first, false)),
            Err(CefError::StaleConfirmation)
        ));

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn live_mode_source_reinjects_an_active_page_on_the_same_context() {
        let driver = Arc::new(FakeDriver::default());
        driver.set_targets(vec![tab("1")]);
        let supervisor = supervisor(fast_timing());
        let mode = Arc::new(Mutex::new("auto".to_owned()));
        let source = Arc::clone(&mode);
        supervisor.set_qam_mode_source(move || source.lock().expect("mode").clone());
        let handle = spawn_supervisor(driver.clone(), Arc::clone(&supervisor));

        let first = wait_for(&supervisor, |s| s.state == "bootstrapping").await;
        supervisor
            .confirm(&confirmation(&first, true))
            .expect("confirm");
        assert_eq!(supervisor.active_qam_mode().as_deref(), Some("auto"));

        *mode.lock().expect("mode") = "off".to_owned();
        let second = wait_for(&supervisor, |s| {
            s.state == "bootstrapping" && s.context.as_deref() == Some("1")
        })
        .await;
        assert_ne!(first.attempt, second.attempt);
        assert_eq!(driver.injection_count(), 2);
        assert_eq!(
            supervisor.active_qam_mode(),
            None,
            "a reinjected mode is not active before the frontend confirms it"
        );
        let pending = supervisor.qam_mode_snapshot();
        assert_eq!(pending.desired, "off");
        assert!(pending.pending);
        supervisor
            .confirm(&confirmation(&second, true))
            .expect("confirm second attempt");
        assert_eq!(supervisor.active_qam_mode().as_deref(), Some("off"));
        let confirmed = supervisor.qam_mode_snapshot();
        assert_eq!(confirmed.active.as_deref(), Some("off"));
        assert!(!confirmed.pending);

        handle.shutdown().await;
    }

    #[test]
    fn a_slow_stale_qam_mode_read_cannot_overwrite_a_newer_value() {
        use std::sync::Barrier;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let supervisor = Arc::new(supervisor(CefTiming::default()));
        let calls = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let source_calls = Arc::clone(&calls);
        let source_entered = Arc::clone(&entered);
        let source_release = Arc::clone(&release);
        supervisor.set_qam_mode_source(move || {
            let call = source_calls.fetch_add(1, Ordering::SeqCst);
            match call {
                0 => "auto".to_owned(),
                1 => {
                    let _ = source_entered.wait();
                    let _ = source_release.wait();
                    "auto".to_owned()
                }
                _ => "off".to_owned(),
            }
        });
        let slow_supervisor = Arc::clone(&supervisor);
        let slow = std::thread::spawn(move || slow_supervisor.effective_qam_mode());
        let _ = entered.wait();
        assert_eq!(supervisor.effective_qam_mode(), "off");
        let _ = release.wait();
        assert_eq!(slow.join().expect("slow refresh"), "off");
        assert_eq!(
            supervisor.qam_state().mode,
            "off",
            "a stale read must not overwrite a newer mode"
        );
    }

    #[tokio::test]
    async fn failed_injections_reach_safe_mode_and_reset_resumes() {
        let driver = Arc::new(FakeDriver::default());
        driver.set_targets(vec![tab("1")]);
        driver.fail.store(true, Ordering::SeqCst);
        let mut timing = fast_timing();
        timing.failures_before_safe_mode = 2;
        let supervisor = supervisor(timing);
        let handle = spawn_supervisor(driver.clone(), Arc::clone(&supervisor));

        wait_for(&supervisor, |s| s.state == "safe_mode").await;
        assert!(supervisor.status().reason.is_some());
        assert!(supervisor.reset_safe_mode());
        driver.fail.store(false, Ordering::SeqCst);
        wait_for(&supervisor, |s| s.state == "bootstrapping").await;

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn one_hundred_context_changes_do_not_accumulate_attempts() {
        let driver = Arc::new(FakeDriver::default());
        driver.set_targets(vec![tab("0")]);
        let supervisor = supervisor(fast_timing());
        let handle = spawn_supervisor(driver.clone(), Arc::clone(&supervisor));

        let first = wait_for(&supervisor, |s| s.state == "bootstrapping").await;
        supervisor
            .confirm(&confirmation(&first, true))
            .expect("confirm initial");

        for index in 1..=100 {
            let expected = index.to_string();
            driver.set_targets(vec![tab(&expected)]);
            let status = wait_for(&supervisor, |s| {
                s.state == "bootstrapping" && s.context.as_deref() == Some(expected.as_str())
            })
            .await;
            supervisor
                .confirm(&confirmation(&status, true))
                .expect("confirm context");
            assert_eq!(supervisor.status().state, "active");
        }

        assert_eq!(driver.injection_count(), 101);
        handle.shutdown().await;
    }

    #[test]
    fn bootstrap_script_reuses_an_active_mount_and_carries_the_attempt() {
        let supervisor = supervisor(CefTiming::default());
        let attempt = super::InjectionAttempt {
            instance: "daemon-a".to_owned(),
            context: "42".to_owned(),
            attempt: "attempt-1".to_owned(),
            websocket_url: "ws://127.0.0.1:8080/devtools/page/42".to_owned(),
        };
        let script = supervisor.bootstrap_script(&attempt);
        assert!(script.contains("__zerodeckBootstrap"));
        assert!(script.contains("zerodeckBootstrap(window)"));
        assert!(script.contains("zerodeck:cef-attempt"));
        assert!(script.contains("zerodeck:bootstrap-retry"));
        assert!(script.contains("attempt-1"));
        assert!(script.contains("__zerodeckQamMode"));
        assert!(script.contains("bootstrap.js?"));
        assert!(script.contains("http://127.0.0.1:1337/frontend/"));
    }

    #[test]
    fn rejects_non_loopback_frontend_or_empty_instance() {
        let base = CefSupervisorConfig {
            daemon_instance: "daemon-a".to_owned(),
            frontend_base_url: "http://127.0.0.1:1337".to_owned(),
            timing: CefTiming::default(),
            enabled: true,
            qam_mode: "auto".to_owned(),
        };
        assert!(CefSupervisor::new(base.clone()).is_ok());
        assert!(
            CefSupervisor::new(CefSupervisorConfig {
                frontend_base_url: "http://10.0.0.5:1337".to_owned(),
                ..base.clone()
            })
            .is_err()
        );
        assert!(
            CefSupervisor::new(CefSupervisorConfig {
                daemon_instance: String::new(),
                ..base
            })
            .is_err()
        );
    }

    #[test]
    fn safe_mode_is_visible_to_a_late_status_subscriber() {
        let supervisor = supervisor(CefTiming::default());
        supervisor.enter_safe_mode("persisted marker");
        let status = supervisor.subscribe().borrow().clone();
        assert_eq!(status.state, "safe_mode");
        assert_eq!(status.reason.as_deref(), Some("persisted marker"));
    }
}
