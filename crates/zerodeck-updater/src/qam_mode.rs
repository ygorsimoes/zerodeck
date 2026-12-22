//! Root-owned native QAM mode.
//!
//! The mode is a deployment decision, not a page setting. It is read by the bootstrap and written
//! only by the controller; a page can request a change through the typed admin surface but cannot
//! edit the file.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zerodeck_platform::atomic_write_mode;

use crate::UpdateError;

/// Effective native QAM mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QamMode {
    /// Keep the visible overlay and do not attempt the native tab.
    Off,
    /// Try the native tab and fall back to the visible overlay.
    #[default]
    Auto,
    /// Force the native attempt for QA; structural validation still applies.
    On,
}

impl QamMode {
    /// Stable lowercase name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::On => "on",
        }
    }

    /// Parses the closed mode set.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "auto" => Some(Self::Auto),
            "on" => Some(Self::On),
            _ => None,
        }
    }
}

/// Root-owned state file for the mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QamModeStore {
    path: PathBuf,
}

impl QamModeStore {
    /// Creates a store at an explicit path.
    #[must_use]
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
        }
    }

    /// Creates the store under `<root>/state/qam-mode.json`.
    #[must_use]
    pub fn for_root(root: impl AsRef<Path>) -> Self {
        Self::new(root.as_ref().join("state/qam-mode.json"))
    }

    /// Returns the backing path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Runtime status written by the running daemon next to the mode file.
    #[must_use]
    pub fn runtime_path(&self) -> PathBuf {
        self.path.with_file_name("qam-mode-runtime.json")
    }

    /// Reads the daemon runtime snapshot, returning `None` only when it is absent.
    ///
    /// A present but unreadable or malformed snapshot is an error so the CLI can distinguish a
    /// corrupted runtime file from a daemon that is not reporting yet.
    pub fn read_runtime(&self) -> Result<Option<serde_json::Value>, UpdateError> {
        let path = self.runtime_path();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(UpdateError::Io { path, source }),
        };
        let value =
            serde_json::from_slice(&bytes).map_err(|error| UpdateError::InvalidQamRuntime {
                path: path.clone(),
                reason: error.to_string(),
            })?;
        Ok(Some(value))
    }

    /// Reads the mode, defaulting to `auto` when no file exists.
    pub fn read(&self) -> Result<(QamMode, &'static str), UpdateError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((QamMode::Auto, "default"));
            }
            Err(source) => {
                return Err(UpdateError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        let mode: QamMode = serde_json::from_slice(&bytes)?;
        Ok((mode, "state"))
    }

    /// Writes the mode atomically with root-only permissions.
    pub fn write(&self, mode: QamMode) -> Result<(), UpdateError> {
        let bytes = serde_json::to_vec_pretty(&mode)?;
        atomic_write_mode(&self.path, &bytes, 0o600)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_state_defaults_to_auto() {
        let dir = std::env::temp_dir().join(format!("zd-qam-mode-{}", uuid::Uuid::new_v4()));
        let store = QamModeStore::new(dir.join("qam-mode.json"));
        assert_eq!(store.read().expect("read"), (QamMode::Auto, "default"));
        assert!(store.read_runtime().expect("missing runtime").is_none());
    }

    #[test]
    fn malformed_runtime_is_an_error_not_a_missing_snapshot() {
        let dir = std::env::temp_dir().join(format!("zd-qam-runtime-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let store = QamModeStore::new(dir.join("qam-mode.json"));
        std::fs::write(store.runtime_path(), b"{not-json").expect("write runtime");
        let error = store.read_runtime().expect_err("malformed runtime");
        assert!(matches!(
            &error,
            UpdateError::InvalidQamRuntime { path, .. } if path == &store.runtime_path()
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mode_roundtrips_and_is_private() {
        let dir = std::env::temp_dir().join(format!("zd-qam-mode-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let store = QamModeStore::new(dir.join("qam-mode.json"));
        store.write(QamMode::Off).expect("write");
        assert_eq!(store.read().expect("read"), (QamMode::Off, "state"));
        let mode = std::fs::metadata(store.path())
            .expect("metadata")
            .permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(mode.mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
