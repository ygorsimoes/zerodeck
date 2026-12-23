//! Shared QAM lifecycle wire contract.
//!
//! `qam_ready` remains a compatibility boolean; this structure explains why it is true or false and
//! separates startup from normal QAM visibility changes.

use serde::{Deserialize, Serialize};

/// Which surface currently owns the panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QamSurface {
    /// No surface is mounted.
    #[default]
    None,
    /// The panel is registered inside Steam's Quick Access Menu.
    Native,
    /// The panel is mounted as a page overlay.
    Overlay,
}

/// Startup lifecycle of the QAM integration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QamPhase {
    /// The integration is waiting for Steam or a renderer.
    #[default]
    Waiting,
    /// A patch or mount is prepared but the tab has not been observed.
    Prepared,
    /// The tab is registered and the integration is healthy.
    Ready,
    /// A fallback surface is operational.
    Degraded,
    /// No usable surface exists.
    Failed,
}

/// Structured readiness reported by the injected frontend.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct QamStatus {
    /// Active surface.
    #[serde(default)]
    pub surface: QamSurface,
    /// Lifecycle phase.
    #[serde(default)]
    pub phase: QamPhase,
    /// The tab was observed in Steam's tab list.
    #[serde(default)]
    pub registered: bool,
    /// The panel React tree committed.
    #[serde(default)]
    pub mounted: bool,
    /// The QAM is currently visible to the user.
    #[serde(default)]
    pub visible: bool,
    /// Sanitized reason for the current phase.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Runtime status persisted by the daemon for `zerodeck qam status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QamRuntimeStatus {
    /// Schema version of the runtime snapshot.
    pub schema: u32,
    /// PID of the daemon that wrote the snapshot.
    pub pid: u32,
    /// Ephemeral instance id of the reporting daemon.
    pub daemon_instance: String,
    /// Unix timestamp of the last status change.
    pub updated_at: u64,
    /// Mode confirmed on the active page, when one is confirmed.
    #[serde(default)]
    pub mode: Option<String>,
    /// Mode currently requested by the configured source.
    pub desired: String,
    /// True while the desired mode is not confirmed on an active page.
    pub pending: bool,
    /// Effective surface reported by the active page.
    pub surface: String,
    /// Lifecycle phase reported by the active page.
    pub phase: String,
    /// CEF machine state (`waiting_for_steam`, `bootstrapping`, `active`, ...).
    pub state: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_waiting_with_no_surface() {
        let status = QamStatus::default();
        assert_eq!(status.surface, QamSurface::None);
        assert_eq!(status.phase, QamPhase::Waiting);
        assert!(!status.registered);
        assert!(!status.mounted);
        assert!(!status.visible);
    }

    #[test]
    fn status_roundtrips_without_free_text() {
        let status = QamStatus {
            surface: QamSurface::Native,
            phase: QamPhase::Ready,
            registered: true,
            mounted: true,
            visible: false,
            reason: Some("qam closed".to_owned()),
        };
        let raw = serde_json::to_string(&status).expect("serialize");
        let decoded: QamStatus = serde_json::from_str(&raw).expect("deserialize");
        assert_eq!(decoded, status);
    }
}
