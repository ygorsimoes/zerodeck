//! Result of the last signed update check, shared by the controller and the daemon.

use serde::{Deserialize, Serialize};

/// Only schema version of the persisted update check this build reads or writes.
pub const UPDATE_STATUS_SCHEMA: u32 = 1;

/// Durable, public-safe summary of one signed update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// Schema version of this document.
    pub schema: u32,
    /// Unix seconds at which the signed catalog was verified.
    pub checked_at: u64,
    /// Channel the operator checked (`stable` or `testing`).
    pub channel: String,
    /// Result of the check.
    pub outcome: UpdateOutcome,
    /// Eligible newer release, when the check found one.
    #[serde(default)]
    pub available: Option<AvailableUpdate>,
    /// Unix seconds after which the verified catalog stops authorizing a release.
    #[serde(default)]
    pub valid_until: Option<u64>,
    /// Coarse failure code, when the check itself failed.
    #[serde(default)]
    pub failure: Option<UpdateCheckFailure>,
}

/// Public identity of an eligible release, never its download location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableUpdate {
    /// Signed release version.
    pub version: String,
    /// SHA-256 digest of the managed archive, also the generation identity.
    pub digest: String,
    /// Signed release channel.
    pub channel: String,
}

/// How the last check ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOutcome {
    /// The installed generation is the newest eligible release.
    UpToDate,
    /// A newer eligible release is published on the checked channel.
    Available,
    /// The check could not verify or select a release.
    Failed,
}

/// Coarse reason a check failed, safe to show without paths or raw errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckFailure {
    /// The signed channel could not be fetched.
    Unreachable,
    /// The channel, keys or selection inputs were rejected.
    Rejected,
    /// The locally verified authorization is no longer valid.
    Expired,
    /// The local state or command input was not usable.
    Invalid,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{
        AvailableUpdate, UPDATE_STATUS_SCHEMA, UpdateCheckFailure, UpdateOutcome, UpdateStatus,
    };

    #[test]
    fn available_status_serializes_only_public_identity() {
        let status = UpdateStatus {
            schema: UPDATE_STATUS_SCHEMA,
            checked_at: 1_700_000_000,
            channel: "stable".to_owned(),
            outcome: UpdateOutcome::Available,
            available: Some(AvailableUpdate {
                version: "0.2.0".to_owned(),
                digest: "a".repeat(64),
                channel: "stable".to_owned(),
            }),
            valid_until: Some(1_700_086_400),
            failure: None,
        };
        let encoded = serde_json::to_value(&status).expect("serialize status");
        assert_eq!(encoded["schema"], json!(1));
        assert_eq!(encoded["outcome"], json!("available"));
        assert_eq!(encoded["available"]["version"], json!("0.2.0"));
        assert_eq!(encoded["failure"], Value::Null);
        let text = encoded.to_string();
        assert!(!text.contains('/'), "the status must not carry a path");
    }

    #[test]
    fn failed_status_roundtrips_with_a_coarse_code() {
        let status = UpdateStatus {
            schema: UPDATE_STATUS_SCHEMA,
            checked_at: 1_700_000_000,
            channel: "testing".to_owned(),
            outcome: UpdateOutcome::Failed,
            available: None,
            valid_until: None,
            failure: Some(UpdateCheckFailure::Unreachable),
        };
        let text = serde_json::to_string(&status).expect("serialize status");
        assert!(text.contains("\"failure\":\"unreachable\""));
        let decoded: UpdateStatus = serde_json::from_str(&text).expect("parse status");
        assert_eq!(decoded, status);
    }

    #[test]
    fn up_to_date_status_has_no_candidate() {
        let status = UpdateStatus {
            schema: UPDATE_STATUS_SCHEMA,
            checked_at: 1_700_000_000,
            channel: "stable".to_owned(),
            outcome: UpdateOutcome::UpToDate,
            available: None,
            valid_until: Some(1_700_086_400),
            failure: None,
        };
        let encoded = serde_json::to_value(&status).expect("serialize status");
        assert_eq!(encoded["outcome"], json!("up_to_date"));
        assert_eq!(encoded["available"], Value::Null);
    }
}
