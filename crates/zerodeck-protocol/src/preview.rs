//! Signed preview descriptor and index wire contracts.

use serde::{Deserialize, Serialize};

/// Descriptor schema 1 (managed archive only).
pub const PREVIEW_DESCRIPTOR_SCHEMA_V1: u32 = 1;
/// Descriptor schema 2 (full asset set).
pub const PREVIEW_DESCRIPTOR_SCHEMA_V2: u32 = 2;
/// Index schema.
pub const PREVIEW_INDEX_SCHEMA: u32 = 1;

/// What a preview replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PreviewScope {
    /// Daemon, frontend and Python host only.
    Managed,
    /// Controller, units, recovery binary and managed generation.
    Full,
}

impl PreviewScope {
    /// Stable lowercase name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::Full => "full",
        }
    }
}

/// One exact archive in a full-scope descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PreviewAsset {
    /// File name.
    pub name: String,
    /// Lowercase SHA-256.
    pub digest: String,
    /// Exact size.
    pub size: u64,
}

/// Full-scope asset set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PreviewAssets {
    /// Managed generation archive.
    pub managed: PreviewAsset,
    /// Manual archive (controller, units, installer, recover).
    pub manual: PreviewAsset,
    /// Rust installer asset.
    pub installer: PreviewAsset,
    /// Independent recovery binary asset.
    pub recover: PreviewAsset,
    /// Deterministic units digest from the manual archive.
    pub units: String,
}

/// Signed development preview descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct PreviewDescriptor {
    /// Schema 1 or 2.
    pub schema: u32,
    /// Pull request number.
    pub pr: u64,
    /// PR head commit when frozen.
    pub head_sha: String,
    /// Commit CI tested.
    pub tested_sha: String,
    /// Base commit.
    pub base_sha: String,
    /// Workflow run id.
    pub run_id: u64,
    /// Run attempt.
    pub run_attempt: u32,
    /// Artifact id.
    pub artifact_id: u64,
    /// Scope.
    pub scope: PreviewScope,
    /// Release version.
    pub version: String,
    /// Build identity.
    pub build_id: String,
    /// Managed archive digest (schema 1 compatibility).
    pub digest: String,
    /// Managed archive size.
    pub size: u64,
    /// Full asset set for schema 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<PreviewAssets>,
    /// Qualification evidence bound into the descriptor, for importable bundles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualification: Option<PreviewAsset>,
    /// Unix expiry.
    pub expires: u64,
}

impl PreviewDescriptor {
    /// The managed asset, whether schema 1 or 2.
    #[must_use]
    pub fn managed_asset(&self) -> PreviewAsset {
        self.assets.as_ref().map_or_else(
            || PreviewAsset {
                name: "managed.tar.gz".to_owned(),
                digest: self.digest.clone(),
                size: self.size,
            },
            |assets| assets.managed.clone(),
        )
    }
}

/// One published preview index entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
#[serde(rename_all = "camelCase")]
pub struct PreviewIndexEntry {
    /// Pull request number.
    pub pr: u64,
    /// Immutable release tag (`preview-pr-<n>-run-<id>-attempt-<n>`).
    pub tag: String,
    /// Immutable release id.
    pub release_id: u64,
    /// `managed` or `full`.
    pub scope: PreviewScope,
    /// Tested commit.
    pub tested_sha: String,
    /// Managed archive digest.
    pub digest: String,
    /// Managed archive size.
    pub size: u64,
    /// Managed archive asset name.
    pub managed: String,
    /// Manual archive asset name, for full previews.
    #[serde(default)]
    pub manual: Option<String>,
    /// Installer asset name, for full previews.
    #[serde(default)]
    pub installer: Option<String>,
    /// Recovery asset name, for full previews.
    #[serde(default)]
    pub recover: Option<String>,
    /// Descriptor asset name.
    pub descriptor: String,
    /// Detached descriptor signature asset name.
    pub descriptor_signature: String,
    /// Unix expiry.
    pub expires: u64,
}

/// Signed preview index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
#[serde(rename_all = "camelCase")]
pub struct PreviewIndex {
    /// Schema.
    pub schema: u32,
    /// Never-decreasing sequence.
    pub sequence: u64,
    /// Unix expiry.
    pub expires: u64,
    /// Revoked `pr/digest` entries.
    #[serde(default)]
    pub revocations: Vec<String>,
    /// Published entries.
    #[serde(default)]
    pub entries: Vec<PreviewIndexEntry>,
}

impl PreviewIndex {
    /// Validates schema, replay floor, expiry, revocations and entries.
    ///
    /// # Errors
    ///
    /// Returns a human-readable reason on any violation.
    pub fn validate(&self, sequence_floor: u64, now: u64) -> Result<(), String> {
        if self.schema != PREVIEW_INDEX_SCHEMA {
            return Err(format!("unsupported preview index schema {}", self.schema));
        }
        if self.sequence < sequence_floor {
            return Err(format!(
                "preview index sequence {} is below the verified floor {sequence_floor}",
                self.sequence
            ));
        }
        if self.expires <= now {
            return Err("preview index is expired".to_owned());
        }
        let mut seen = std::collections::BTreeSet::new();
        for revocation in &self.revocations {
            let Some((pr, digest)) = revocation.split_once('/') else {
                return Err(format!("invalid preview revocation `{revocation}`"));
            };
            let valid = pr.parse::<u64>().is_ok_and(|pr| pr > 0)
                && digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !valid {
                return Err(format!("invalid preview revocation `{revocation}`"));
            }
        }
        for entry in &self.entries {
            // Expired entries stay in the signed history; selection ignores them. Revoked
            // entries stay too, so a revocation can be published without rewriting history.
            if entry.pr == 0
                || entry.release_id == 0
                || entry.tested_sha.len() != 40
                || entry.digest.len() != 64
                || entry.size == 0
                || entry.tag.is_empty()
                || entry.managed.is_empty()
            {
                return Err(format!("invalid preview index entry for PR {}", entry.pr));
            }
            if !seen.insert(format!("{}/{}", entry.pr, entry.digest)) {
                return Err(format!("duplicate preview index entry for PR {}", entry.pr));
            }
        }
        Ok(())
    }
}

/// Deterministic digest over systemd unit files, used by the host transaction, release
/// packaging and preview descriptors.
///
/// Entries are reduced to their base file name and sorted, so the digest is identical whether it
/// is computed from an extracted wrapper directory or from a manual archive. Every name and its
/// bytes are separated by a NUL byte.
#[must_use]
pub fn units_digest<I>(entries: I) -> String
where
    I: IntoIterator<Item = (String, Vec<u8>)>,
{
    use sha2::Digest as _;

    let mut entries: Vec<(String, Vec<u8>)> = entries
        .into_iter()
        .map(|(name, bytes)| {
            let name = std::path::Path::new(&name)
                .file_name()
                .map_or(name.clone(), |name| name.to_string_lossy().into_owned());
            (name, bytes)
        })
        .collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut hasher = sha2::Sha256::new();
    for (name, bytes) in entries {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(bytes);
        hasher.update([0]);
    }
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}
