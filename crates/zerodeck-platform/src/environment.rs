//! Best-effort, read-only detection of the host OS and Steam client channel.

use std::fs;
use std::path::{Path, PathBuf};

use zerodeck_protocol::{CefMarkerState, SteamEnvironment, SteamOsRelease};

/// Canonical `os-release` locations, in the order the specification requires.
const OS_RELEASE: &str = "/etc/os-release";
const OS_RELEASE_FALLBACK: &str = "/usr/lib/os-release";
/// Marker Steam reads at startup to open its loopback CEF debugger.
const CEF_MARKER: &str = ".cef-enable-remote-debugging";

/// Parses the subset of `os-release` `ZeroDeck` reports.
///
/// Unknown keys are ignored, as the specification requires. Values keep their raw text minus a
/// matching pair of quotes; the file is data, never sourced as a shell program.
#[must_use]
pub fn parse_os_release(contents: &str) -> Option<SteamOsRelease> {
    let mut id = None;
    let mut version_id = None;
    let mut build_id = None;
    let mut variant_id = None;
    let mut release_type = None;
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unquote(value.trim());
        match key.trim() {
            "ID" => id = Some(value),
            "VERSION_ID" => version_id = Some(value),
            "BUILD_ID" => build_id = Some(value),
            "VARIANT_ID" => variant_id = Some(value),
            "RELEASE_TYPE" => release_type = Some(value),
            _ => {}
        }
    }
    Some(SteamOsRelease {
        id: id?,
        version_id,
        build_id,
        variant_id,
        release_type,
    })
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        value[1..value.len() - 1].to_owned()
    } else {
        value.to_owned()
    }
}

/// Reads `primary`, falling back to `fallback` only when the primary file is missing or unreadable.
#[must_use]
pub fn load_os_release(primary: &Path, fallback: &Path) -> Option<SteamOsRelease> {
    fs::read_to_string(primary)
        .ok()
        .and_then(|contents| parse_os_release(&contents))
        .or_else(|| {
            fs::read_to_string(fallback)
                .ok()
                .and_then(|contents| parse_os_release(&contents))
        })
}

/// Detects the host OS and Steam client state under `home`.
///
/// The result never decides whether the panel can run. The injected frontend reports the module
/// system it actually found; this data explains the host and the client channel to the user.
#[must_use]
pub fn detect_steam_environment(home: &Path) -> SteamEnvironment {
    let os = load_os_release(Path::new(OS_RELEASE), Path::new(OS_RELEASE_FALLBACK));
    let roots = steam_roots(home);
    let client_channel = roots.iter().find_map(|root| read_channel(root));
    let client_running = steam_pid_paths(home).iter().any(|path| read_live_pid(path));
    let cef_marker = read_cef_marker(&roots);
    SteamEnvironment {
        os,
        client_channel,
        client_running,
        cef_marker,
    }
}

/// Reads the remote-debugging marker without following a marker symlink.
///
/// A Steam root that exists but has no marker is `Absent`; no root at all is `Unknown`.
fn read_cef_marker(roots: &[PathBuf]) -> CefMarkerState {
    let mut root_exists = false;
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        root_exists = true;
        match fs::symlink_metadata(root.join(CEF_MARKER)) {
            Ok(metadata)
                if metadata.file_type().is_file() && !metadata.file_type().is_symlink() =>
            {
                return CefMarkerState::Present;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) | Err(_) => return CefMarkerState::Invalid,
        }
    }
    if root_exists {
        CefMarkerState::Absent
    } else {
        CefMarkerState::Unknown
    }
}

fn steam_roots(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".steam/steam"),
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
}

fn steam_pid_paths(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".steam/steam.pid"),
        home.join(".local/share/Steam/steam.pid"),
        home.join(".var/app/com.valvesoftware.Steam/.steam/steam.pid"),
    ]
}

fn read_live_pid(path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        return false;
    };
    #[cfg(target_os = "linux")]
    {
        Path::new("/proc").join(pid.to_string()).is_dir()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        true
    }
}

fn read_channel(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join("package/beta")).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return Some("unknown".to_owned());
    }
    Some(match raw {
        "public" | "stable" => "stable".to_owned(),
        "publicbeta" | "beta" => "beta".to_owned(),
        other => other.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use uuid::Uuid;

    use super::{detect_steam_environment, load_os_release, parse_os_release};
    use zerodeck_protocol::CefMarkerState;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("zerodeck-env-{label}-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_quoted_os_release_fields() {
        let release = parse_os_release(
            "# comment\nID=steamos\nVERSION_ID=\"3.9.5\"\nBUILD_ID=20261023.100\nVARIANT_ID=steamdeck\nRELEASE_TYPE=stable\n",
        )
        .expect("os-release");
        assert_eq!(release.id, "steamos");
        assert_eq!(release.version_id.as_deref(), Some("3.9.5"));
        assert_eq!(release.build_id.as_deref(), Some("20261023.100"));
        assert_eq!(release.variant_id.as_deref(), Some("steamdeck"));
        assert_eq!(release.release_type.as_deref(), Some("stable"));
    }

    #[test]
    fn ignores_os_release_without_id() {
        assert!(parse_os_release("VERSION_ID=1\n").is_none());
    }

    #[test]
    fn prefers_the_primary_os_release_and_falls_back() {
        let dir = TempDir::new("release");
        let primary = dir.0.join("os-release");
        let fallback = dir.0.join("fallback-release");
        fs::write(&primary, "ID=steamos\nVERSION_ID=3.9.5\n").expect("write primary");
        fs::write(&fallback, "ID=other\nVERSION_ID=1\n").expect("write fallback");
        assert_eq!(
            load_os_release(&primary, &fallback).expect("primary").id,
            "steamos"
        );
        fs::remove_file(&primary).expect("remove primary");
        assert_eq!(
            load_os_release(&primary, &fallback).expect("fallback").id,
            "other"
        );
    }

    #[test]
    fn detects_beta_client_and_running_pid() {
        let home = TempDir::new("beta");
        let root = home.0.join(".steam/steam");
        fs::create_dir_all(root.join("package")).expect("create package dir");
        fs::write(root.join("package/beta"), "publicbeta\n").expect("write beta");
        fs::write(
            home.0.join(".steam/steam.pid"),
            format!("{}\n", std::process::id()),
        )
        .expect("write pid");
        let environment = detect_steam_environment(&home.0);
        assert_eq!(environment.client_channel.as_deref(), Some("beta"));
        assert!(environment.client_running);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stale_pid_is_not_a_running_client() {
        let home = TempDir::new("stale-pid");
        let root = home.0.join(".steam");
        fs::create_dir_all(&root).expect("create root");
        fs::write(root.join("steam.pid"), "999999\n").expect("write pid");
        let environment = detect_steam_environment(&home.0);
        assert!(!environment.client_running);
    }

    #[test]
    fn detects_a_flatpak_client_pid() {
        let home = TempDir::new("flatpak");
        let root = home.0.join(".var/app/com.valvesoftware.Steam/.steam");
        fs::create_dir_all(&root).expect("create root");
        fs::write(root.join("steam.pid"), format!("{}\n", std::process::id())).expect("write pid");
        let environment = detect_steam_environment(&home.0);
        assert!(environment.client_running);
    }

    #[test]
    fn reports_an_empty_beta_file_as_unknown() {
        let home = TempDir::new("empty");
        let root = home.0.join(".local/share/Steam");
        fs::create_dir_all(root.join("package")).expect("create package dir");
        fs::write(root.join("package/beta"), "\n").expect("write beta");
        let environment = detect_steam_environment(&home.0);
        assert_eq!(environment.client_channel.as_deref(), Some("unknown"));
        assert!(!environment.client_running);
    }

    #[test]
    fn absent_steam_home_reports_no_client() {
        let home = TempDir::new("absent");
        let environment = detect_steam_environment(&home.0);
        assert!(environment.client_channel.is_none());
        assert!(!environment.client_running);
    }

    #[test]
    fn reports_cef_marker_presence_without_inferring_it_from_pid_state() {
        let home = TempDir::new("marker");
        let root = home.0.join(".steam/steam");
        fs::create_dir_all(&root).expect("create steam root");
        assert_eq!(
            detect_steam_environment(&home.0).cef_marker,
            CefMarkerState::Absent
        );

        fs::write(root.join(".cef-enable-remote-debugging"), "").expect("write marker");
        let environment = detect_steam_environment(&home.0);
        assert_eq!(environment.cef_marker, CefMarkerState::Present);
        assert!(!environment.client_running);
    }

    #[test]
    fn a_marker_that_is_not_a_regular_file_is_invalid() {
        let home = TempDir::new("marker-invalid");
        let root = home.0.join(".steam/steam");
        fs::create_dir_all(root.join(".cef-enable-remote-debugging")).expect("directory marker");
        assert_eq!(
            detect_steam_environment(&home.0).cef_marker,
            CefMarkerState::Invalid
        );

        fs::remove_dir(root.join(".cef-enable-remote-debugging")).expect("remove directory");
        let target = home.0.join("elsewhere");
        fs::write(&target, "").expect("target");
        std::os::unix::fs::symlink(&target, root.join(".cef-enable-remote-debugging"))
            .expect("marker link");
        assert_eq!(
            detect_steam_environment(&home.0).cef_marker,
            CefMarkerState::Invalid
        );
    }
}
