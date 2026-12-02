//! Persisted result of the last signed update check.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use zerodeck_protocol::update::{
    AvailableUpdate, UPDATE_STATUS_SCHEMA, UpdateCheckFailure, UpdateOutcome, UpdateStatus,
};

use crate::UpdateError;
use crate::catalog::{AuthorizedRelease, Channel};
use crate::schema::{Schema, SchemaFile};

const STATE_DIR: &str = "state";
const UPDATE_CHECK_FILE: &str = "update-check.json";

/// Atomic JSON store for the last update check.
pub type UpdateCheckStore = SchemaFile<UpdateStatus>;

impl Schema for UpdateStatus {
    const SCHEMA: u32 = UPDATE_STATUS_SCHEMA;

    fn schema(&self) -> u32 {
        self.schema
    }
}

/// Opens the snapshot under `<root>/state/update-check.json`.
#[must_use]
pub fn check_store(root: &Path) -> UpdateCheckStore {
    SchemaFile::new(root.join(STATE_DIR).join(UPDATE_CHECK_FILE))
}

/// Records a successful signed catalog verification.
///
/// # Errors
///
/// Fails when the system clock predates the Unix epoch or the snapshot cannot be written.
pub fn record_selection(
    root: &Path,
    channel: Channel,
    candidate: Option<&AuthorizedRelease>,
    verified_at: SystemTime,
    expires_at: SystemTime,
) -> Result<(), UpdateError> {
    let status = UpdateStatus {
        schema: UPDATE_STATUS_SCHEMA,
        checked_at: unix_seconds(verified_at)?,
        channel: channel.as_str().to_owned(),
        outcome: if candidate.is_some() {
            UpdateOutcome::Available
        } else {
            UpdateOutcome::UpToDate
        },
        available: candidate.map(|release| AvailableUpdate {
            version: release.version.to_string(),
            digest: release.digest.to_string(),
            channel: release.channel.as_str().to_owned(),
        }),
        valid_until: Some(unix_seconds(expires_at)?),
        failure: None,
    };
    check_store(root).write(&status)
}

/// Records a failed check with only a coarse code, never the error text.
///
/// # Errors
///
/// Fails when the system clock predates the Unix epoch or the snapshot cannot be written.
pub fn record_failure(
    root: &Path,
    channel: Channel,
    error: &UpdateError,
) -> Result<(), UpdateError> {
    let status = UpdateStatus {
        schema: UPDATE_STATUS_SCHEMA,
        checked_at: unix_seconds(SystemTime::now())?,
        channel: channel.as_str().to_owned(),
        outcome: UpdateOutcome::Failed,
        available: None,
        valid_until: None,
        failure: Some(failure_code(error)),
    };
    check_store(root).write(&status)
}

/// Records a successful check, reporting a local write problem without failing the command.
pub fn record_selection_best_effort(
    root: &Path,
    channel: Channel,
    candidate: Option<&AuthorizedRelease>,
    verified_at: SystemTime,
    expires_at: SystemTime,
) {
    if let Err(error) = record_selection(root, channel, candidate, verified_at, expires_at) {
        eprintln!(
            "zerodeckctl: warning: the update check succeeded but could not be recorded for the \
             panel: {error}"
        );
    }
}

/// Records a failed check when the failure says something about the catalog.
///
/// Local problems — a held maintenance lock, an unwritable root, an unsafe path or a bad command
/// line — leave the previous snapshot intact instead of overwriting it with a misleading failure.
pub fn record_failure_best_effort(root: &Path, channel: Channel, error: &UpdateError) {
    if !is_recordable_failure(error) {
        return;
    }
    if let Err(write_error) = record_failure(root, channel, error) {
        eprintln!(
            "zerodeckctl: warning: the failed update check could not be recorded for the panel: \
             {write_error}"
        );
    }
}

/// Whether `error` is a catalog/network/verification failure worth persisting.
#[must_use]
pub fn is_recordable_failure(error: &UpdateError) -> bool {
    matches!(
        failure_code(error),
        UpdateCheckFailure::Unreachable
            | UpdateCheckFailure::Rejected
            | UpdateCheckFailure::Expired
    )
}

/// Maps an update failure to a public code that cannot leak a path or a URL.
#[must_use]
pub fn failure_code(error: &UpdateError) -> UpdateCheckFailure {
    match error {
        UpdateError::ChannelFetch { .. }
        | UpdateError::Download { .. }
        | UpdateError::DownloadStatus { .. }
        | UpdateError::DownloadIdle { .. } => UpdateCheckFailure::Unreachable,
        UpdateError::ChannelSignature(_)
        | UpdateError::InvalidTrustedKeys(_)
        | UpdateError::ChannelInvalid(_)
        | UpdateError::ChannelRollback { .. }
        | UpdateError::InvalidLoaderTarget { .. }
        | UpdateError::InvalidBaseUrl { .. }
        | UpdateError::VersionConflict { .. } => UpdateCheckFailure::Rejected,
        UpdateError::AuthorizationExpired { .. }
        | UpdateError::CatalogNotVerified
        | UpdateError::StaleCatalog
        | UpdateError::ClockRollback { .. } => UpdateCheckFailure::Expired,
        _ => UpdateCheckFailure::Invalid,
    }
}

fn unix_seconds(time: SystemTime) -> Result<u64, UpdateError> {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|_| UpdateError::ClockBeforeEpoch)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use crate::catalog::{AuthorizedRelease, Channel};
    use crate::{GenerationId, UpdateError};

    use super::{
        check_store, failure_code, is_recordable_failure, record_failure,
        record_failure_best_effort, record_selection, record_selection_best_effort,
    };

    fn temp_root(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "zerodeck-update-check-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create root");
        dir
    }

    fn release() -> AuthorizedRelease {
        AuthorizedRelease {
            channel: Channel::Stable,
            version: semver::Version::new(0, 2, 0),
            digest: GenerationId::new("a".repeat(64)).expect("digest"),
            size: 1024,
            build_id: "build-abc".to_owned(),
            min_updater: semver::Version::new(0, 1, 0),
            target: "v0.2.0/zerodeck.managed.tar.gz".to_owned(),
            url: None,
        }
    }

    #[test]
    fn selection_is_persisted_with_only_public_identity() {
        let root = temp_root("selection");
        let verified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let expires = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_086_400);

        record_selection(&root, Channel::Stable, Some(&release()), verified, expires)
            .expect("record selection");

        let path = check_store(&root).path().to_path_buf();
        assert_eq!(path, root.join("state").join("update-check.json"));
        let bytes = std::fs::read(&path).expect("read snapshot");
        let text = String::from_utf8(bytes).expect("utf-8");
        assert!(text.contains("\"outcome\": \"available\""));
        assert!(text.contains("\"version\": \"0.2.0\""));
        assert!(text.contains("\"valid_until\": 1700086400"));
        assert!(
            !text.contains(root.to_string_lossy().as_ref()),
            "the snapshot must not leak the update root"
        );
        assert!(!text.contains("zerodeck.managed.tar.gz"));
    }

    #[test]
    fn a_check_without_a_candidate_is_up_to_date() {
        let root = temp_root("up-to-date");
        record_selection(
            &root,
            Channel::Testing,
            None,
            SystemTime::UNIX_EPOCH,
            SystemTime::UNIX_EPOCH,
        )
        .expect("record selection");
        let persisted = check_store(&root)
            .read_optional()
            .expect("read")
            .expect("some");
        assert_eq!(persisted.channel, "testing");
        assert_eq!(
            persisted.outcome,
            zerodeck_protocol::update::UpdateOutcome::UpToDate
        );
        assert!(persisted.available.is_none());
    }

    #[test]
    fn failures_record_a_coarse_code_without_the_error_text() {
        let root = temp_root("failure");
        let error = UpdateError::ChannelFetch {
            url: "https://updates.example/secret-path.json".to_owned(),
            reason: "connection refused".to_owned(),
        };
        record_failure(&root, Channel::Stable, &error).expect("record failure");

        let persisted = check_store(&root)
            .read_optional()
            .expect("read")
            .expect("some");
        assert_eq!(
            persisted.outcome,
            zerodeck_protocol::update::UpdateOutcome::Failed
        );
        assert_eq!(
            persisted.failure,
            Some(zerodeck_protocol::update::UpdateCheckFailure::Unreachable)
        );
        let text = std::fs::read_to_string(check_store(&root).path()).expect("read text");
        assert!(!text.contains("example"));
        assert!(!text.contains("refused"));
    }

    #[test]
    fn local_failures_are_not_recorded_as_update_checks() {
        assert!(!is_recordable_failure(&UpdateError::Busy));
        assert!(!is_recordable_failure(&UpdateError::UnsafeRoot(
            "writable ancestor".to_owned()
        )));
        assert!(is_recordable_failure(&UpdateError::ChannelFetch {
            url: "https://updates.example/channel".to_owned(),
            reason: "down".to_owned(),
        }));
        assert!(is_recordable_failure(&UpdateError::ChannelSignature(
            "bad".to_owned()
        )));
    }

    #[test]
    fn a_lock_conflict_keeps_the_last_successful_check() {
        let root = temp_root("busy");
        record_selection(
            &root,
            Channel::Stable,
            Some(&release()),
            SystemTime::UNIX_EPOCH,
            SystemTime::UNIX_EPOCH,
        )
        .expect("record selection");
        let path = check_store(&root).path().to_path_buf();
        let before = std::fs::read(&path).expect("read before");

        record_failure_best_effort(&root, Channel::Stable, &UpdateError::Busy);

        assert_eq!(std::fs::read(&path).expect("read after"), before);
    }

    #[test]
    fn a_snapshot_that_cannot_be_written_never_fails_the_command() {
        let root = temp_root("blocked");
        std::fs::write(root.join("state"), b"not a directory").expect("block state dir");

        record_selection_best_effort(
            &root,
            Channel::Stable,
            Some(&release()),
            SystemTime::UNIX_EPOCH,
            SystemTime::UNIX_EPOCH,
        );
        record_failure_best_effort(
            &root,
            Channel::Stable,
            &UpdateError::ChannelFetch {
                url: "https://updates.example/channel".to_owned(),
                reason: "down".to_owned(),
            },
        );
    }

    #[test]
    fn failure_codes_are_stable_for_each_class() {
        use zerodeck_protocol::update::UpdateCheckFailure;
        assert_eq!(
            failure_code(&UpdateError::ChannelSignature("bad".to_owned())),
            UpdateCheckFailure::Rejected
        );
        assert_eq!(
            failure_code(&UpdateError::AuthorizationExpired { expires: 1 }),
            UpdateCheckFailure::Expired
        );
        assert_eq!(
            failure_code(&UpdateError::InvalidChannel("nightly".to_owned())),
            UpdateCheckFailure::Invalid
        );
    }
}
