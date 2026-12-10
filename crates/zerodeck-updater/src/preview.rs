//! Opt-in verification of a development preview authorization.
//!
//! A preview descriptor names one exact CI-tested artifact (PR, tested commit, run, attempt,
//! artifact id, build identity, digest and size) and is signed with a dedicated preview key. The
//! descriptor is deliberately separate from the Stable/Testing catalog: it cannot authorize a
//! channel release, and an expired descriptor cannot start a new activation.
//!
//! This module only verifies and describes a candidate. Activation and the durable preview session
//! live in the updater state machine.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::catalog::{parse_trusted_keys, signature_matches};
use crate::{GenerationId, UpdateError};

/// Schema of the newest accepted preview descriptor document.
pub const PREVIEW_DESCRIPTOR_SCHEMA: u32 = 2;
/// Largest signed descriptor accepted; it is a small JSON document.
pub const MAX_PREVIEW_DESCRIPTOR_BYTES: u64 = 64 * 1024;
/// Largest preview archive accepted, matching the release package budget.
pub const MAX_PREVIEW_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

pub use zerodeck_protocol::{
    PreviewAsset, PreviewAssets, PreviewDescriptor, PreviewIndex, PreviewIndexEntry, PreviewScope,
};

/// Extension methods for the protocol preview descriptor.
pub trait PreviewDescriptorExt {
    /// Builds the durable session for this descriptor.
    fn session(
        &self,
        anchor: Option<crate::ConfirmedGeneration>,
        anchor_host: Option<crate::HostIdentity>,
        previous_preview: Option<GenerationId>,
        entered_at: u64,
    ) -> PreviewSession;

    /// Rejects unsafe or inconsistent fields. Signature verification is separate.
    fn validate(&self, now: u64) -> Result<(), UpdateError>;
}

/// Schema of a durable preview session.
pub const PREVIEW_SESSION_SCHEMA: u32 = 1;

/// Durable record of an entered preview, kept until the operator leaves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewSession {
    /// Session schema.
    pub schema: u32,
    /// Pull request the candidate came from.
    pub pr: u64,
    /// Commit CI actually tested.
    pub tested_sha: String,
    /// What the preview may replace.
    pub scope: PreviewScope,
    /// Candidate version.
    pub version: String,
    /// Candidate build identity.
    pub build_id: String,
    /// Installed preview generation.
    pub digest: GenerationId,
    /// Full-scope asset table, when the descriptor carried one.
    #[serde(default)]
    pub assets: Option<PreviewAssets>,
    /// Confirmed generation and selection before entering the preview. Kept out of GC.
    #[serde(default)]
    pub anchor: Option<crate::ConfirmedGeneration>,
    /// Host identity installed alongside the anchor, for full previews.
    #[serde(default)]
    pub anchor_host: Option<crate::HostIdentity>,
    /// Retained controller/units/recover backup for an offline full-preview return.
    #[serde(default)]
    pub anchor_host_backup: Option<std::path::PathBuf>,
    /// Preview replaced by this one, when switching preview builds without leaving the session.
    #[serde(default)]
    pub previous_preview: Option<GenerationId>,
    /// Unix seconds when the preview was entered.
    pub entered_at: u64,
    /// Descriptor expiry; an expired session cannot start a new activation.
    pub expires: u64,
}

impl PreviewDescriptorExt for PreviewDescriptor {
    fn session(
        &self,
        anchor: Option<crate::ConfirmedGeneration>,
        anchor_host: Option<crate::HostIdentity>,
        previous_preview: Option<GenerationId>,
        entered_at: u64,
    ) -> PreviewSession {
        PreviewSession {
            schema: PREVIEW_SESSION_SCHEMA,
            pr: self.pr,
            tested_sha: self.tested_sha.clone(),
            scope: self.scope,
            version: self.version.clone(),
            build_id: self.build_id.clone(),
            digest: GenerationId::new(&self.digest).expect("validated descriptor digest"),
            assets: self.assets.clone(),
            anchor,
            anchor_host,
            anchor_host_backup: None,
            previous_preview,
            entered_at,
            expires: self.expires,
        }
    }

    fn validate(&self, now: u64) -> Result<(), UpdateError> {
        if self.schema != PREVIEW_DESCRIPTOR_SCHEMA
            && self.schema != zerodeck_protocol::PREVIEW_DESCRIPTOR_SCHEMA_V1
        {
            return Err(reject(format!(
                "preview descriptor schema is {}",
                self.schema
            )));
        }
        if self.pr == 0 {
            return Err(reject("preview descriptor names no pull request"));
        }
        for (name, sha) in [
            ("head_sha", &self.head_sha),
            ("tested_sha", &self.tested_sha),
            ("base_sha", &self.base_sha),
        ] {
            if !is_hex40(sha) {
                return Err(reject(format!(
                    "preview descriptor {name} is not a 40-character lowercase commit"
                )));
            }
        }
        if self.run_id == 0 || self.run_attempt == 0 || self.artifact_id == 0 {
            return Err(reject(
                "preview descriptor must name a run, attempt and artifact id",
            ));
        }
        if !is_hex64(&self.digest) {
            return Err(reject(
                "preview descriptor digest is not a 64-character lowercase SHA-256",
            ));
        }
        if self.size == 0 || self.size > MAX_PREVIEW_ARCHIVE_BYTES {
            return Err(reject(format!(
                "preview descriptor archive size {} is outside 1..={MAX_PREVIEW_ARCHIVE_BYTES}",
                self.size
            )));
        }
        if self.schema == zerodeck_protocol::PREVIEW_DESCRIPTOR_SCHEMA_V1 {
            if self.scope == PreviewScope::Full || self.assets.is_some() {
                return Err(reject(
                    "schema 1 preview descriptors are managed-only and carry no asset table",
                ));
            }
        } else {
            let Some(assets) = &self.assets else {
                return Err(reject("schema 2 preview descriptor has no asset table"));
            };
            if assets.managed.digest != self.digest || assets.managed.size != self.size {
                return Err(reject(
                    "schema 2 managed asset disagrees with the top-level digest/size",
                ));
            }
            for (label, asset) in [
                ("managed", &assets.managed),
                ("manual", &assets.manual),
                ("installer", &assets.installer),
                ("recover", &assets.recover),
            ] {
                if asset.name.is_empty()
                    || asset.name.contains('/')
                    || !is_hex64(&asset.digest)
                    || asset.size == 0
                    || asset.size > MAX_PREVIEW_ARCHIVE_BYTES
                {
                    return Err(reject(format!(
                        "preview descriptor {label} asset is invalid"
                    )));
                }
            }
            if !is_hex64(&assets.units) {
                return Err(reject("preview descriptor units digest is invalid"));
            }
            if self.scope == PreviewScope::Full && self.assets.is_none() {
                return Err(reject("full preview requires schema 2 assets"));
            }
        }
        Version::parse(&self.version)
            .map_err(|error| reject(format!("preview descriptor version: {error}")))?;
        if self.build_id.is_empty()
            || self.build_id.len() > 200
            || self.build_id.chars().any(char::is_control)
        {
            return Err(reject("preview descriptor build id is empty or unsafe"));
        }
        if self.expires <= now {
            return Err(reject("preview descriptor is expired"));
        }
        Ok(())
    }
}

impl PreviewSession {
    /// Whether the session's authorization can still start a new activation.
    #[must_use]
    pub fn is_expired(&self, now: u64) -> bool {
        self.expires <= now
    }
}

/// Archive bytes that matched a descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPreviewArchive {
    pub digest: String,
    pub size: u64,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn reject(reason: impl Into<String>) -> UpdateError {
    UpdateError::PreviewRejected(reason.into())
}

fn is_hex40(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Verifies the detached signature over the exact descriptor bytes, then validates its fields.
///
/// `keys_document` is the pinned preview keyring (the same `{schema, keys}` shape as the release
/// root). A keyring is opt-in: without one the caller never reaches this function.
pub fn verify_preview_descriptor(
    document: &[u8],
    signature: &[u8],
    keys_document: &[u8],
    now: u64,
) -> Result<PreviewDescriptor, UpdateError> {
    if u64::try_from(document.len()).unwrap_or(u64::MAX) > MAX_PREVIEW_DESCRIPTOR_BYTES {
        return Err(reject(
            "preview descriptor is larger than the accepted maximum",
        ));
    }
    let keys = parse_trusted_keys(keys_document)?;
    // Verify before interpreting any field, so an unsigned document can never steer validation.
    if !signature_matches(&keys, document, signature) {
        return Err(reject("preview descriptor signature is not trusted"));
    }
    let descriptor: PreviewDescriptor = serde_json::from_slice(document)
        .map_err(|error| reject(format!("malformed preview descriptor: {error}")))?;
    descriptor.validate(now)?;
    Ok(descriptor)
}

/// Exact environment names used by the preview client and publisher checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewEnvironment;

impl PreviewEnvironment {
    /// Signed index URL.
    pub const INDEX_URL: &'static str = "ZERODECK_PREVIEW_INDEX_URL";
    /// Release asset directory URL.
    pub const TARGETS_URL: &'static str = "ZERODECK_PREVIEW_TARGETS_URL";
    /// Explicit permission to replace an active preview.
    pub const REPLACE: &'static str = "ZERODECK_PREVIEW_REPLACE";
    /// Require a full-scope preview, used by the installer's `--pr ... --full`.
    pub const REQUIRE_FULL: &'static str = "ZERODECK_PREVIEW_REQUIRE_FULL";
    /// Pinned preview keyring path.
    pub const ROOT: &'static str = "ZERODECK_PREVIEW_ROOT";

    /// All accepted names, for regression tests and documentation checks.
    #[must_use]
    pub fn names() -> [&'static str; 5] {
        [
            Self::INDEX_URL,
            Self::TARGETS_URL,
            Self::REPLACE,
            Self::REQUIRE_FULL,
            Self::ROOT,
        ]
    }

    /// Signed index URL, falling back to the published channels branch.
    #[must_use]
    pub fn index_url() -> String {
        std::env::var(Self::INDEX_URL).unwrap_or_else(|_| {
            "https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels/previews.json"
                .to_owned()
        })
    }

    /// Release asset base URL, falling back to GitHub releases.
    #[must_use]
    pub fn targets_url() -> String {
        std::env::var(Self::TARGETS_URL).unwrap_or_else(|_| {
            "https://github.com/ygorsimoes/zerodeck/releases/download".to_owned()
        })
    }

    /// Whether replacing an active preview is explicitly allowed.
    #[must_use]
    pub fn replace() -> bool {
        std::env::var(Self::REPLACE).is_ok_and(|value| value == "1")
    }

    /// Whether the caller requires a full-scope preview.
    #[must_use]
    pub fn require_full() -> bool {
        std::env::var(Self::REQUIRE_FULL).is_ok_and(|value| value == "1")
    }

    /// Pinned preview keyring path.
    #[must_use]
    pub fn root() -> std::path::PathBuf {
        std::env::var(Self::ROOT).map_or_else(
            |_| std::path::PathBuf::from("/etc/zerodeck/preview-root.json"),
            std::path::PathBuf::from,
        )
    }
}

/// Verifies a signed preview index with the pinned preview keyring.
pub fn verify_preview_index(
    document: &[u8],
    signature: &[u8],
    keys_document: &[u8],
    sequence_floor: u64,
    now: u64,
) -> Result<PreviewIndex, UpdateError> {
    let keys = parse_trusted_keys(keys_document)?;
    if !signature_matches(&keys, document, signature) {
        return Err(reject("preview index signature is not trusted"));
    }
    let index: PreviewIndex = serde_json::from_slice(document)
        .map_err(|error| reject(format!("malformed preview index: {error}")))?;
    index.validate(sequence_floor, now).map_err(reject)?;
    Ok(index)
}

/// Selects the newest non-revoked, unexpired index entry for `pr` at `now`.
#[must_use]
pub fn select_preview(index: &PreviewIndex, pr: u64, now: u64) -> Option<&PreviewIndexEntry> {
    index
        .entries
        .iter()
        .filter(|entry| entry.pr == pr && entry.expires > now)
        .filter(|entry| {
            !index
                .revocations
                .iter()
                .any(|revoked| revoked == &format!("{}/{}", entry.pr, entry.digest))
        })
        .max_by_key(|entry| entry.release_id)
}

/// Convenience wrapper that reads the descriptor, signature and keyring files.
pub fn verify_preview_files(
    descriptor: &Path,
    signature: &Path,
    keys: &Path,
    now: u64,
) -> Result<PreviewDescriptor, UpdateError> {
    let document = read_bounded(descriptor, MAX_PREVIEW_DESCRIPTOR_BYTES)?;
    let signature = read_bounded(signature, 1024)?;
    let keys = read_bounded(keys, MAX_PREVIEW_DESCRIPTOR_BYTES)?;
    verify_preview_descriptor(&document, &signature, &keys, now)
}

/// Hashes the candidate archive and enforces the descriptor's exact length and digest.
pub fn verify_preview_archive(
    path: &Path,
    descriptor: &PreviewDescriptor,
) -> Result<VerifiedPreviewArchive, UpdateError> {
    let metadata = std::fs::metadata(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_file() {
        return Err(reject(format!(
            "preview archive is not a regular file: {}",
            path.display()
        )));
    }
    if metadata.len() != descriptor.size {
        return Err(reject(format!(
            "preview archive size {} does not match the authorized {}",
            metadata.len(),
            descriptor.size
        )));
    }
    if metadata.len() > MAX_PREVIEW_ARCHIVE_BYTES {
        return Err(reject(
            "preview archive is larger than the accepted maximum",
        ));
    }
    let mut file = File::open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hex::encode(hasher.finalize());
    if digest != descriptor.digest {
        return Err(reject(format!(
            "preview archive digest {digest} does not match the authorized {}",
            descriptor.digest
        )));
    }
    Ok(VerifiedPreviewArchive {
        digest,
        size: metadata.len(),
    })
}

fn read_bounded(path: &Path, maximum: u64) -> Result<Vec<u8>, UpdateError> {
    let metadata = std::fs::metadata(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > maximum {
        return Err(reject(format!(
            "{} is larger than the accepted {maximum} bytes",
            path.display()
        )));
    }
    std::fs::read(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Convenience for callers that only need "is it still valid at this instant".
#[must_use]
pub fn is_expired(descriptor: &PreviewDescriptor) -> bool {
    descriptor.expires <= now_unix()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ed25519_dalek::{Signer as _, SigningKey};

    use super::*;

    fn keyring(seed: u8) -> ([u8; 32], Vec<u8>) {
        let signing = SigningKey::from_bytes(&[seed; 32]);
        let public = signing.verifying_key().to_bytes();
        let document = format!(r#"{{"keys":["{}"]}}"#, hex::encode(public));
        (signing.to_bytes(), document.into_bytes())
    }

    fn descriptor(now: u64) -> PreviewDescriptor {
        PreviewDescriptor {
            schema: 1,
            pr: 123,
            head_sha: "a".repeat(40),
            tested_sha: "b".repeat(40),
            base_sha: "c".repeat(40),
            run_id: 987_654,
            run_attempt: 1,
            artifact_id: 15_747_054_729,
            scope: PreviewScope::Managed,
            version: "0.1.4".to_owned(),
            build_id: format!("ci-191-{}", "b".repeat(40)),
            digest: "d".repeat(64),
            size: 1024,
            assets: None,
            qualification: None,
            expires: now + 3600,
        }
    }

    fn signed(seed: u8, now: u64) -> (Vec<u8>, Vec<u8>, Vec<u8>, PreviewDescriptor) {
        let (secret, keys) = keyring(seed);
        let document = serde_json::to_vec_pretty(&descriptor(now)).expect("json");
        let signing = SigningKey::from_bytes(&secret);
        let signature = signing.sign(&document);
        let signature_hex = format!("{}\n", hex::encode(signature.to_bytes())).into_bytes();
        (document, signature_hex, keys, descriptor(now))
    }

    fn temp_file(label: &str, bytes: &[u8]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("zerodeck-preview-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("file");
        std::fs::write(&path, bytes).expect("write");
        path
    }

    #[test]
    fn accepts_a_correctly_signed_descriptor_from_a_pinned_key() {
        let now = 1_800_000_000;
        let (document, signature, keys, expected) = signed(7, now);
        let parsed =
            verify_preview_descriptor(&document, &signature, &keys, now).expect("verified");
        assert_eq!(parsed, expected);
        assert_eq!(parsed.scope, PreviewScope::Managed);
    }

    #[test]
    fn rejects_a_signature_from_another_key() {
        let now = 1_800_000_000;
        let (document, signature, _keys, _) = signed(7, now);
        let (_other_secret, other_keys) = keyring(9);
        let error = verify_preview_descriptor(&document, &signature, &other_keys, now)
            .expect_err("other key");
        assert!(matches!(error, UpdateError::PreviewRejected(_)));
    }

    #[test]
    fn rejects_tampered_fields_even_with_a_valid_signature_shape() {
        let now = 1_800_000_000;
        let (document, signature, keys, _) = signed(7, now);
        let mut value: serde_json::Value = serde_json::from_slice(&document).expect("json");
        value["digest"] = serde_json::json!("e".repeat(64));
        let tampered = serde_json::to_vec(&value).expect("json");
        let error =
            verify_preview_descriptor(&tampered, &signature, &keys, now).expect_err("tampered");
        assert!(matches!(error, UpdateError::PreviewRejected(_)));
    }

    #[test]
    fn rejects_expired_descriptors_and_bad_fields() {
        let now = 1_800_000_000;
        let mut expired = descriptor(now);
        expired.expires = now;
        assert!(matches!(
            expired.validate(now),
            Err(UpdateError::PreviewRejected(_))
        ));

        let mut bad_sha = descriptor(now);
        bad_sha.tested_sha = "B".repeat(40);
        assert!(bad_sha.validate(now).is_err());

        let mut bad_size = descriptor(now);
        bad_size.size = MAX_PREVIEW_ARCHIVE_BYTES + 1;
        assert!(bad_size.validate(now).is_err());
    }

    #[test]
    fn preview_environment_names_are_exact() {
        use crate::PreviewEnvironment;
        assert_eq!(
            PreviewEnvironment::names(),
            [
                "ZERODECK_PREVIEW_INDEX_URL",
                "ZERODECK_PREVIEW_TARGETS_URL",
                "ZERODECK_PREVIEW_REPLACE",
                "ZERODECK_PREVIEW_REQUIRE_FULL",
                "ZERODECK_PREVIEW_ROOT",
            ]
        );
        assert!(
            PreviewEnvironment::names()
                .iter()
                .all(|name| name.starts_with("ZERODECK_"))
        );
    }

    #[test]
    fn schema_two_full_descriptors_carry_verified_assets() {
        let now = 1_800_000_000;
        let mut descriptor = descriptor(now);
        descriptor.schema = 2;
        descriptor.scope = PreviewScope::Full;
        let managed = descriptor.managed_asset();
        descriptor.assets = Some(PreviewAssets {
            managed,
            manual: PreviewAsset {
                name: "manual.tar.gz".to_owned(),
                digest: "e".repeat(64),
                size: 2,
            },
            installer: PreviewAsset {
                name: "zerodeck-install-linux-x86_64".to_owned(),
                digest: "f".repeat(64),
                size: 3,
            },
            recover: PreviewAsset {
                name: "zerodeck-recover-linux-x86_64".to_owned(),
                digest: "1".repeat(64),
                size: 4,
            },
            units: "2".repeat(64),
        });
        descriptor.validate(now).expect("schema 2 full");
        let mut missing = descriptor.clone();
        missing.assets = None;
        assert!(missing.validate(now).is_err());
        let mut schema_one_full = descriptor;
        schema_one_full.schema = 1;
        assert!(schema_one_full.validate(now).is_err());
    }

    #[test]
    fn index_rejects_replay_expiry_revocation_and_selects_the_entry() {
        let now = 1_800_000_000;
        let (secret, keys) = keyring(7);
        let entry = PreviewIndexEntry {
            pr: 7,
            tag: "preview-pr-7-run-1-attempt-1".to_owned(),
            release_id: 1,
            scope: PreviewScope::Managed,
            tested_sha: "b".repeat(40),
            digest: "d".repeat(64),
            size: 1024,
            managed: "zerodeck-preview.managed.tar.gz".to_owned(),
            manual: None,
            installer: None,
            recover: None,
            descriptor: "descriptor.json".to_owned(),
            descriptor_signature: "descriptor.json.sig".to_owned(),
            expires: now + 3600,
        };
        let index = PreviewIndex {
            schema: 1,
            sequence: 7,
            expires: now + 3600,
            revocations: Vec::new(),
            entries: vec![entry.clone()],
        };
        let document = serde_json::to_vec_pretty(&index).expect("json");
        let signing = SigningKey::from_bytes(&secret);
        let signature = format!("{}\n", hex::encode(signing.sign(&document).to_bytes()));
        let verified =
            verify_preview_index(&document, signature.as_bytes(), &keys, 7, now).expect("verified");
        assert_eq!(select_preview(&verified, 7, now), Some(&entry));
        assert!(verify_preview_index(&document, signature.as_bytes(), &keys, 8, now).is_err());
        let mut revoked = index.clone();
        revoked.revocations = vec![format!("7/{}", entry.digest)];
        let document = serde_json::to_vec_pretty(&revoked).expect("json");
        let signature = format!("{}\n", hex::encode(signing.sign(&document).to_bytes()));
        let verified = verify_preview_index(&document, signature.as_bytes(), &keys, 7, now)
            .expect("a published revocation remains a valid signed index");
        assert_eq!(select_preview(&verified, 7, now), None);
        let mut expired_entry = index.clone();
        expired_entry.entries[0].expires = now;
        let document = serde_json::to_vec_pretty(&expired_entry).expect("json");
        let signature = format!("{}\n", hex::encode(signing.sign(&document).to_bytes()));
        let verified = verify_preview_index(&document, signature.as_bytes(), &keys, 7, now)
            .expect("aged entries remain in the signed history");
        assert_eq!(select_preview(&verified, 7, now), None);
        let mut expired = index;
        expired.expires = now;
        let document = serde_json::to_vec_pretty(&expired).expect("json");
        let signature = format!("{}\n", hex::encode(signing.sign(&document).to_bytes()));
        assert!(verify_preview_index(&document, signature.as_bytes(), &keys, 7, now).is_err());
    }

    #[test]
    fn archive_must_match_the_authorized_digest_and_size() {
        let now = 1_800_000_000;
        let mut descriptor = descriptor(now);
        let archive = b"preview archive bytes";
        descriptor.size = archive.len() as u64;
        descriptor.digest = hex::encode(Sha256::digest(archive));
        let path = temp_file("archive", archive);
        let verified = verify_preview_archive(&path, &descriptor).expect("verified");
        assert_eq!(verified.size, archive.len() as u64);

        let mut wrong = descriptor.clone();
        wrong.size += 1;
        assert!(matches!(
            verify_preview_archive(&path, &wrong),
            Err(UpdateError::PreviewRejected(_))
        ));

        let mut wrong_digest = descriptor;
        wrong_digest.digest = "e".repeat(64);
        assert!(matches!(
            verify_preview_archive(&path, &wrong_digest),
            Err(UpdateError::PreviewRejected(_))
        ));
    }
}
