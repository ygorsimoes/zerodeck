//! Read-only description of the `SteamOS` image and the Steam client observed on the host.

use serde::{Deserialize, Serialize};

/// `SteamOS` release data read from `os-release`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamOsRelease {
    /// `ID` from `os-release` (`steamos` on a stock Deck).
    pub id: String,
    /// `VERSION_ID`, for example `3.9.5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    /// `BUILD_ID`, for example `20261023.100`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_id: Option<String>,
    /// `VARIANT_ID`; `steamdeck` on a Deck image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<String>,
    /// `RELEASE_TYPE` when the image declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_type: Option<String>,
}

/// Host environment relevant to Steam integration.
///
/// The operating system and the Steam client move independently: a stable OS can run a beta client,
/// and a preview OS can run a stable client. The loader reports both instead of inferring one from
/// the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamEnvironment {
    /// `SteamOS` (or the host distribution) release, when readable.
    pub os: Option<SteamOsRelease>,
    /// Steam client channel read from its beta file (`stable`, `beta` or a raw value).
    pub client_channel: Option<String>,
    /// Whether a Steam client PID file is present.
    pub client_running: bool,
}

impl SteamEnvironment {
    /// Compact human-readable summary used by `doctor`.
    #[must_use]
    pub fn summary(&self) -> String {
        let os = self.os.as_ref().map_or_else(
            || "system unknown".to_owned(),
            |release| {
                let name = if release.id == "steamos" {
                    "SteamOS".to_owned()
                } else {
                    release.id.clone()
                };
                match (&release.version_id, &release.build_id) {
                    (Some(version), Some(build)) => format!("{name} {version} ({build})"),
                    (Some(version), None) => format!("{name} {version}"),
                    (None, Some(build)) => format!("{name} build {build}"),
                    (None, None) => name,
                }
            },
        );
        let client = match (&self.client_channel, self.client_running) {
            (Some(channel), true) => format!("Steam client {channel} (running)"),
            (Some(channel), false) => format!("Steam client {channel} (not running)"),
            (None, true) => "Steam client (channel unknown, running)".to_owned(),
            (None, false) => "Steam client not detected".to_owned(),
        };
        format!("{os}; {client}")
    }
}
