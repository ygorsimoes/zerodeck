//! Steam CEF supervision status wire contracts consumed by `/cef/status` and the QAM.

use serde::{Deserialize, Serialize};

use crate::environment::SteamEnvironment;
use crate::qam::QamStatus;

/// Bounded, machine-readable failure kept for diagnosis and persisted across a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct CefFailure {
    /// Stable reason code for the failure (`bootstrap_failed`, `attach_failed`, ...).
    pub code: String,
    /// Sanitized, bounded explanation.
    #[serde(default)]
    pub reason: Option<String>,
    /// Failures inside the rolling window when this one was recorded.
    pub count: usize,
    /// Unix timestamp, for operator context only.
    pub at: u64,
}

/// Runtime capability reported by the injected page bootstrap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct CefClientStatus {
    /// `unknown`, `ready` or `incompatible`.
    pub runtime: String,
    /// Bootstrap strategy: `globals`, `webpack`, `esm` or `unknown`.
    #[serde(default)]
    pub strategy: Option<String>,
    /// Bounded explanation when the runtime cannot start the loader.
    #[serde(default)]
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

/// Public snapshot of the Steam integration, independent from daemon health.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct CefStatus {
    /// Machine phase: `waiting_for_steam`, `attaching`, `bootstrapping`, `active`, `incompatible`,
    /// `backoff`, `safe_mode`, or `disabled`.
    pub state: String,
    /// Most recent reason for the current phase, when one exists.
    #[serde(default)]
    pub reason: Option<String>,
    /// Stable machine-readable category for `reason`, so clients never parse the message.
    #[serde(default)]
    pub reason_code: Option<String>,
    /// Identifier of the injection attempt the frontend must confirm, when one is outstanding.
    #[serde(default)]
    pub attempt: Option<String>,
    /// CEF target id of the current attempt.
    #[serde(default)]
    pub context: Option<String>,
    /// Whether the injected frontend confirmed that the Quick Access Menu is mounted.
    pub qam_ready: bool,
    /// Structured lifecycle reported by the injected frontend.
    #[serde(default)]
    pub qam: QamStatus,
    /// Failures still inside the rolling failure window.
    pub consecutive_failures: usize,
    /// Milliseconds until the next automatic attempt while in `backoff`.
    #[serde(default)]
    pub retry_in_ms: Option<u64>,
    /// What the injected bootstrap reported about the page runtime.
    #[serde(default)]
    pub client: CefClientStatus,
    /// Structured last failure, preserved separately from the `safe_mode` reason text.
    #[serde(default)]
    pub last_failure: Option<CefFailure>,
}

/// Complete reply of `GET /cef/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct CefStatusReply {
    /// Supervisor snapshot.
    #[serde(flatten)]
    pub status: CefStatus,
    /// Host OS and Steam client environment, when detection completed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<SteamEnvironment>,
}
