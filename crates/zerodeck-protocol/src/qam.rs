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
