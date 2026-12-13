//! Deterministic CEF supervision state machine and its wire-facing status.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{CdpTabDescriptor, CefError, is_gamepadui_tab, is_loopback_ws_url};
use zerodeck_protocol::{QamPhase, QamStatus, QamSurface};

/// Public snapshot of the Steam integration, independent from daemon health.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CefStatus {
    /// Machine phase: `waiting_for_steam`, `attaching`, `bootstrapping`, `active`, `incompatible`,
    /// `backoff`, `safe_mode`, or `disabled`.
    pub state: String,
    /// Most recent reason for the current phase, when one exists.
    pub reason: Option<String>,
    /// Stable machine-readable category for `reason`, so clients never parse the message.
    ///
    /// Missing on responses from older daemons; consumers must treat absence as `unknown`.
    #[serde(default)]
    pub reason_code: Option<String>,
    /// Identifier of the injection attempt the frontend must confirm, when one is outstanding.
    pub attempt: Option<String>,
    /// CEF target id of the current attempt.
    pub context: Option<String>,
    /// Whether the injected frontend confirmed that the Quick Access Menu is mounted.
    pub qam_ready: bool,
    /// Structured lifecycle reported by the injected frontend.
    #[serde(default)]
    pub qam: QamStatus,
    /// Failures still inside the rolling failure window.
    pub consecutive_failures: usize,
    /// Milliseconds until the next automatic attempt while in `backoff`.
    pub retry_in_ms: Option<u64>,
    /// What the injected bootstrap reported about the page runtime.
    #[serde(default)]
    pub client: CefClientStatus,
    /// Structured last failure, preserved separately from the `safe_mode` reason text.
    #[serde(default)]
    pub last_failure: Option<CefFailure>,
}

/// Bounded, machine-readable failure kept for diagnosis and persisted across a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefFailure {
    /// Stable reason code for the failure (`bootstrap_failed`, `attach_failed`, ...).
    pub code: String,
    /// Sanitized, bounded explanation.
    pub reason: Option<String>,
    /// Failures inside the rolling window when this one was recorded.
    pub count: usize,
    /// Unix timestamp, for operator context only.
    pub at: u64,
}

/// Runtime capability reported by the injected page bootstrap.
///
/// An incompatible client is a stable property of that Steam page, not a loader crash: it is kept
/// apart from the failure budget so the panel is not hidden behind safe mode while waiting for a
/// client update that finally exposes the React runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefClientStatus {
    /// `unknown`, `ready` or `incompatible`.
    pub runtime: String,
    /// Bootstrap strategy: `globals`, `webpack`, `esm` or `unknown`.
    pub strategy: Option<String>,
    /// Bounded explanation when the runtime cannot start the loader.
    pub reason: Option<String>,
}

impl Default for CefClientStatus {
    fn default() -> Self {
        Self {
            runtime: "unknown".to_owned(),
            strategy: None,
            reason: None,
        }
    }
}

impl CefClientStatus {
    fn incompatible(report: &BootstrapReport) -> Self {
        Self {
            runtime: "incompatible".to_owned(),
            strategy: bounded(report.strategy.clone()),
            reason: bounded(report.reason.clone()),
        }
    }

    fn ready(report: &BootstrapReport) -> Self {
        Self {
            runtime: "ready".to_owned(),
            strategy: bounded(report.strategy.clone()),
            reason: None,
        }
    }
}

/// Outcome the injected bootstrap reports for one injection attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootstrapOutcome {
    /// React and the loader module started.
    Ready,
    /// The page exposes a module system this build cannot bootstrap.
    Incompatible,
    /// The page looked bootstrappable but the loader could not start.
    Failed,
}

/// Bootstrap report bound to one daemon instance, CEF target and attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapReport {
    /// Daemon instance that created the attempt.
    pub instance: String,
    /// CEF target the bootstrap ran in.
    pub context: String,
    /// Attempt id carried by the injected bootstrap.
    pub attempt: String,
    /// Result of the bootstrap attempt.
    pub outcome: BootstrapOutcome,
    /// Detected strategy, when one exists.
    #[serde(default)]
    pub strategy: Option<String>,
    /// Explanation for `incompatible` or `failed`.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Caps diagnostic text so a page cannot grow the supervisor state or logs without bound.
fn bounded(value: Option<String>) -> Option<String> {
    value.map(|value| value.chars().take(200).collect())
}

fn normalize_qam(mut qam: QamStatus) -> QamStatus {
    qam.reason = bounded(qam.reason);
    qam
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Confirmation sent by the injected frontend for one specific injection attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefConfirmation {
    /// Daemon instance that created the attempt.
    pub instance: String,
    /// CEF target id the bootstrap was injected into.
    pub context: String,
    /// Opaque attempt id carried by the injected bootstrap.
    pub attempt: String,
    /// True once the Quick Access Menu is mounted, not merely when the bundle connected.
    #[serde(default)]
    pub qam_ready: bool,
    /// Structured lifecycle for new clients; absent on legacy confirmations.
    #[serde(default)]
    pub qam: Option<QamStatus>,
}

/// One injection attempt, bound to a daemon instance, CEF target and attempt id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InjectionAttempt {
    pub instance: String,
    pub context: String,
    pub attempt: String,
    pub websocket_url: String,
}

/// Timing and failure policy for the supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CefTiming {
    pub poll_interval: Duration,
    pub confirm_timeout: Duration,
    pub heartbeat_timeout: Duration,
    pub retry_base: Duration,
    pub retry_max: Duration,
    /// How long an incompatible client waits before the supervisor probes the page again. A Steam
    /// update or page reload can expose a runtime the previous probe did not see; the probe never
    /// consumes the failure budget.
    pub incompatible_probe: Duration,
    pub failure_window: Duration,
    pub failures_before_safe_mode: usize,
}

impl Default for CefTiming {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(1),
            confirm_timeout: Duration::from_secs(10),
            heartbeat_timeout: Duration::from_secs(30),
            retry_base: Duration::from_secs(1),
            retry_max: Duration::from_secs(30),
            incompatible_probe: Duration::from_secs(60),
            failure_window: Duration::from_secs(60),
            failures_before_safe_mode: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    WaitingForSteam,
    Attaching,
    Bootstrapping,
    Active,
    /// The page runtime cannot start this loader build. Probed again on context change or after
    /// the configured interval, without consuming the failure budget.
    Incompatible,
    Backoff,
    SafeMode,
    Disabled,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Self::WaitingForSteam => "waiting_for_steam",
            Self::Attaching => "attaching",
            Self::Bootstrapping => "bootstrapping",
            Self::Active => "active",
            Self::Incompatible => "incompatible",
            Self::Backoff => "backoff",
            Self::SafeMode => "safe_mode",
            Self::Disabled => "disabled",
        }
    }
}

/// Stable categories for [`CefStatus::reason`].
///
/// These are part of the public `/cef/status` contract: clients branch on the code and only
/// display the human message. New variants may be added; existing names never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CefReasonCode {
    /// The local CDP endpoint could not be reached or answered unusably.
    DebuggerUnavailable,
    /// The local CDP endpoint did not answer before the discovery deadline.
    DebuggerTimeout,
    /// Steam answered but exposed no eligible `GamepadUI` target.
    NoEligibleContext,
    /// The `GamepadUI` context that was in use disappeared.
    ContextGone,
    /// The injected bundle reported that it could not start.
    BootstrapFailed,
    /// The bundle connected but the page did not confirm the panel mount in time.
    ConfirmationTimeout,
    /// The bundle connected but never mounted the panel.
    WaitingForQamMount,
    /// A mounted frontend stopped sending heartbeats.
    HeartbeatLost,
    /// The page runtime cannot bootstrap this loader build.
    RuntimeIncompatible,
    /// Repeated failures stopped automatic injection.
    SafeMode,
}

impl CefReasonCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::DebuggerUnavailable => "debugger_unavailable",
            Self::DebuggerTimeout => "debugger_timeout",
            Self::NoEligibleContext => "no_eligible_context",
            Self::ContextGone => "context_gone",
            Self::BootstrapFailed => "bootstrap_failed",
            Self::ConfirmationTimeout => "confirmation_timeout",
            Self::WaitingForQamMount => "waiting_for_qam_mount",
            Self::HeartbeatLost => "heartbeat_lost",
            Self::RuntimeIncompatible => "runtime_incompatible",
            Self::SafeMode => "safe_mode",
        }
    }
}

/// What the supervisor loop should do next.
#[derive(Debug)]
pub(crate) enum Decision {
    Discover,
    Inject(InjectionAttempt),
    Wait(Duration),
    Idle,
}

#[derive(Debug)]
pub(crate) struct CefMachine {
    instance: String,
    timing: CefTiming,
    phase: Phase,
    reason: Option<String>,
    reason_code: Option<CefReasonCode>,
    attempt: Option<InjectionAttempt>,
    qam_ready: bool,
    qam: QamStatus,
    client: CefClientStatus,
    next_probe_at: Option<Instant>,
    failures: VecDeque<Instant>,
    next_retry_at: Option<Instant>,
    next_discovery_at: Instant,
    confirm_deadline: Option<Instant>,
    last_heartbeat: Option<Instant>,
    injection_in_flight: bool,
    last_failure: Option<CefFailure>,
}

impl CefMachine {
    pub(crate) fn new(instance: String, timing: CefTiming, enabled: bool, now: Instant) -> Self {
        Self {
            instance,
            timing,
            phase: if enabled {
                Phase::WaitingForSteam
            } else {
                Phase::Disabled
            },
            reason: None,
            reason_code: None,
            attempt: None,
            qam_ready: false,
            qam: QamStatus::default(),
            client: CefClientStatus::default(),
            next_probe_at: None,
            failures: VecDeque::new(),
            next_retry_at: None,
            next_discovery_at: now,
            confirm_deadline: None,
            last_heartbeat: None,
            injection_in_flight: false,
            last_failure: None,
        }
    }

    pub(crate) fn status(&self, now: Instant) -> CefStatus {
        CefStatus {
            state: self.phase.as_str().to_owned(),
            reason: self.reason.clone(),
            reason_code: self.reason_code.map(|code| code.as_str().to_owned()),
            attempt: self.attempt.as_ref().map(|a| a.attempt.clone()),
            context: self.attempt.as_ref().map(|a| a.context.clone()),
            qam_ready: self.qam_ready,
            qam: self.qam.clone(),
            consecutive_failures: self.failures.len(),
            retry_in_ms: self.next_retry_at.map(|retry| {
                u64::try_from(retry.saturating_duration_since(now).as_millis()).unwrap_or(u64::MAX)
            }),
            client: self.client.clone(),
            last_failure: self.last_failure.clone(),
        }
    }

    pub(crate) fn confirm(
        &mut self,
        confirmation: &CefConfirmation,
        now: Instant,
    ) -> Result<(), CefError> {
        let Some(attempt) = &self.attempt else {
            return Err(CefError::StaleConfirmation);
        };
        if attempt.instance != confirmation.instance
            || attempt.context != confirmation.context
            || attempt.attempt != confirmation.attempt
            || !matches!(self.phase, Phase::Bootstrapping | Phase::Active)
        {
            return Err(CefError::StaleConfirmation);
        }
        self.last_heartbeat = Some(now);
        let qam = confirmation.qam.clone().map(normalize_qam).or_else(|| {
            confirmation.qam_ready.then_some(QamStatus {
                surface: QamSurface::Overlay,
                phase: QamPhase::Ready,
                registered: true,
                mounted: true,
                visible: false,
                reason: None,
            })
        });
        if let Some(qam) = qam {
            self.qam = qam;
        }
        let healthy = confirmation.qam_ready
            || matches!(
                self.qam.phase,
                QamPhase::Prepared | QamPhase::Ready | QamPhase::Degraded
            )
            || self.qam.registered
            || self.qam.mounted;
        if healthy {
            self.phase = Phase::Active;
            self.qam_ready = self.qam.mounted || confirmation.qam_ready;
            let waiting_for_native =
                self.qam.phase == QamPhase::Prepared && !self.qam.registered && !self.qam.mounted;
            if waiting_for_native {
                self.reason =
                    Some("native patch installed; waiting for Steam to render the tab".to_owned());
                self.reason_code = Some(CefReasonCode::WaitingForQamMount);
            } else {
                self.reason = None;
                self.reason_code = None;
            }
            self.confirm_deadline = None;
            if self.client.runtime != "ready" {
                "ready".clone_into(&mut self.client.runtime);
            }
        } else if self.phase == Phase::Bootstrapping {
            self.reason = Some("bundle connected; waiting for QAM mount".to_owned());
            self.reason_code = Some(CefReasonCode::WaitingForQamMount);
        }
        Ok(())
    }

    /// Records the runtime outcome reported by the injected bootstrap.
    ///
    /// An `incompatible` outcome is a property of the page, not a loader failure: it does not touch
    /// the failure budget and is retried only on a context change or after `incompatible_probe`.
    /// Reports from an older attempt are stale. A report that arrives after the panel is already
    /// active is ignored, so a late or duplicated message can never downgrade a healthy mount.
    pub(crate) fn report_bootstrap(
        &mut self,
        report: &BootstrapReport,
        now: Instant,
    ) -> Result<(), CefError> {
        let Some(attempt) = &self.attempt else {
            return Err(CefError::StaleConfirmation);
        };
        if attempt.instance != report.instance
            || attempt.context != report.context
            || attempt.attempt != report.attempt
        {
            return Err(CefError::StaleConfirmation);
        }

        match self.phase {
            Phase::Active => {
                // A confirmation already proved the page healthy; only a `ready` repeat is useful.
                if report.outcome == BootstrapOutcome::Ready && self.client.runtime != "ready" {
                    self.client = CefClientStatus::ready(report);
                }
                return Ok(());
            }
            Phase::Incompatible => {
                // Duplicated incompatible reports from the same page are idempotent.
                if report.outcome == BootstrapOutcome::Incompatible
                    && self.client == CefClientStatus::incompatible(report)
                {
                    return Ok(());
                }
                return Err(CefError::StaleConfirmation);
            }
            Phase::Bootstrapping => {}
            _ => return Err(CefError::StaleConfirmation),
        }

        match report.outcome {
            BootstrapOutcome::Ready => {
                self.client = CefClientStatus::ready(report);
            }
            BootstrapOutcome::Incompatible => {
                self.client = CefClientStatus::incompatible(report);
                self.phase = Phase::Incompatible;
                self.reason = None;
                self.reason_code = Some(CefReasonCode::RuntimeIncompatible);
                self.qam_ready = false;
                self.qam = QamStatus::default();
                self.confirm_deadline = None;
                self.last_heartbeat = None;
                self.injection_in_flight = false;
                self.next_retry_at = None;
                self.next_probe_at = Some(now + self.timing.incompatible_probe);
            }
            BootstrapOutcome::Failed => {
                self.client = CefClientStatus {
                    runtime: "unknown".to_owned(),
                    strategy: bounded(report.strategy.clone()),
                    reason: bounded(report.reason.clone()),
                };
                let reason = bounded(report.reason.clone())
                    .unwrap_or_else(|| "frontend bootstrap failed".to_owned());
                self.record_failure(reason, CefReasonCode::BootstrapFailed, now);
            }
        }
        Ok(())
    }

    pub(crate) fn heartbeat(
        &mut self,
        confirmation: &CefConfirmation,
        now: Instant,
    ) -> Result<(), CefError> {
        let Some(attempt) = &self.attempt else {
            return Err(CefError::StaleConfirmation);
        };
        if attempt.instance != confirmation.instance
            || attempt.context != confirmation.context
            || attempt.attempt != confirmation.attempt
            || !matches!(self.phase, Phase::Bootstrapping | Phase::Active)
        {
            return Err(CefError::StaleConfirmation);
        }
        self.last_heartbeat = Some(now);
        if let Some(qam) = confirmation.qam.clone() {
            self.qam = normalize_qam(qam);
            self.qam_ready = self.qam.mounted;
        }
        Ok(())
    }

    pub(crate) fn enter_safe_mode(&mut self, reason: impl Into<String>) {
        self.enter_safe_mode_with(reason, None);
    }

    pub(crate) fn enter_safe_mode_with(
        &mut self,
        reason: impl Into<String>,
        failure: Option<CefFailure>,
    ) {
        self.phase = Phase::SafeMode;
        if failure.is_some() {
            self.last_failure = failure;
        }
        self.reason = Some(reason.into());
        self.reason_code = Some(CefReasonCode::SafeMode);
        self.attempt = None;
        self.qam_ready = false;
        self.qam = QamStatus::default();
        self.client = CefClientStatus::default();
        self.next_probe_at = None;
        self.confirm_deadline = None;
        self.last_heartbeat = None;
        self.injection_in_flight = false;
        self.next_retry_at = None;
    }

    pub(crate) fn reset_safe_mode(&mut self, now: Instant) -> bool {
        let was_safe = self.phase == Phase::SafeMode;
        if was_safe {
            self.phase = Phase::WaitingForSteam;
            self.reason = None;
            self.reason_code = None;
            self.failures.clear();
            self.attempt = None;
            self.qam_ready = false;
            self.qam = QamStatus::default();
            self.client = CefClientStatus::default();
            self.last_failure = None;
            self.next_probe_at = None;
            self.last_heartbeat = None;
            self.next_retry_at = None;
            self.next_discovery_at = now;
        }
        was_safe
    }

    pub(crate) fn report_failure(&mut self, reason: impl Into<String>, now: Instant) {
        self.record_failure(reason.into(), CefReasonCode::BootstrapFailed, now);
    }

    pub(crate) fn on_discovery_error(&mut self, error: &str, now: Instant) {
        self.on_discovery_failure(error, CefReasonCode::DebuggerUnavailable, now);
    }

    pub(crate) fn on_discovery_timeout(&mut self, error: &str, now: Instant) {
        self.on_discovery_failure(error, CefReasonCode::DebuggerTimeout, now);
    }

    fn on_discovery_failure(&mut self, error: &str, code: CefReasonCode, now: Instant) {
        if self.phase == Phase::Incompatible {
            // Keep the runtime diagnosis; a transient debugger error must not replace it.
            self.next_probe_at = Some(now + self.timing.poll_interval);
            return;
        }
        let label = match code {
            CefReasonCode::DebuggerTimeout => "Steam CEF debugger timed out",
            _ => "Steam CEF debugger unavailable",
        };
        self.reason = Some(format!("{label}: {error}"));
        self.reason_code = Some(code);
        match self.phase {
            Phase::WaitingForSteam | Phase::Active | Phase::Bootstrapping => {
                self.next_discovery_at = now + self.timing.poll_interval;
            }
            Phase::Attaching
            | Phase::Incompatible
            | Phase::Backoff
            | Phase::SafeMode
            | Phase::Disabled => {}
        }
    }

    pub(crate) fn on_tabs(&mut self, tabs: &[CdpTabDescriptor], now: Instant) {
        if matches!(self.phase, Phase::SafeMode | Phase::Disabled) {
            return;
        }
        let candidate = tabs.iter().find(|tab| {
            is_gamepadui_tab(tab)
                && tab
                    .websocket_debugger_url
                    .as_deref()
                    .is_some_and(is_loopback_ws_url)
        });

        let Some(tab) = candidate else {
            if matches!(
                self.phase,
                Phase::Active | Phase::Bootstrapping | Phase::Incompatible
            ) {
                self.phase = Phase::WaitingForSteam;
                self.reason = Some("GamepadUI context is gone".to_owned());
                self.reason_code = Some(CefReasonCode::ContextGone);
                self.attempt = None;
                self.qam_ready = false;
                self.qam = QamStatus::default();
                self.client = CefClientStatus::default();
                self.next_probe_at = None;
                self.confirm_deadline = None;
            } else if self.phase == Phase::WaitingForSteam {
                // `/json` answered, so the debugger is reachable but this client exposes no target
                // this loader can attach to. This is an expected prerequisite, not an injection
                // failure: it never consumes the failure budget.
                self.reason = Some(
                    "Steam is reachable but no eligible GamepadUI context is available".to_owned(),
                );
                self.reason_code = Some(CefReasonCode::NoEligibleContext);
            }
            self.next_discovery_at = now + self.timing.poll_interval;
            return;
        };

        let Some(websocket_url) = tab.websocket_debugger_url.clone() else {
            return;
        };

        if self.phase == Phase::Incompatible {
            let same_context = self.attempt.as_ref().is_some_and(|attempt| {
                attempt.context == tab.id && attempt.websocket_url == websocket_url
            });
            let probe_due = self.next_probe_at.is_none_or(|probe| now >= probe);
            if same_context && !probe_due {
                self.next_discovery_at = now + self.timing.poll_interval;
                return;
            }
            // The page may have been reloaded or replaced by a client update. Forget the previous
            // diagnosis and probe this context again with a fresh attempt.
            self.client = CefClientStatus::default();
            self.next_probe_at = None;
        }

        if let Some(attempt) = &self.attempt
            && attempt.context == tab.id
            && attempt.websocket_url == websocket_url
            && matches!(self.phase, Phase::Active | Phase::Bootstrapping)
        {
            if self.phase == Phase::Active {
                self.reason = None;
                self.reason_code = None;
            } else if matches!(
                self.reason_code,
                Some(CefReasonCode::DebuggerUnavailable | CefReasonCode::DebuggerTimeout)
            ) {
                self.reason = Some("Waiting for ZeroDeck panel mount".to_owned());
                self.reason_code = Some(CefReasonCode::WaitingForQamMount);
            }
            self.next_discovery_at = now + self.timing.poll_interval;
            return;
        }

        self.attempt = Some(InjectionAttempt {
            instance: self.instance.clone(),
            context: tab.id.clone(),
            attempt: Uuid::new_v4().to_string(),
            websocket_url,
        });
        self.phase = Phase::Attaching;
        self.reason = None;
        self.reason_code = None;
        self.qam_ready = false;
        self.qam = QamStatus::default();
        self.confirm_deadline = None;
        self.injection_in_flight = false;
        self.next_discovery_at = now;
    }

    pub(crate) fn on_injection_result(&mut self, result: Result<(), CefError>, now: Instant) {
        self.injection_in_flight = false;
        match result {
            Ok(()) => {
                self.phase = Phase::Bootstrapping;
                self.reason = None;
                self.reason_code = None;
                self.confirm_deadline = Some(now + self.timing.confirm_timeout);
                self.next_discovery_at = now + self.timing.poll_interval;
            }
            Err(err) => self.record_failure(
                format!("bootstrap injection failed: {err}"),
                CefReasonCode::BootstrapFailed,
                now,
            ),
        }
    }

    pub(crate) fn next_decision(&mut self, now: Instant) -> Decision {
        if self.phase == Phase::Active
            && self.last_heartbeat.is_none_or(|last| {
                now.saturating_duration_since(last) > self.timing.heartbeat_timeout
            })
        {
            self.phase = Phase::WaitingForSteam;
            self.reason = Some("frontend heartbeat lost".to_owned());
            self.reason_code = Some(CefReasonCode::HeartbeatLost);
            self.attempt = None;
            self.qam_ready = false;
            self.qam = QamStatus::default();
            self.last_heartbeat = None;
            self.next_discovery_at = now;
        }
        if self.phase == Phase::Bootstrapping
            && self
                .confirm_deadline
                .is_some_and(|deadline| now >= deadline)
        {
            self.record_failure(
                "frontend did not confirm the injection".to_owned(),
                CefReasonCode::ConfirmationTimeout,
                now,
            );
        }

        match self.phase {
            Phase::WaitingForSteam => {
                if now < self.next_discovery_at {
                    Decision::Wait(self.next_discovery_at.saturating_duration_since(now))
                } else {
                    Decision::Discover
                }
            }
            Phase::Attaching => {
                if self.injection_in_flight {
                    return Decision::Wait(self.timing.poll_interval);
                }
                let Some(attempt) = self.attempt.clone() else {
                    self.phase = Phase::WaitingForSteam;
                    self.next_discovery_at = now;
                    return Decision::Discover;
                };
                self.injection_in_flight = true;
                Decision::Inject(attempt)
            }
            Phase::Bootstrapping => {
                let deadline = self.confirm_deadline.unwrap_or(now);
                let wait = deadline.saturating_duration_since(now);
                if now >= self.next_discovery_at {
                    self.next_discovery_at = now + self.timing.poll_interval;
                    Decision::Discover
                } else {
                    Decision::Wait(wait.min(self.next_discovery_at.saturating_duration_since(now)))
                }
            }
            Phase::Active => {
                if now >= self.next_discovery_at {
                    Decision::Discover
                } else {
                    Decision::Wait(self.next_discovery_at.saturating_duration_since(now))
                }
            }
            Phase::Incompatible => {
                let due = self.next_probe_at.unwrap_or(now);
                if now >= due {
                    Decision::Discover
                } else {
                    Decision::Wait(due.saturating_duration_since(now))
                }
            }
            Phase::Backoff => {
                let retry = self.next_retry_at.unwrap_or(now);
                if now >= retry {
                    self.phase = Phase::WaitingForSteam;
                    self.next_retry_at = None;
                    self.next_discovery_at = now;
                    Decision::Discover
                } else {
                    Decision::Wait(retry.saturating_duration_since(now))
                }
            }
            Phase::SafeMode | Phase::Disabled => Decision::Idle,
        }
    }

    fn record_failure(&mut self, reason: String, code: CefReasonCode, now: Instant) {
        // Keep the underlying failure in the safe-mode reason: "repeated bootstrap failures" alone
        // sent the operator to the wrong next step during #57 diagnosis.
        let safe_mode_reason = format!("repeated bootstrap failures; last: {reason}");
        self.failures.push_back(now);
        while self
            .failures
            .front()
            .is_some_and(|first| now.saturating_duration_since(*first) > self.timing.failure_window)
        {
            let _ = self.failures.pop_front();
        }

        self.attempt = None;
        self.qam_ready = false;
        self.qam = QamStatus::default();
        self.confirm_deadline = None;
        self.last_heartbeat = None;
        self.injection_in_flight = false;
        self.reason = Some(reason.clone());
        self.reason_code = Some(code);
        self.last_failure = Some(CefFailure {
            code: code.as_str().to_owned(),
            reason: bounded(Some(reason)),
            count: self.failures.len(),
            at: unix_now(),
        });

        if self.failures.len() >= self.timing.failures_before_safe_mode.max(1) {
            self.enter_safe_mode(safe_mode_reason);
            return;
        }

        self.phase = Phase::Backoff;
        self.next_retry_at = Some(now + self.backoff_delay(self.failures.len()));
    }

    fn backoff_delay(&self, failures: usize) -> Duration {
        let exponent = u32::try_from(failures.saturating_sub(1).min(5)).unwrap_or(5);
        let scaled = self
            .timing
            .retry_base
            .saturating_mul(1_u32 << exponent)
            .min(self.timing.retry_max);
        // Deterministic jitter of up to 1/8 of the delay keeps retries from synchronizing without
        // adding an RNG dependency.
        let base_millis = u64::try_from(scaled.as_millis()).unwrap_or(u64::MAX);
        let span = (base_millis / 8).max(1);
        let offset = u64::from(exponent).wrapping_mul(2_654_435_761) % span;
        let millis = base_millis.saturating_sub(span / 2).saturating_add(offset);
        Duration::from_millis(millis.max(1)).min(self.timing.retry_max)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        BootstrapOutcome, BootstrapReport, CefClientStatus, CefConfirmation, CefFailure,
        CefMachine, CefTiming, Decision, InjectionAttempt, Phase,
    };
    use crate::{CdpTabDescriptor, CefError};
    use zerodeck_protocol::{QamPhase, QamStatus, QamSurface};

    fn tab(id: &str) -> CdpTabDescriptor {
        CdpTabDescriptor {
            id: id.to_owned(),
            title: "SharedJSContext".to_owned(),
            url: "https://steamloopback.host/index.html".to_owned(),
            websocket_debugger_url: Some(format!("ws://127.0.0.1:8080/devtools/page/{id}")),
        }
    }

    fn machine() -> CefMachine {
        CefMachine::new(
            "instance-a".to_owned(),
            CefTiming::default(),
            true,
            Instant::now(),
        )
    }

    fn drive_to_bootstrapping(machine: &mut CefMachine, now: Instant) -> InjectionAttempt {
        machine.on_tabs(&[tab("ctx-1")], now);
        match machine.next_decision(now) {
            Decision::Inject(attempt) => {
                machine.on_injection_result(Ok(()), now);
                attempt
            }
            other => panic!("expected injection, got {other:?}"),
        }
    }

    fn confirmation(attempt: &InjectionAttempt) -> CefConfirmation {
        CefConfirmation {
            instance: attempt.instance.clone(),
            context: attempt.context.clone(),
            attempt: attempt.attempt.clone(),
            qam_ready: true,
            qam: None,
        }
    }

    #[test]
    fn confirmation_binds_instance_context_and_attempt() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        assert_eq!(machine.status(now).state, Phase::Bootstrapping.as_str());

        for mutated in [
            CefConfirmation {
                instance: "other".to_owned(),
                ..confirmation(&attempt)
            },
            CefConfirmation {
                context: "ctx-2".to_owned(),
                ..confirmation(&attempt)
            },
            CefConfirmation {
                attempt: "other".to_owned(),
                ..confirmation(&attempt)
            },
        ] {
            assert!(matches!(
                machine.confirm(&mutated, now),
                Err(CefError::StaleConfirmation)
            ));
        }

        let mut bootstrap = confirmation(&attempt);
        bootstrap.qam_ready = false;
        assert!(machine.confirm(&bootstrap, now).is_ok());
        assert_eq!(machine.status(now).state, Phase::Bootstrapping.as_str());
        assert!(!machine.status(now).qam_ready);

        assert!(machine.confirm(&confirmation(&attempt), now).is_ok());
        assert_eq!(machine.status(now).state, Phase::Active.as_str());
        assert!(machine.status(now).qam_ready);
    }

    #[test]
    fn context_change_starts_a_new_attempt_and_rejects_the_old_confirmation() {
        let now = Instant::now();
        let mut machine = machine();
        let first = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&first), now)
            .expect("confirm");

        machine.on_tabs(&[tab("ctx-2")], now + Duration::from_millis(1));
        let second = match machine.next_decision(now + Duration::from_millis(1)) {
            Decision::Inject(attempt) => attempt,
            other => panic!("expected a new injection, got {other:?}"),
        };
        assert_ne!(first.attempt, second.attempt);
        assert_eq!(second.context, "ctx-2");
        assert!(matches!(
            machine.confirm(&confirmation(&first), now + Duration::from_millis(1)),
            Err(CefError::StaleConfirmation)
        ));
    }

    #[test]
    fn repeated_failures_enter_safe_mode_within_the_window() {
        let now = Instant::now();
        let mut machine = machine();
        for step in 0..3 {
            machine.report_failure("inject failed", now + Duration::from_secs(step));
            if step < 2 {
                assert_eq!(machine.status(now).state, Phase::Backoff.as_str());
            }
        }
        let safe = machine.status(now);
        assert_eq!(safe.state, Phase::SafeMode.as_str());
        assert_eq!(safe.reason_code.as_deref(), Some("safe_mode"));
        assert!(
            safe.reason
                .as_deref()
                .is_some_and(|reason| reason.contains("last: inject failed")),
            "the last failure must survive safe mode: {safe:?}"
        );
        let failure = safe.last_failure.expect("structured failure");
        assert_eq!(failure.code, "bootstrap_failed");
        assert_eq!(failure.count, 3);
        assert!(
            failure
                .reason
                .as_deref()
                .is_some_and(|reason| reason.contains("inject failed"))
        );
        assert!(machine.reset_safe_mode(now + Duration::from_secs(4)));
        assert_eq!(machine.status(now).state, Phase::WaitingForSteam.as_str());
        assert!(machine.status(now).last_failure.is_none());
        assert!(!machine.reset_safe_mode(now));
    }

    #[test]
    fn structured_failure_survives_a_restored_safe_mode() {
        let now = Instant::now();
        let mut machine = machine();
        machine.enter_safe_mode_with(
            "persisted CEF safe mode",
            Some(CefFailure {
                code: "bootstrap_failed".to_owned(),
                reason: Some("inject failed".to_owned()),
                count: 3,
                at: 1_700_000_000,
            }),
        );
        let status = machine.status(now);
        assert_eq!(status.state, "safe_mode");
        let failure = status.last_failure.expect("restored failure");
        assert_eq!(failure.code, "bootstrap_failed");
        assert_eq!(failure.reason.as_deref(), Some("inject failed"));
    }

    #[test]
    fn failures_outside_the_window_do_not_trip_safe_mode() {
        let now = Instant::now();
        let mut machine = machine();
        machine.report_failure("first", now);
        machine.report_failure("second", now + Duration::from_secs(61));
        machine.report_failure("third", now + Duration::from_secs(62));
        assert_eq!(
            machine.status(now + Duration::from_secs(62)).state,
            Phase::Backoff.as_str()
        );
        assert_eq!(
            machine
                .status(now + Duration::from_secs(62))
                .consecutive_failures,
            2
        );
    }

    #[test]
    fn backoff_is_bounded_and_eventually_retries() {
        let now = Instant::now();
        let timing = CefTiming {
            failures_before_safe_mode: 100,
            failure_window: Duration::from_secs(3600),
            ..CefTiming::default()
        };
        let mut machine = CefMachine::new("instance-a".to_owned(), timing.clone(), true, now);
        machine.report_failure("inject failed", now);
        let mut delay = match machine.next_decision(now) {
            Decision::Wait(delay) => delay,
            other => panic!("expected backoff, got {other:?}"),
        };
        assert!(delay >= Duration::from_millis(800));
        assert!(delay <= Duration::from_secs(2));

        for _ in 0..8 {
            machine.report_failure("inject failed", now + Duration::from_secs(1));
        }
        delay = match machine.next_decision(now + Duration::from_secs(1)) {
            Decision::Wait(delay) => delay,
            other => panic!("expected backoff, got {other:?}"),
        };
        assert!(delay <= timing.retry_max);
    }

    #[test]
    fn disabled_supervisor_stays_idle() {
        let now = Instant::now();
        let mut machine =
            CefMachine::new("instance-a".to_owned(), CefTiming::default(), false, now);
        machine.on_tabs(&[tab("ctx-1")], now);
        assert!(matches!(machine.next_decision(now), Decision::Idle));
        assert_eq!(machine.status(now).state, Phase::Disabled.as_str());
    }

    #[test]
    fn only_one_injection_is_in_flight_at_a_time() {
        let now = Instant::now();
        let mut machine = machine();
        machine.on_tabs(&[tab("ctx-1")], now);
        assert!(matches!(machine.next_decision(now), Decision::Inject(_)));
        assert!(matches!(machine.next_decision(now), Decision::Wait(_)));
    }

    #[test]
    fn transient_discovery_error_does_not_tear_down_an_active_context() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("confirm");
        machine.on_discovery_error("connection refused", now);
        let status = machine.status(now);
        assert_eq!(status.state, Phase::Active.as_str());
        assert!(status.reason.is_some());
        assert_eq!(status.reason_code.as_deref(), Some("debugger_unavailable"));
    }

    #[test]
    fn discovery_timeout_has_its_own_reason_code() {
        let now = Instant::now();
        let mut machine = machine();
        machine.on_discovery_timeout("request timed out", now);
        let status = machine.status(now);
        assert_eq!(status.reason_code.as_deref(), Some("debugger_timeout"));
        assert_eq!(status.consecutive_failures, 0);
    }

    #[test]
    fn a_reachable_debugger_without_an_eligible_target_is_reported() {
        let now = Instant::now();
        let mut machine = machine();
        machine.on_tabs(&[], now);
        let status = machine.status(now);
        assert_eq!(status.state, Phase::WaitingForSteam.as_str());
        assert_eq!(status.reason_code.as_deref(), Some("no_eligible_context"));
        assert_eq!(status.consecutive_failures, 0);
    }

    #[test]
    fn target_loss_returns_to_waiting_and_clears_the_attempt() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("confirm");
        machine.on_tabs(&[], now + Duration::from_millis(1));
        let status = machine.status(now + Duration::from_millis(1));
        assert_eq!(status.state, Phase::WaitingForSteam.as_str());
        assert_eq!(status.reason_code.as_deref(), Some("context_gone"));
        assert!(status.attempt.is_none());
        assert!(status.context.is_none());
    }

    #[test]
    fn unconfirmed_injection_times_out_into_backoff() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        let after_timeout = now + CefTiming::default().confirm_timeout + Duration::from_millis(1);
        assert!(matches!(
            machine.next_decision(after_timeout),
            Decision::Wait(_)
        ));
        let status = machine.status(after_timeout);
        assert_eq!(status.state, Phase::Backoff.as_str());
        assert_eq!(status.reason_code.as_deref(), Some("confirmation_timeout"));
        assert!(matches!(
            machine.confirm(&confirmation(&attempt), after_timeout),
            Err(CefError::StaleConfirmation)
        ));
    }

    #[test]
    fn non_loopback_websocket_targets_are_not_injected() {
        let now = Instant::now();
        let mut machine = machine();
        let mut remote = tab("ctx-remote");
        remote.websocket_debugger_url = Some("ws://10.0.0.5:8080/devtools/page/1".to_owned());
        machine.on_tabs(&[remote], now);
        assert_eq!(machine.status(now).state, Phase::WaitingForSteam.as_str());
    }

    #[test]
    fn active_context_expires_without_a_heartbeat() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("confirm");
        assert_eq!(machine.status(now).state, Phase::Active.as_str());

        let stale = now + CefTiming::default().heartbeat_timeout + Duration::from_millis(1);
        assert!(matches!(machine.next_decision(stale), Decision::Discover));
        let status = machine.status(stale);
        assert_eq!(status.state, Phase::WaitingForSteam.as_str());
        assert_eq!(status.reason_code.as_deref(), Some("heartbeat_lost"));
        assert!(status.attempt.is_none());
    }

    #[test]
    fn heartbeat_keeps_an_active_context_alive() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("confirm");

        let heartbeat_at = now + Duration::from_secs(20);
        machine
            .heartbeat(&confirmation(&attempt), heartbeat_at)
            .expect("heartbeat");
        machine.next_decision(heartbeat_at + Duration::from_secs(5));
        assert_eq!(
            machine.status(heartbeat_at + Duration::from_secs(5)).state,
            Phase::Active.as_str()
        );
    }

    #[test]
    fn a_connected_but_unmounted_bundle_reports_waiting_for_qam_mount() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        let mut connected = confirmation(&attempt);
        connected.qam_ready = false;
        machine.confirm(&connected, now).expect("confirm");

        let status = machine.status(now);
        assert_eq!(status.state, Phase::Bootstrapping.as_str());
        assert_eq!(status.reason_code.as_deref(), Some("waiting_for_qam_mount"));

        machine
            .confirm(&confirmation(&attempt), now)
            .expect("mount");
        assert!(machine.status(now).reason_code.is_none());
    }

    #[test]
    fn a_failed_bootstrap_reports_a_stable_code() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .report_bootstrap(
                &report(&attempt, BootstrapOutcome::Failed, Some("React missing")),
                now,
            )
            .expect("report");

        let status = machine.status(now);
        assert_eq!(status.state, Phase::Backoff.as_str());
        assert_eq!(status.reason_code.as_deref(), Some("bootstrap_failed"));
    }

    fn report(
        attempt: &InjectionAttempt,
        outcome: BootstrapOutcome,
        reason: Option<&str>,
    ) -> BootstrapReport {
        BootstrapReport {
            instance: attempt.instance.clone(),
            context: attempt.context.clone(),
            attempt: attempt.attempt.clone(),
            outcome,
            strategy: Some("esm".to_owned()),
            reason: reason.map(str::to_owned),
        }
    }

    #[test]
    fn incompatible_runtime_is_reported_without_consuming_the_failure_budget() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);

        machine
            .report_bootstrap(
                &report(
                    &attempt,
                    BootstrapOutcome::Incompatible,
                    Some("Steam uses native ES modules"),
                ),
                now,
            )
            .expect("report");

        let status = machine.status(now);
        assert_eq!(status.state, Phase::Incompatible.as_str());
        assert_eq!(status.client.runtime, "incompatible");
        assert_eq!(
            status.client.reason.as_deref(),
            Some("Steam uses native ES modules")
        );
        assert_eq!(status.consecutive_failures, 0);
        assert_eq!(status.reason_code.as_deref(), Some("runtime_incompatible"));
        assert!(matches!(machine.next_decision(now), Decision::Wait(_)));

        // Waiting for a probe must never turn into safe mode on its own.
        let probe = now + CefTiming::default().incompatible_probe;
        assert!(matches!(machine.next_decision(probe), Decision::Discover));
        assert_eq!(machine.status(probe).state, Phase::Incompatible.as_str());
    }

    #[test]
    fn duplicate_incompatible_reports_are_idempotent() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        let first = report(&attempt, BootstrapOutcome::Incompatible, Some("no bridge"));

        machine.report_bootstrap(&first, now).expect("first");
        machine
            .report_bootstrap(&first, now + Duration::from_secs(1))
            .expect("duplicate");

        let status = machine.status(now + Duration::from_secs(1));
        assert_eq!(status.state, Phase::Incompatible.as_str());
        assert_eq!(status.consecutive_failures, 0);
    }

    #[test]
    fn late_incompatible_report_cannot_downgrade_an_active_mount() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("confirm");
        assert_eq!(machine.status(now).state, Phase::Active.as_str());

        machine
            .report_bootstrap(
                &report(&attempt, BootstrapOutcome::Incompatible, Some("late")),
                now + Duration::from_secs(1),
            )
            .expect("ignored");

        let status = machine.status(now + Duration::from_secs(1));
        assert_eq!(status.state, Phase::Active.as_str());
        assert!(status.qam_ready);
        assert_eq!(status.client.runtime, "ready");
        assert!(status.client.reason.is_none());
    }

    #[test]
    fn stale_reports_from_other_attempts_are_rejected() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        let mut stale = report(&attempt, BootstrapOutcome::Incompatible, Some("old page"));
        stale.attempt = "attempt-from-another-page".to_owned();

        assert!(matches!(
            machine.report_bootstrap(&stale, now),
            Err(CefError::StaleConfirmation)
        ));
        assert_eq!(machine.status(now).state, Phase::Bootstrapping.as_str());
    }

    #[test]
    fn a_new_context_clears_the_incompatible_diagnosis_immediately() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .report_bootstrap(
                &report(&attempt, BootstrapOutcome::Incompatible, Some("no bridge")),
                now,
            )
            .expect("report");

        machine.on_tabs(&[tab("ctx-1")], now + Duration::from_secs(1));
        assert_eq!(
            machine.status(now + Duration::from_secs(1)).state,
            Phase::Incompatible.as_str()
        );

        machine.on_tabs(&[tab("ctx-2")], now + Duration::from_secs(2));
        let status = machine.status(now + Duration::from_secs(2));
        assert_eq!(status.state, Phase::Attaching.as_str());
        assert_eq!(status.client, CefClientStatus::default());

        let fresh = match machine.next_decision(now + Duration::from_secs(2)) {
            Decision::Inject(fresh) => fresh,
            other => panic!("expected a fresh injection, got {other:?}"),
        };
        assert_ne!(fresh.attempt, attempt.attempt);
    }

    #[test]
    fn the_probe_interval_reattempts_an_incompatible_client() {
        let now = Instant::now();
        let timing = CefTiming {
            incompatible_probe: Duration::from_secs(5),
            ..CefTiming::default()
        };
        let mut machine = CefMachine::new("instance-a".to_owned(), timing, true, now);
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .report_bootstrap(
                &report(&attempt, BootstrapOutcome::Incompatible, Some("no bridge")),
                now,
            )
            .expect("report");

        let probe = now + Duration::from_secs(5);
        assert!(matches!(machine.next_decision(probe), Decision::Discover));
        machine.on_tabs(&[tab("ctx-1")], probe);
        let status = machine.status(probe);
        assert_eq!(status.state, Phase::Attaching.as_str());
        assert_eq!(status.client, CefClientStatus::default());
    }

    #[test]
    fn a_ready_report_does_not_claim_the_qam_is_mounted() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .report_bootstrap(&report(&attempt, BootstrapOutcome::Ready, None), now)
            .expect("report");

        let status = machine.status(now);
        assert_eq!(status.client.runtime, "ready");
        assert!(!status.qam_ready);
        assert_eq!(status.state, Phase::Bootstrapping.as_str());
    }

    #[test]
    fn a_failed_report_still_uses_the_failure_budget() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .report_bootstrap(
                &report(&attempt, BootstrapOutcome::Failed, Some("React missing")),
                now,
            )
            .expect("report");

        let status = machine.status(now);
        assert_eq!(status.state, Phase::Backoff.as_str());
        assert_eq!(status.consecutive_failures, 1);
        assert_eq!(status.client.reason.as_deref(), Some("React missing"));
    }

    fn qam_status(
        surface: QamSurface,
        phase: QamPhase,
        registered: bool,
        mounted: bool,
        visible: bool,
    ) -> QamStatus {
        QamStatus {
            surface,
            phase,
            registered,
            mounted,
            visible,
            reason: None,
        }
    }

    fn confirmation_with_qam(attempt: &InjectionAttempt, qam: QamStatus) -> CefConfirmation {
        CefConfirmation {
            instance: attempt.instance.clone(),
            context: attempt.context.clone(),
            attempt: attempt.attempt.clone(),
            qam_ready: qam.mounted,
            qam: Some(qam),
        }
    }

    #[test]
    fn a_prepared_patch_is_active_without_claiming_the_panel_is_mounted() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(
                &confirmation_with_qam(
                    &attempt,
                    qam_status(QamSurface::Native, QamPhase::Prepared, false, false, false),
                ),
                now,
            )
            .expect("confirm prepared");

        let status = machine.status(now + Duration::from_secs(30));
        assert_eq!(status.state, Phase::Active.as_str());
        assert_eq!(status.qam.phase, QamPhase::Prepared);
        assert!(!status.qam_ready);
        assert_eq!(status.reason_code.as_deref(), Some("waiting_for_qam_mount"));
        assert_ne!(status.state, Phase::SafeMode.as_str());
    }

    #[test]
    fn closing_the_qam_is_not_a_heartbeat_failure() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(
                &confirmation_with_qam(
                    &attempt,
                    qam_status(QamSurface::Native, QamPhase::Ready, true, true, true),
                ),
                now,
            )
            .expect("confirm");

        let heartbeat = confirmation_with_qam(
            &attempt,
            qam_status(QamSurface::Native, QamPhase::Ready, true, true, false),
        );
        machine
            .heartbeat(&heartbeat, now + Duration::from_secs(1))
            .expect("heartbeat");
        let status = machine.status(now + Duration::from_secs(1));
        assert_eq!(status.state, Phase::Active.as_str());
        assert!(!status.qam.visible);
        assert!(status.qam_ready);
    }

    #[test]
    fn legacy_qam_ready_confirmation_maps_to_a_mounted_overlay() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("legacy confirm");
        let status = machine.status(now);
        assert_eq!(status.qam.surface, QamSurface::Overlay);
        assert_eq!(status.qam.phase, QamPhase::Ready);
        assert!(status.qam.mounted);
        assert!(status.qam_ready);
    }

    #[test]
    fn active_tab_recovery_clears_transient_discovery_failure_reason() {
        let now = Instant::now();
        let mut machine = machine();
        let attempt = drive_to_bootstrapping(&mut machine, now);
        machine
            .confirm(&confirmation(&attempt), now)
            .expect("confirm active");

        let t1 = now + Duration::from_secs(1);
        machine.on_discovery_error("connection refused", t1);
        let degraded = machine.status(t1);
        assert_eq!(degraded.state, Phase::Active.as_str());
        assert_eq!(
            degraded.reason_code.as_deref(),
            Some("debugger_unavailable")
        );

        let t2 = now + Duration::from_secs(2);
        machine.on_tabs(&[tab(&attempt.context)], t2);
        let recovered = machine.status(t2);
        assert_eq!(recovered.state, Phase::Active.as_str());
        assert_eq!(recovered.reason, None);
        assert_eq!(recovered.reason_code, None);
    }
}
