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

use crate::state::{PendingTransaction, TransactionPhase, UpdateState};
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
    pub candidate: GenerationId,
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
    pub active: Option<GenerationId>,
    pub last_confirmed: Option<GenerationId>,
    pub rollback: Option<GenerationId>,
    pub pending: Option<PublicPending>,
    pub preview: Option<PublicPreview>,
    pub quarantined: usize,
    pub updated_at: u64,
}

impl PublicStatus {
    /// Builds the snapshot from durable state.
    #[must_use]
    pub fn from_state(state: &UpdateState) -> Self {
        Self {
            schema: PUBLIC_STATUS_SCHEMA,
            controller_version: env!("CARGO_PKG_VERSION").to_owned(),
            active: state.last_confirmed.clone(),
            last_confirmed: state.last_confirmed.clone(),
            rollback: state.rollback_target.clone(),
            pending: state.pending.as_ref().map(public_pending),
            preview: state.preview.as_ref().map(public_preview),
            quarantined: state.quarantined.len(),
            updated_at: unix_now(),
        }
    }
}

fn public_pending(pending: &PendingTransaction) -> PublicPending {
    PublicPending {
        phase: phase_name(pending.phase).to_owned(),
        candidate: pending.candidate.clone(),
        previous: pending.previous.clone(),
        was_running: pending.was_running,
    }
}

fn public_preview(session: &PreviewSession) -> PublicPreview {
    PublicPreview {
        pr: session.pr,
        version: session.version.clone(),
        build_id: session.build_id.clone(),
        digest: session.digest.clone(),
        anchor: session.anchor.clone(),
        previous_preview: session.previous_preview.clone(),
        expires: session.expires,
    }
}

fn phase_name(phase: TransactionPhase) -> &'static str {
    match phase {
        TransactionPhase::Prepared => "prepared",
        TransactionPhase::Stopped => "stopped",
        TransactionPhase::Switched => "switched",
        TransactionPhase::Verifying => "verifying",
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
    let status = PublicStatus::from_state(state);
    if let Err(error) = write_status(&status, &public_path(state_path)) {
        eprintln!("zerodeckctl: warning: public status could not be written: {error}");
    }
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
    use super::{PublicStatus, read_status, root_public_path, write_status};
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
}
