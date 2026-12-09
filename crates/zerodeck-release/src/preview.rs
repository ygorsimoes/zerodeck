//! Signed preview index: monotonic sequence, expiry and explicit revocations.

use std::collections::BTreeSet;
use std::path::Path;

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::Error;

/// Index schema.
pub const PREVIEW_INDEX_SCHEMA: u32 = 1;

/// One published preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewIndexEntry {
    /// Pull request number.
    pub pr: u64,
    /// Release tag.
    pub tag: String,
    /// Immutable release id.
    pub release_id: u64,
    /// `managed` or `full`.
    pub scope: String,
    /// Tested commit.
    pub tested_sha: String,
    /// Exact archive digest.
    pub digest: String,
    /// Exact archive size.
    pub size: u64,
    /// Descriptor asset name.
    pub descriptor: String,
    /// Detached descriptor signature asset name.
    pub descriptor_signature: String,
    /// Unix expiry.
    pub expires: u64,
}

/// Signed preview index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Validates the document and the monotonic/revocation contract.
    pub fn verify(&self, sequence_floor: u64, now: u64) -> Result<(), Error> {
        if self.schema != PREVIEW_INDEX_SCHEMA {
            return Err(Error::Preview(format!(
                "unsupported preview index schema {}",
                self.schema
            )));
        }
        if self.sequence < sequence_floor {
            return Err(Error::Preview(format!(
                "preview index sequence {} is below the verified floor {sequence_floor}",
                self.sequence
            )));
        }
        if self.expires <= now {
            return Err(Error::Preview("preview index is expired".to_owned()));
        }
        let revoked: BTreeSet<&str> = self.revocations.iter().map(String::as_str).collect();
        let mut seen = BTreeSet::new();
        for entry in &self.entries {
            if entry.pr == 0
                || entry.release_id == 0
                || entry.tested_sha.len() != 40
                || entry.digest.len() != 64
                || entry.size == 0
                || entry.expires <= now
                || !matches!(entry.scope.as_str(), "managed" | "full")
            {
                return Err(Error::Preview(format!(
                    "invalid preview index entry for PR {}",
                    entry.pr
                )));
            }
            let key = format!("{}/{}", entry.pr, entry.digest);
            if revoked.contains(key.as_str()) {
                return Err(Error::Preview(format!("preview {} is revoked", entry.pr)));
            }
            if !seen.insert(key) {
                return Err(Error::Preview(format!(
                    "duplicate preview index entry for PR {}",
                    entry.pr
                )));
            }
        }
        Ok(())
    }
}

/// Writes a signed index (`previews.json` + `previews.json.sig`).
pub fn write_signed_index(index: &PreviewIndex, key: &Path, output: &Path) -> Result<(), Error> {
    index.verify(0, 0)?;
    crate::util::write_json(output, index)?;
    crate::channel::sign_document(output, key)?;
    Ok(())
}

/// Verifies the detached signature and the index contract.
pub fn verify_signed_index(
    document: &[u8],
    signature_hex: &[u8],
    keys_document: &[u8],
    sequence_floor: u64,
    now: u64,
) -> Result<PreviewIndex, Error> {
    let keys: serde_json::Value = serde_json::from_slice(keys_document)?;
    let keys = keys
        .get("keys")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| Error::Preview("trusted root has no keys".to_owned()))?;
    let signature = hex::decode(String::from_utf8_lossy(signature_hex).trim())
        .map_err(|error| Error::Preview(format!("invalid signature hex: {error}")))?;
    let signature: [u8; 64] = signature
        .try_into()
        .map_err(|_| Error::Preview("signature is not 64 bytes".to_owned()))?;
    let signature = Signature::from_bytes(&signature);
    let verified = keys.iter().any(|key| {
        key.as_str()
            .and_then(|key| hex::decode(key).ok())
            .and_then(|raw| <[u8; 32]>::try_from(raw).ok())
            .and_then(|raw| VerifyingKey::from_bytes(&raw).ok())
            .is_some_and(|key| key.verify_strict(document, &signature).is_ok())
    });
    if !verified {
        return Err(Error::Preview(
            "no trusted preview key verifies the index".to_owned(),
        ));
    }
    let index: PreviewIndex = serde_json::from_slice(document)?;
    index.verify(sequence_floor, now)?;
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::{PREVIEW_INDEX_SCHEMA, PreviewIndex};

    #[test]
    fn rejects_a_replayed_expired_or_revoked_index() {
        let index = PreviewIndex {
            schema: PREVIEW_INDEX_SCHEMA,
            sequence: 1,
            expires: 100,
            revocations: vec!["7/".to_owned() + &"a".repeat(64)],
            entries: vec![super::PreviewIndexEntry {
                pr: 7,
                tag: "v0.1.0".to_owned(),
                release_id: 1,
                scope: "managed".to_owned(),
                tested_sha: "b".repeat(40),
                digest: "a".repeat(64),
                size: 1,
                descriptor: "descriptor.json".to_owned(),
                descriptor_signature: "descriptor.json.sig".to_owned(),
                expires: 100,
            }],
        };
        assert!(index.verify(0, 50).is_err());
        assert!(index.verify(2, 50).is_err());
        let mut expired = index.clone();
        expired.revocations.clear();
        assert!(expired.verify(0, 101).is_err());
    }
}
