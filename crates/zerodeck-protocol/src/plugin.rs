//! Plugin inventory and health wire contracts consumed by the QAM and plugin loader.

use serde::{Deserialize, Serialize};

use crate::manifest::PluginLoadType;

/// Worker lifecycle state exposed on the wire exactly as the debug representation used before it
/// became a typed protocol enum (`Stopped`, `Starting`, `Running`, `BackingOff`, `Failed`,
/// `Stopping`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "PascalCase")]
pub enum PluginState {
    /// No worker is running, including static inventory listings without a live manager.
    #[default]
    Stopped,
    /// The worker is starting and has not confirmed readiness yet.
    Starting,
    /// The worker confirmed readiness and accepts calls.
    Running,
    /// The supervisor waits before retrying a failed worker.
    BackingOff,
    /// The worker failed or was refused by launch policy and will not be restarted.
    Failed,
    /// The supervisor is stopping the worker.
    Stopping,
}

/// One plugin entry returned by `loader/get_plugins` and `loader/plugins_changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct PluginSummary {
    /// Manifest name.
    pub name: String,
    /// Optional package version.
    #[serde(default)]
    pub version: Option<String>,
    /// Frontend bundle loading mode (0 legacy IIFE, 1 ES module v1).
    pub load_type: PluginLoadType,
    /// Whether the plugin is disabled in `loader.json` (the persisted user preference).
    #[serde(default)]
    pub disabled: bool,
    /// Effective permission to load this plugin's frontend/backend code now. False in safe mode
    /// even when `disabled` is false; safe mode never changes the persisted preference.
    #[serde(default)]
    pub loadable: bool,
    /// Whether the plugin has no backend worker.
    #[serde(default)]
    pub passive: bool,
    /// Current worker state. A missing state defaults to `Stopped`, never `Running`.
    #[serde(default)]
    pub state: PluginState,
    /// Why a worker failed or was refused by launch policy.
    #[serde(default)]
    pub failure_reason: Option<String>,
    /// Installed artifact identity used to bust frontend caches.
    #[serde(default)]
    pub revision: Option<String>,
}

/// One plugin entry returned by `zerodeck/health`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct PluginHealthEntry {
    /// Manifest name.
    pub name: String,
    /// Current worker state.
    pub state: PluginState,
    /// Supervised worker process id, when one is running.
    #[serde(default)]
    pub pid: Option<u32>,
    /// Resident set size in bytes, when observable.
    #[serde(default)]
    pub rss_bytes: Option<u64>,
    /// Cumulative CPU time in seconds, when observable.
    #[serde(default)]
    pub cpu_seconds: Option<f64>,
}
