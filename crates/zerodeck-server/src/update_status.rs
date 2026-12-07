//! Reads the controller's last signed update check for the panel.

use std::path::{Path, PathBuf};

use zerodeck_protocol::update::{UPDATE_STATUS_SCHEMA, UpdateStatus};

/// Result of reading the persisted check snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckRead {
    /// The controller has not recorded a check on this installation.
    Missing,
    /// A snapshot exists but cannot be used by this build.
    Unreadable,
    /// The last check the controller recorded.
    Present(UpdateStatus),
}

fn parse_update_check(bytes: &[u8]) -> UpdateCheckRead {
    match serde_json::from_slice::<UpdateStatus>(bytes) {
        Ok(status) if status.schema == UPDATE_STATUS_SCHEMA => UpdateCheckRead::Present(status),
        _ => UpdateCheckRead::Unreadable,
    }
}

/// Reads `path` without creating, locking or touching anything.
#[must_use]
pub fn read_update_check(path: Option<&Path>) -> UpdateCheckRead {
    let Some(path) = path else {
        return UpdateCheckRead::Missing;
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return UpdateCheckRead::Missing;
        }
        Err(_) => return UpdateCheckRead::Unreadable,
    };
    parse_update_check(&bytes)
}

/// Async variant of [`read_update_check`] that avoids blocking the Tokio worker thread.
pub async fn read_update_check_async(path: Option<PathBuf>) -> UpdateCheckRead {
    let Some(path) = path else {
        return UpdateCheckRead::Missing;
    };
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return UpdateCheckRead::Missing;
        }
        Err(_) => return UpdateCheckRead::Unreadable,
    };
    parse_update_check(&bytes)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use zerodeck_protocol::update::{
        AvailableUpdate, UPDATE_STATUS_SCHEMA, UpdateOutcome, UpdateStatus,
    };

    use super::{UpdateCheckRead, read_update_check};

    fn temp_file(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "zerodeck-server-update-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        dir.join("update-check.json")
    }

    fn status() -> UpdateStatus {
        UpdateStatus {
            schema: UPDATE_STATUS_SCHEMA,
            checked_at: 1_700_000_000,
            channel: "stable".to_owned(),
            outcome: UpdateOutcome::Available,
            available: Some(AvailableUpdate {
                version: "0.2.0".to_owned(),
                digest: "b".repeat(64),
                channel: "stable".to_owned(),
            }),
            valid_until: Some(1_700_086_400),
            failure: None,
        }
    }

    #[test]
    fn an_unconfigured_path_is_never_checked() {
        assert_eq!(read_update_check(None), UpdateCheckRead::Missing);
    }

    #[test]
    fn an_absent_file_is_never_checked_not_unreadable() {
        assert_eq!(
            read_update_check(Some(&temp_file("absent"))),
            UpdateCheckRead::Missing
        );
    }

    #[test]
    fn a_valid_snapshot_is_returned_unchanged() {
        let path = temp_file("valid");
        std::fs::write(&path, serde_json::to_vec(&status()).expect("serialize")).expect("write");
        assert_eq!(
            read_update_check(Some(&path)),
            UpdateCheckRead::Present(status())
        );
    }

    #[test]
    fn malformed_or_unknown_schema_is_unreadable() {
        let malformed = temp_file("malformed");
        std::fs::write(&malformed, b"not json").expect("write");
        assert_eq!(
            read_update_check(Some(&malformed)),
            UpdateCheckRead::Unreadable
        );

        let future = temp_file("schema");
        let mut document = serde_json::to_value(status()).expect("serialize");
        document["schema"] = serde_json::json!(99);
        std::fs::write(&future, serde_json::to_vec(&document).expect("serialize")).expect("write");
        assert_eq!(
            read_update_check(Some(&future)),
            UpdateCheckRead::Unreadable
        );
    }

    #[tokio::test]
    async fn async_read_update_check_matches_sync_behavior() {
        let path = temp_file("async-valid");
        std::fs::write(&path, serde_json::to_vec(&status()).expect("serialize")).expect("write");
        assert_eq!(
            super::read_update_check_async(Some(path)).await,
            UpdateCheckRead::Present(status())
        );
        assert_eq!(
            super::read_update_check_async(None).await,
            UpdateCheckRead::Missing
        );
    }
}
