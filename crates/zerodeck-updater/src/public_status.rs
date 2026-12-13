//! World-readable, redacted status for the unprivileged `zerodeck` command.
//!
//! Root-owned `state/update.json` stays private (`0600`). Every successful write also refreshes this
//! sidecar with only versions, digests, phases and channel names: no paths, URLs, tokens or journal
//! text. A read failure by the unprivileged user is therefore a missing snapshot, never a reason to
//! relax permissions on the private state.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zerodeck_platform::atomic_write_mode;
use zerodeck_protocol::update::{UpdateCheckFailure, UpdateOutcome};

use crate::state::{PendingTransaction, Selection, TransactionPhase, UpdateState};
use crate::{GenerationId, PreviewSession, UpdateError};

/// Schema of the public status sidecar.
pub const PUBLIC_STATUS_SCHEMA: u32 = 1;

/// A release identity safe to show without reading private state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicRelease {
    pub version: String,
    pub build_id: String,
    pub digest: String,
    pub channel: String,
    pub size: u64,
}

/// In-flight activation visible to the panel and the public CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicPending {
    pub phase: String,
    pub candidate: Option<GenerationId>,
    pub previous: Option<GenerationId>,
    pub was_running: bool,
}

/// Active development preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicPreview {
    pub pr: u64,
    pub version: String,
    pub build_id: String,
    pub digest: GenerationId,
    #[serde(default)]
    pub tested_sha: Option<String>,
    /// `managed` or `full`.
    #[serde(default)]
    pub scope: Option<String>,
    pub anchor: Option<GenerationId>,
    #[serde(default)]
    pub previous_preview: Option<GenerationId>,
    pub expires: u64,
}

/// Redacted snapshot readable by the desktop user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicStatus {
    pub schema: u32,
    pub controller_version: String,
    /// The reference the daemon is running, read from `<root>/current`.
    #[serde(default, alias = "active")]
    pub current: Option<GenerationId>,
    /// The last durable state confirmation.
    pub last_confirmed: Option<GenerationId>,
    pub rollback: Option<GenerationId>,
    /// Installed host version, when the state records a host identity.
    #[serde(default)]
    pub installed_version: Option<String>,
    /// Build identity of the confirmed runtime generation.
    #[serde(default)]
    pub installed_build_id: Option<String>,
    /// Confirmed runtime generation digest.
    #[serde(default)]
    pub installed_digest: Option<String>,
    /// Persisted follow channel, when the confirmed selection is not pinned or unknown.
    #[serde(default)]
    pub selected_channel: Option<String>,
    /// Whether the confirmed selection is pinned to one exact release.
    #[serde(default)]
    pub pinned: bool,
    pub pending: Option<PublicPending>,
    pub preview: Option<PublicPreview>,
    /// Result of the most recent signed update check.
    #[serde(default)]
    pub update: Option<PublicUpdate>,
    pub quarantined: usize,
    pub updated_at: u64,
}

/// Public-safe summary of the last signed update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicUpdate {
    pub checked_at: u64,
    pub channel: String,
    pub outcome: UpdateOutcome,
    pub available_version: Option<String>,
    pub available_digest: Option<String>,
    pub valid_until: Option<u64>,
    pub failure: Option<UpdateCheckFailure>,
}

impl PublicStatus {
    /// Builds the snapshot from durable state.
    #[must_use]
    pub fn from_state(state: &UpdateState) -> Self {
        Self {
            schema: PUBLIC_STATUS_SCHEMA,
            controller_version: env!("CARGO_PKG_VERSION").to_owned(),
            current: None,
            last_confirmed: state.confirmed_generation().cloned(),
            rollback: state.rollback_target.clone(),
            installed_version: None,
            installed_build_id: None,
            installed_digest: None,
            selected_channel: state.confirmed.as_ref().and_then(|confirmed| {
                match &confirmed.selection {
                    Selection::Follow(channel) => Some(channel.as_str().to_owned()),
                    _ => None,
                }
            }),
            pinned: state
                .confirmed
                .as_ref()
                .is_some_and(|confirmed| matches!(confirmed.selection, Selection::Pinned(_))),
            pending: state.pending.as_ref().map(public_pending),
            preview: state.preview.as_ref().map(public_preview),
            update: None,
            quarantined: state.quarantined.len(),
            updated_at: unix_now(),
        }
    }
}

fn public_pending(pending: &PendingTransaction) -> PublicPending {
    PublicPending {
        phase: phase_name(pending.phase).to_owned(),
        candidate: pending.runtime_candidate().cloned(),
        previous: pending.runtime_previous().cloned(),
        was_running: pending.was_running,
    }
}

fn public_preview(session: &PreviewSession) -> PublicPreview {
    PublicPreview {
        pr: session.pr,
        version: session.version.clone(),
        build_id: session.build_id.clone(),
        digest: session.digest.clone(),
        tested_sha: Some(session.tested_sha.clone()),
        scope: Some(session.scope.as_str().to_owned()),
        anchor: session
            .anchor
            .as_ref()
            .map(|anchor| anchor.generation.clone()),
        previous_preview: session.previous_preview.clone(),
        expires: session.expires,
    }
}

fn phase_name(phase: TransactionPhase) -> &'static str {
    match phase {
        TransactionPhase::Prepared => "prepared",
        TransactionPhase::Journaled => "journaled",
        TransactionPhase::Stopped => "stopped",
        TransactionPhase::Switched => "switched",
        TransactionPhase::Verifying => "verifying",
        TransactionPhase::Committing => "committing",
        TransactionPhase::Confirmed => "confirmed",
        TransactionPhase::Reverting => "reverting",
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Public sidecar path for a private `state/update.json` path.
///
/// It lives beside `state/`, not inside it: the state directory is `0700`, so a snapshot there would
/// be unreadable by the desktop user it exists for.
#[must_use]
pub fn public_path(state_path: &Path) -> PathBuf {
    state_path.parent().and_then(Path::parent).map_or_else(
        || PathBuf::from("public-status.json"),
        |root| root.join("public-status.json"),
    )
}

/// Public sidecar path under an update root.
#[must_use]
pub fn root_public_path(root: &Path) -> PathBuf {
    root.join("public-status.json")
}

/// Writes the public snapshot; called after a successful private write.
///
/// A sidecar failure must not fail the authoritative state transition, but it is reported so a
/// packaging/permission regression is visible.
pub fn write_best_effort(state_path: &Path, state: &UpdateState) {
    let mut status = PublicStatus::from_state(state);
    if let Some(root) = state_path.parent().and_then(Path::parent) {
        status.current = read_current(root);
        status.update = read_public_update(root);
        if let Some(identity) = read_installed_identity(root, state) {
            status.installed_version = Some(identity.0);
            status.installed_build_id = Some(identity.1);
            status.installed_digest = Some(identity.2);
        }
    }
    if let Err(error) = write_status(&status, &public_path(state_path)) {
        eprintln!("zerodeckctl: warning: public status could not be written: {error}");
    }
}

/// Refreshes the sidecar from the private state on disk.
///
/// A check-only run records `state/update-check.json` without a durable state transition, so it
/// calls this to keep `zerodeck status` current. A missing or unreadable state is ignored.
pub fn refresh_from_root(root: &Path) {
    let state_path = root.join("state").join("update.json");
    if let Ok(bytes) = fs::read(&state_path)
        && let Ok(state) = serde_json::from_slice::<UpdateState>(&bytes)
    {
        write_best_effort(&state_path, &state);
    }
}

/// Reads the confirmed generation's version, build id and digest.
///
/// The host transaction identity is intentionally not used here: a managed update can replace the
/// runtime generation while the controller/host bundle stays unchanged.
fn read_installed_identity(root: &Path, state: &UpdateState) -> Option<(String, String, String)> {
    let confirmed = state.confirmed.as_ref()?;
    let store = crate::GenerationStore::open_existing(root).ok()?;
    let layout = store.verify_generation(&confirmed.generation).ok()?;
    Some((
        layout.release().version().to_string(),
        layout.release().build_id().to_owned(),
        confirmed.generation.to_string(),
    ))
}

/// Reads the active reference without exposing any other private state.
fn read_current(root: &Path) -> Option<GenerationId> {
    fs::read_to_string(root.join("current"))
        .ok()
        .and_then(|raw| GenerationId::new(raw.trim()).ok())
}

/// Reads the last check's public-safe summary; a missing or stale file is simply absent.
fn read_public_update(root: &Path) -> Option<PublicUpdate> {
    let status = crate::update_check::check_store(root)
        .read_optional()
        .ok()??;
    Some(PublicUpdate {
        checked_at: status.checked_at,
        channel: status.channel,
        outcome: status.outcome,
        available_version: status
            .available
            .as_ref()
            .map(|update| update.version.clone()),
        available_digest: status
            .available
            .as_ref()
            .map(|update| update.digest.clone()),
        valid_until: status.valid_until,
        failure: status.failure,
    })
}

/// Writes the public snapshot to an explicit path.
///
/// # Errors
///
/// Fails on serialization or I/O errors.
pub fn write_status(status: &PublicStatus, path: &Path) -> Result<(), UpdateError> {
    let mut bytes = serde_json::to_vec_pretty(status)?;
    bytes.push(b'\n');
    atomic_write_mode(path, &bytes, 0o644).map_err(UpdateError::from)
}

/// Reads the public snapshot under `root`.
///
/// # Errors
///
/// Fails on I/O errors, malformed JSON or an unknown schema; a missing file is `Ok(None)`.
pub fn read_status(root: &Path) -> Result<Option<PublicStatus>, UpdateError> {
    let path = root_public_path(root);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(UpdateError::Io { path, source }),
    };
    let status: PublicStatus = serde_json::from_slice(&bytes)?;
    if status.schema != PUBLIC_STATUS_SCHEMA {
        return Err(UpdateError::UnsupportedSchema(status.schema));
    }
    Ok(Some(status))
}

#[cfg(test)]
mod tests {
    use super::{PublicStatus, read_status, root_public_path, write_best_effort, write_status};
    use crate::state::UpdateState;

    struct TempRoot(std::path::PathBuf);

    impl TempRoot {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("zerodeck-public-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(path.join("state")).expect("state dir");
            Self(path)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_missing_sidecar_is_none() {
        let root = TempRoot::new();
        assert!(read_status(&root.0).expect("read").is_none());
    }

    #[test]
    fn the_public_snapshot_is_world_readable_and_has_no_private_text() {
        let root = TempRoot::new();
        let mut state = UpdateState::new();
        state.last_result = Some("restored /home/deck/secret".to_owned());
        let status = PublicStatus::from_state(&state);
        let path = root_public_path(&root.0);
        write_status(&status, &path).expect("write");
        let raw = std::fs::read_to_string(&path).expect("read");
        assert!(!raw.contains("secret"));
        assert!(!raw.contains("/home/"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path)
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o644
            );
        }
        assert_eq!(read_status(&root.0).expect("read").expect("some"), status);
    }

    #[test]
    fn the_public_snapshot_reports_the_reference_and_the_last_check() {
        let root = TempRoot::new();
        let current = crate::GenerationId::new("a".repeat(64)).expect("id");
        std::fs::write(root.0.join("current"), format!("{current}\n")).expect("current");
        crate::update_check::record_selection(
            &root.0,
            crate::catalog::Channel::Stable,
            None,
            std::time::SystemTime::now(),
            std::time::SystemTime::now() + std::time::Duration::from_secs(3_600),
        )
        .expect("record check");
        let state = UpdateState {
            confirmed: Some(crate::ConfirmedGeneration::unknown(current.clone())),
            ..UpdateState::new()
        };
        write_best_effort(&root.0.join("state").join("update.json"), &state);

        let status = read_status(&root.0).expect("read").expect("status");
        assert_eq!(status.current, Some(current.clone()));
        assert_eq!(status.last_confirmed, Some(current));
        let update = status.update.expect("update summary");
        assert_eq!(update.channel, "stable");
        assert_eq!(
            update.outcome,
            zerodeck_protocol::update::UpdateOutcome::UpToDate
        );
        assert_eq!(update.available_version, None);
    }

    #[test]
    fn the_public_snapshot_reports_the_confirmed_generation_not_the_host() {
        let root = TempRoot::new();
        let generation = crate::GenerationId::new("a".repeat(64)).expect("generation");
        let store = crate::GenerationStore::new(&root.0).expect("store");
        let generation_root = root.0.join("generations").join(generation.to_string());
        std::fs::create_dir_all(generation_root.join("bin")).expect("bin");
        std::fs::create_dir_all(generation_root.join("python")).expect("python");
        std::fs::create_dir_all(generation_root.join("frontend")).expect("frontend");
        let binary = generation_root.join("bin/zerodeckd");
        std::fs::write(&binary, b"#!/bin/sh\n").expect("binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))
                .expect("mode");
        }
        std::fs::write(
            generation_root.join("release.json"),
            br#"{"schema":1,"build_id":"generation-build","version":"0.1.9"}"#,
        )
        .expect("release");
        drop(store);
        let mut state = UpdateState::new();
        state.set_confirmed(generation.clone(), crate::Selection::Unknown, 1);
        state.host = Some(crate::HostIdentity {
            version: semver::Version::new(0, 1, 8),
            digest: crate::GenerationId::new("b".repeat(64)).expect("host digest"),
            units_digest: "units".to_owned(),
            min_controller: semver::Version::new(0, 1, 0),
        });
        write_best_effort(&root.0.join("state").join("update.json"), &state);
        let status = read_status(&root.0).expect("read").expect("status");
        assert_eq!(status.installed_version.as_deref(), Some("0.1.9"));
        assert_eq!(
            status.installed_build_id.as_deref(),
            Some("generation-build")
        );
        assert_eq!(
            status.installed_digest.as_deref(),
            Some(generation.as_str())
        );
    }

    #[test]
    fn a_legacy_sidecar_maps_active_to_current() {
        let root = TempRoot::new();
        let generation = crate::GenerationId::new("a".repeat(64)).expect("id");
        let document = serde_json::json!({
            "schema": 1,
            "controller_version": "0.1.3",
            "active": generation,
            "last_confirmed": generation,
            "rollback": null,
            "pending": null,
            "preview": null,
            "quarantined": 0,
            "updated_at": 1,
        });
        std::fs::write(
            root_public_path(&root.0),
            serde_json::to_vec(&document).expect("json"),
        )
        .expect("sidecar");

        let status = read_status(&root.0).expect("read").expect("status");
        assert_eq!(status.current, Some(generation.clone()));
        assert_eq!(status.last_confirmed, Some(generation));
    }

    #[test]
    fn a_check_only_run_can_refresh_the_public_summary() {
        let root = TempRoot::new();
        crate::update_check::record_selection(
            &root.0,
            crate::catalog::Channel::Stable,
            None,
            std::time::SystemTime::now(),
            std::time::SystemTime::now() + std::time::Duration::from_secs(3_600),
        )
        .expect("record check");
        let state = UpdateState::new();
        std::fs::write(
            root.0.join("state").join("update.json"),
            serde_json::to_vec(&state).expect("state"),
        )
        .expect("state file");

        super::refresh_from_root(&root.0);

        let status = read_status(&root.0).expect("read").expect("status");
        assert_eq!(status.update.expect("summary").channel, "stable");
    }
}
