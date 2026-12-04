//! Explicit, reversible provisioning of Steam's CEF remote-debugging marker.
//!
//! The marker is a user-owned file. Root never writes it, the installer never changes Steam
//! settings silently, and uninstall only removes a marker this tool recorded creating.

use std::fs;
use std::io::Write as _;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use zerodeck_platform::atomic_write_mode;

use crate::UpdateError;

/// Steam's opt-in remote-debugging marker file name.
pub const CEF_MARKER: &str = ".cef-enable-remote-debugging";
/// Loopback CDP endpoint Steam opens when the marker is active.
const DEBUGGER: &str = "127.0.0.1:8080";
const PROVENANCE_SCHEMA: u32 = 1;
const PROVENANCE_FILE: &str = "steam-integration.json";

/// What the installer can tell about Steam before a privileged step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteamPrerequisite {
    /// Something already answers on the loopback debugger port.
    DebuggerReachable,
    /// A marker already exists (`ZeroDeck` may or may not have created it).
    MarkerPresent,
    /// The marker path exists but is not a regular file, so it cannot be trusted or replaced.
    MarkerInvalid,
    /// Steam is running and its marker is absent.
    MarkerAbsent,
    /// Steam is not running and its marker is absent.
    SteamNotRunning,
    /// More than one Steam root exists, so a write target would be a guess.
    Ambiguous,
    /// No Steam root could be identified.
    Unknown,
}

impl SteamPrerequisite {
    /// Stable machine-readable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DebuggerReachable => "debugger_reachable",
            Self::MarkerPresent => "marker_present",
            Self::MarkerInvalid => "marker_invalid",
            Self::MarkerAbsent => "marker_absent",
            Self::SteamNotRunning => "steam_not_running",
            Self::Ambiguous => "ambiguous",
            Self::Unknown => "unknown",
        }
    }

    /// Whether creating a marker is a sensible next action.
    #[must_use]
    pub fn can_enable(self) -> bool {
        matches!(self, Self::MarkerAbsent | Self::SteamNotRunning)
    }
}

/// Durable record of a marker this tool created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkerProvenance {
    /// Schema of this record.
    pub schema: u32,
    /// Absolute marker path that was created.
    pub path: PathBuf,
    /// Unix seconds when it was created.
    pub created_at: u64,
    /// Writer identity; currently always `zerodeck`.
    pub created_by: String,
}

/// Result of a requested marker change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkerChange {
    /// The marker was already in place.
    Unchanged,
    /// A new marker was created and recorded.
    Created(MarkerProvenance),
    /// A marker recorded as `ZeroDeck`'s own was removed.
    Removed,
    /// A pre-existing or shared marker was retained.
    Retained(String),
}

/// Existing native Steam roots for `home`, deduplicated after resolving symlinks.
///
/// A stock deck commonly has `~/.steam/steam` as a symlink into `~/.local/share/Steam`. Treating
/// both names as two clients would make every install ambiguous, so the canonical root is the
/// identity.
#[must_use]
pub fn steam_roots(home: &Path) -> Vec<PathBuf> {
    let mut seen = std::collections::BTreeSet::new();
    [
        home.join(".steam/steam"),
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
    .into_iter()
    .filter(|root| root.is_dir())
    .filter_map(|root| fs::canonicalize(root).ok())
    .filter(|root| seen.insert(root.clone()))
    .collect()
}

/// Inspects the marker and debugger without changing anything.
#[must_use]
pub fn inspect_steam_prerequisite(home: &Path) -> SteamPrerequisite {
    inspect_with_debugger(home, probe_debugger())
}

fn inspect_with_debugger(home: &Path, debugger_reachable: bool) -> SteamPrerequisite {
    let roots = steam_roots(home);
    if roots.len() > 1 {
        return SteamPrerequisite::Ambiguous;
    }
    let Some(root) = roots.first() else {
        return SteamPrerequisite::Unknown;
    };
    if debugger_reachable {
        return SteamPrerequisite::DebuggerReachable;
    }
    match fs::symlink_metadata(root.join(CEF_MARKER)) {
        Ok(metadata) if metadata.file_type().is_file() && !metadata.file_type().is_symlink() => {
            return SteamPrerequisite::MarkerPresent;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Ok(_) | Err(_) => return SteamPrerequisite::MarkerInvalid,
    }
    if steam_running(home) {
        SteamPrerequisite::MarkerAbsent
    } else {
        SteamPrerequisite::SteamNotRunning
    }
}

fn probe_debugger() -> bool {
    let Ok(mut addresses) = DEBUGGER.to_socket_addrs() else {
        return false;
    };
    addresses
        .any(|address| TcpStream::connect_timeout(&address, Duration::from_millis(250)).is_ok())
}

fn steam_running(home: &Path) -> bool {
    let pids = [
        home.join(".steam/steam.pid"),
        home.join(".local/share/Steam/steam.pid"),
        home.join(".var/app/com.valvesoftware.Steam/.steam/steam.pid"),
    ];
    pids.iter().any(|path| {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| raw.trim().parse::<u32>().ok())
            .is_some_and(|pid| Path::new("/proc").join(pid.to_string()).is_dir())
    })
}

/// Creates the marker for `home` after an explicit user decision.
///
/// Fails closed on an ambiguous root, a symlinked target, a foreign owner or an unsafe parent.
pub fn enable_marker(home: &Path) -> Result<MarkerChange, UpdateError> {
    enable_marker_with_probe(home, probe_debugger())
}

fn enable_marker_with_probe(
    home: &Path,
    debugger_reachable: bool,
) -> Result<MarkerChange, UpdateError> {
    let roots = steam_roots(home);
    if roots.len() > 1 {
        return Err(integration_error(
            "more than one Steam root was found; refusing to guess where to enable CEF debugging",
        ));
    }
    let Some(root) = roots.first() else {
        return Err(integration_error(
            "no native Steam root was found; start Steam once, then retry",
        ));
    };
    let canonical_home = fs::canonicalize(home).map_err(|source| UpdateError::Io {
        path: home.to_path_buf(),
        source,
    })?;
    if !root.starts_with(&canonical_home) {
        return Err(integration_error(
            "the detected Steam root resolves outside the user's home; refusing to write",
        ));
    }
    if debugger_reachable {
        return Ok(MarkerChange::Unchanged);
    }
    let marker = root.join(CEF_MARKER);
    match fs::symlink_metadata(&marker) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
                return Err(integration_error(
                    "the CEF marker exists but is not a regular file; refusing to replace it",
                ));
            }
            return Ok(MarkerChange::Unchanged);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(UpdateError::Io {
                path: marker,
                source,
            });
        }
    }

    let provenance = MarkerProvenance {
        schema: PROVENANCE_SCHEMA,
        path: marker.clone(),
        created_at: unix_now()?,
        created_by: "zerodeck".to_owned(),
    };
    // Record intent before the write so an interrupted install never leaves an unattributed file.
    write_provenance(home, &provenance)?;
    let created = create_empty_marker(&marker);
    if let Err(error) = created {
        remove_provenance_if_matches(home, &provenance);
        return Err(error);
    }
    Ok(MarkerChange::Created(provenance))
}

/// Removes the marker only when a valid provenance record says `ZeroDeck` created it and the file is
/// still the empty, user-owned marker at the recorded path.
pub fn disable_marker(home: &Path) -> Result<MarkerChange, UpdateError> {
    let path = provenance_path(home);
    let raw = match fs::read(&path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerChange::Retained(
                "no ZeroDeck marker ownership record exists".to_owned(),
            ));
        }
        Err(source) => return Err(UpdateError::Io { path, source }),
    };
    let provenance: MarkerProvenance = serde_json::from_slice(&raw)?;
    if provenance.schema != PROVENANCE_SCHEMA || provenance.created_by != "zerodeck" {
        return Ok(MarkerChange::Retained(
            "the marker ownership record is not recognized".to_owned(),
        ));
    }
    let canonical_home = fs::canonicalize(home).map_err(|source| UpdateError::Io {
        path: home.to_path_buf(),
        source,
    })?;
    if !provenance.path.starts_with(&canonical_home) {
        return Ok(MarkerChange::Retained(
            "the marker ownership record points outside the user's home".to_owned(),
        ));
    }
    let expected = steam_roots(home).first().map(|root| root.join(CEF_MARKER));
    if expected.as_ref() != Some(&provenance.path) {
        return Ok(MarkerChange::Retained(
            "the marker path no longer matches the detected Steam root".to_owned(),
        ));
    }
    let metadata = match fs::symlink_metadata(&provenance.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let _ = fs::remove_file(&path);
            return Ok(MarkerChange::Removed);
        }
        Err(source) => {
            return Err(UpdateError::Io {
                path: provenance.path,
                source,
            });
        }
    };
    if !metadata.file_type().is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() != 0
        || metadata.uid() != current_uid()
    {
        return Ok(MarkerChange::Retained(
            "the marker changed after ZeroDeck created it; leaving it in place".to_owned(),
        ));
    }
    fs::remove_file(&provenance.path).map_err(|source| UpdateError::Io {
        path: provenance.path.clone(),
        source,
    })?;
    let _ = fs::remove_file(&path);
    Ok(MarkerChange::Removed)
}

fn create_empty_marker(path: &Path) -> Result<(), UpdateError> {
    let parent = path
        .parent()
        .ok_or_else(|| integration_error("the CEF marker path has no parent directory"))?;
    let parent_meta = fs::symlink_metadata(parent).map_err(|source| UpdateError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    if !parent_meta.is_dir() || parent_meta.file_type().is_symlink() {
        return Err(integration_error(
            "the Steam root is not a plain directory; refusing to write the CEF marker",
        ));
    }
    let descriptor = rustix::fs::open(
        path,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )
    .map_err(|source| {
        let source = std::io::Error::from(source);
        if source.kind() == std::io::ErrorKind::AlreadyExists {
            integration_error("the CEF marker appeared while enabling it; not replacing it")
        } else {
            UpdateError::Io {
                path: path.to_path_buf(),
                source,
            }
        }
    })?;
    let mut file = std::fs::File::from(descriptor);
    file.flush().map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    file.sync_all().map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn provenance_path(home: &Path) -> PathBuf {
    home.join(".local/state/zerodeck").join(PROVENANCE_FILE)
}

fn write_provenance(home: &Path, provenance: &MarkerProvenance) -> Result<(), UpdateError> {
    let directory = ensure_user_state_dir(home)?;
    let document = serde_json::to_vec_pretty(provenance)?;
    atomic_write_mode(&directory.join(PROVENANCE_FILE), &document, 0o600).map_err(UpdateError::from)
}

/// Creates the user's private state directory without following a symlink.
fn ensure_user_state_dir(home: &Path) -> Result<PathBuf, UpdateError> {
    let local = home.join(".local");
    let state = local.join("state");
    for directory in [&local, &state] {
        match fs::symlink_metadata(directory) {
            Ok(metadata)
                if metadata.is_dir()
                    && !metadata.file_type().is_symlink()
                    && metadata.uid() == current_uid() => {}
            Ok(_) => {
                return Err(integration_error(format!(
                    "{} is not a user-owned directory; refusing to write Steam provenance",
                    directory.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(directory).map_err(|source| UpdateError::Io {
                    path: directory.clone(),
                    source,
                })?;
            }
            Err(source) => {
                return Err(UpdateError::Io {
                    path: directory.clone(),
                    source,
                });
            }
        }
    }
    let directory = state.join("zerodeck");
    match fs::symlink_metadata(&directory) {
        Ok(metadata)
            if metadata.is_dir()
                && !metadata.file_type().is_symlink()
                && metadata.uid() == current_uid() => {}
        Ok(_) => {
            return Err(integration_error(format!(
                "{} is not a user-owned directory; refusing to write Steam provenance",
                directory.display()
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&directory).map_err(|source| UpdateError::Io {
                path: directory.clone(),
                source,
            })?;
        }
        Err(source) => {
            return Err(UpdateError::Io {
                path: directory.clone(),
                source,
            });
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).map_err(|source| {
            UpdateError::Io {
                path: directory.clone(),
                source,
            }
        })?;
    }
    Ok(directory)
}

fn remove_provenance_if_matches(home: &Path, expected: &MarkerProvenance) {
    let path = provenance_path(home);
    let matches = fs::read(&path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<MarkerProvenance>(&raw).ok())
        .is_some_and(|found| &found == expected);
    if matches {
        let _ = fs::remove_file(path);
    }
}

fn unix_now() -> Result<u64, UpdateError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| integration_error("the system clock predates the Unix epoch"))
}

fn current_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

fn integration_error(message: impl Into<String>) -> UpdateError {
    UpdateError::SteamIntegration(message.into())
}

#[cfg(test)]
mod tests {
    use super::{
        CEF_MARKER, MarkerChange, SteamPrerequisite, disable_marker, enable_marker_with_probe,
        inspect_with_debugger,
    };
    use std::fs;
    use std::path::PathBuf;

    struct TempHome(PathBuf);

    impl TempHome {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-steam-{label}-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("temp home");
            Self(path)
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn native_root(home: &TempHome) -> PathBuf {
        let root = home.0.join(".steam/steam");
        fs::create_dir_all(&root).expect("steam root");
        root
    }

    #[test]
    fn no_steam_root_is_unknown() {
        let home = TempHome::new("unknown");
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::Unknown
        );
    }

    #[test]
    fn a_marker_is_reported_as_present_even_when_steam_is_stopped() {
        let home = TempHome::new("present");
        let root = native_root(&home);
        fs::write(root.join(CEF_MARKER), "").expect("marker");
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::MarkerPresent
        );
    }

    #[test]
    fn a_directory_at_the_marker_path_is_not_reported_present() {
        let home = TempHome::new("marker-dir");
        let root = native_root(&home);
        fs::create_dir_all(root.join(CEF_MARKER)).expect("directory marker");
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::MarkerInvalid
        );
    }

    #[test]
    fn a_symlinked_marker_is_not_reported_present() {
        let home = TempHome::new("marker-link");
        let root = native_root(&home);
        let target = home.0.join("elsewhere");
        fs::write(&target, "").expect("target");
        std::os::unix::fs::symlink(&target, root.join(CEF_MARKER)).expect("marker link");
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::MarkerInvalid
        );
    }

    #[test]
    fn a_missing_marker_without_a_running_client_is_not_confused_with_a_refusal() {
        let home = TempHome::new("stopped");
        native_root(&home);
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::SteamNotRunning
        );
    }

    #[test]
    fn a_reachable_debugger_takes_precedence_over_marker_state() {
        let home = TempHome::new("reachable");
        native_root(&home);
        assert_eq!(
            inspect_with_debugger(&home.0, true),
            SteamPrerequisite::DebuggerReachable
        );
    }

    #[test]
    fn a_symlinked_steam_root_is_one_client_and_can_be_enabled() {
        let home = TempHome::new("symlink-root");
        let real = home.0.join(".local/share/Steam");
        fs::create_dir_all(&real).expect("real root");
        fs::create_dir_all(home.0.join(".steam")).expect("steam parent");
        std::os::unix::fs::symlink(&real, home.0.join(".steam/steam")).expect("root link");

        let change =
            enable_marker_with_probe(&home.0, false).expect("enable through a symlinked root");
        assert!(matches!(change, MarkerChange::Created(_)));
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::MarkerPresent
        );
        assert!(real.join(CEF_MARKER).is_file());
        assert!(matches!(
            disable_marker(&home.0).expect("disable"),
            MarkerChange::Removed
        ));
    }

    #[test]
    fn multiple_steam_roots_are_ambiguous() {
        let home = TempHome::new("ambiguous");
        native_root(&home);
        fs::create_dir_all(home.0.join(".local/share/Steam")).expect("second root");
        assert_eq!(
            inspect_with_debugger(&home.0, false),
            SteamPrerequisite::Ambiguous
        );
        assert!(enable_marker_with_probe(&home.0, false).is_err());
    }

    #[test]
    fn enables_and_removes_only_its_own_empty_marker() {
        let home = TempHome::new("enable");
        let root = native_root(&home);
        let change = enable_marker_with_probe(&home.0, false).expect("enable");
        assert!(matches!(change, MarkerChange::Created(_)));
        let marker = root.join(CEF_MARKER);
        assert!(marker.is_file());
        assert_eq!(fs::metadata(&marker).expect("marker metadata").len(), 0);

        assert!(matches!(
            enable_marker_with_probe(&home.0, false).expect("idempotent"),
            MarkerChange::Unchanged
        ));
        assert!(matches!(
            disable_marker(&home.0).expect("disable"),
            MarkerChange::Removed
        ));
        assert!(!marker.exists());
    }

    #[test]
    fn refuses_to_remove_a_marker_that_is_no_longer_empty() {
        let home = TempHome::new("changed");
        let root = native_root(&home);
        enable_marker_with_probe(&home.0, false).expect("enable");
        fs::write(root.join(CEF_MARKER), "user content").expect("modify marker");
        assert!(matches!(
            disable_marker(&home.0).expect("disable"),
            MarkerChange::Retained(_)
        ));
        assert!(root.join(CEF_MARKER).exists());
    }

    #[test]
    fn refuses_to_follow_a_symlinked_marker() {
        let home = TempHome::new("symlink");
        let root = native_root(&home);
        let target = home.0.join("elsewhere");
        fs::write(&target, "").expect("target");
        std::os::unix::fs::symlink(&target, root.join(CEF_MARKER)).expect("symlink");
        assert!(enable_marker_with_probe(&home.0, false).is_err());
        assert!(target.exists());
    }

    #[test]
    fn a_preexisting_marker_has_no_provenance_and_is_retained() {
        let home = TempHome::new("preexisting");
        let root = native_root(&home);
        fs::write(root.join(CEF_MARKER), "").expect("marker");
        assert!(matches!(
            disable_marker(&home.0).expect("disable"),
            MarkerChange::Retained(_)
        ));
        assert!(root.join(CEF_MARKER).exists());
    }
}
