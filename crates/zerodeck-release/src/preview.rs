//! Signed preview index and descriptor helpers.

use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use zerodeck_protocol::{
    PREVIEW_DESCRIPTOR_SCHEMA_V2, PREVIEW_INDEX_SCHEMA, PreviewAsset, PreviewAssets,
    PreviewDescriptor, PreviewScope,
};

use crate::Error;

pub use zerodeck_protocol::{PreviewIndex, PreviewIndexEntry};

/// Inputs for a schema 2 descriptor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DescriptorInput {
    /// Pull request.
    pub pr: u64,
    /// PR head.
    pub head_sha: String,
    /// Tested commit.
    pub tested_sha: String,
    /// Base commit.
    pub base_sha: String,
    /// Run id.
    pub run_id: u64,
    /// Run attempt.
    pub run_attempt: u32,
    /// Artifact id.
    pub artifact_id: u64,
    /// `managed` or `full`.
    pub scope: PreviewScope,
    /// Release version.
    pub version: String,
    /// Build identity.
    pub build_id: String,
    /// Managed archive.
    pub managed: PreviewAsset,
    /// Manual archive, required for full.
    #[serde(default)]
    pub manual: Option<PreviewAsset>,
    /// Installer asset, required for full.
    #[serde(default)]
    pub installer: Option<PreviewAsset>,
    /// Recovery asset, required for full.
    #[serde(default)]
    pub recover: Option<PreviewAsset>,
    /// Deterministic units digest, required for full.
    #[serde(default)]
    pub units: Option<String>,
    /// Qualification evidence bound into an importable bundle.
    #[serde(default)]
    pub qualification: Option<PreviewAsset>,
    /// Unix expiry.
    pub expires: u64,
}

/// Builds an asset from a file.
pub fn asset(path: &Path) -> Result<PreviewAsset, Error> {
    let size = std::fs::metadata(path)
        .map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    Ok(PreviewAsset {
        name: path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        digest: crate::util::sha256_file(path)?,
        size,
    })
}

/// Deterministic units digest from a manual archive (same algorithm as the host transaction).
#[allow(clippy::case_sensitive_file_extension_comparisons)]
pub fn units_digest(manual: &Path) -> Result<String, Error> {
    use std::io::Read as _;
    let file = std::fs::File::open(manual).map_err(|source| Error::Io {
        path: manual.to_path_buf(),
        source,
    })?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut entries = Vec::new();
    for entry in archive.entries().map_err(|source| Error::Io {
        path: manual.to_path_buf(),
        source,
    })? {
        let mut entry = entry.map_err(|source| Error::Io {
            path: manual.to_path_buf(),
            source,
        })?;
        let path = entry
            .path()
            .map_err(|source| Error::Io {
                path: manual.to_path_buf(),
                source,
            })?
            .to_string_lossy()
            .into_owned();
        if !path.contains("/systemd/") || !(path.ends_with(".service") || path.ends_with(".timer"))
        {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|source| Error::Io {
            path: manual.to_path_buf(),
            source,
        })?;
        entries.push((path, bytes));
    }
    Ok(zerodeck_protocol::units_digest(entries))
}

impl DescriptorInput {
    /// Builds the signed descriptor document.
    pub fn descriptor(&self) -> Result<PreviewDescriptor, Error> {
        if self.pr == 0
            || self.run_id == 0
            || self.run_attempt == 0
            || self.artifact_id == 0
            || self.head_sha.len() != 40
            || self.tested_sha.len() != 40
            || self.base_sha.len() != 40
            || self.managed.digest.len() != 64
            || self.managed.size == 0
            || self.build_id.is_empty()
            || semver::Version::parse(&self.version).is_err()
        {
            return Err(Error::Preview(
                "descriptor identity fields are invalid".to_owned(),
            ));
        }
        let assets = match self.scope {
            PreviewScope::Managed => None,
            PreviewScope::Full => Some(PreviewAssets {
                managed: self.managed.clone(),
                manual: self.manual.clone().ok_or_else(|| {
                    Error::Preview("full preview requires a manual asset".to_owned())
                })?,
                installer: self.installer.clone().ok_or_else(|| {
                    Error::Preview("full preview requires an installer asset".to_owned())
                })?,
                recover: self.recover.clone().ok_or_else(|| {
                    Error::Preview("full preview requires a recover asset".to_owned())
                })?,
                units: self.units.clone().ok_or_else(|| {
                    Error::Preview("full preview requires a units digest".to_owned())
                })?,
            }),
        };
        let schema = match self.scope {
            PreviewScope::Managed => zerodeck_protocol::PREVIEW_DESCRIPTOR_SCHEMA_V1,
            PreviewScope::Full => PREVIEW_DESCRIPTOR_SCHEMA_V2,
        };
        Ok(PreviewDescriptor {
            schema,
            pr: self.pr,
            head_sha: self.head_sha.clone(),
            tested_sha: self.tested_sha.clone(),
            base_sha: self.base_sha.clone(),
            run_id: self.run_id,
            run_attempt: self.run_attempt,
            artifact_id: self.artifact_id,
            scope: self.scope,
            version: self.version.clone(),
            build_id: self.build_id.clone(),
            digest: self.managed.digest.clone(),
            size: self.managed.size,
            assets,
            qualification: self.qualification.clone(),
            expires: self.expires,
        })
    }
}

/// Writes a signed index (`previews.json` + `previews.json.sig`).
pub fn write_signed_index(index: &PreviewIndex, key: &Path, output: &Path) -> Result<(), Error> {
    index.validate(0, 0).map_err(Error::Preview)?;
    crate::util::write_json(output, index)?;
    crate::channel::sign_document(output, key)?;
    Ok(())
}

/// Verifies the detached signature and the monotonic index contract.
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
    index
        .validate(sequence_floor, now)
        .map_err(Error::Preview)?;
    Ok(index)
}

fn read_signing_key(key: &Path) -> Result<ed25519_dalek::SigningKey, Error> {
    use ed25519_dalek::pkcs8::DecodePrivateKey as _;
    let pem = std::fs::read_to_string(key).map_err(|source| Error::Io {
        path: key.to_path_buf(),
        source,
    })?;
    let der = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<String>();
    let der = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, der)
        .map_err(|error| Error::Channel(format!("invalid PEM key: {error}")))?;
    ed25519_dalek::SigningKey::from_pkcs8_der(&der)
        .map_err(|error| Error::Channel(format!("invalid PKCS#8 key: {error}")))
}

/// Builds a `{schema, keys}` trusted-root document from the publisher's signing key.
pub fn keyring_from_signing_key(key: &Path) -> Result<Vec<u8>, Error> {
    let signing = read_signing_key(key)?;
    let public = signing.verifying_key().to_bytes();
    Ok(format!(r#"{{"schema":1,"keys":["{}"]}}"#, hex::encode(public)).into_bytes())
}

/// Verifies a descriptor document with the detached signature produced by `sign_document`.
pub fn verify_descriptor_with_key(
    document: &Path,
    signature: &Path,
    key: &Path,
    now: u64,
) -> Result<PreviewDescriptor, Error> {
    let document_bytes = std::fs::read(document).map_err(|source| Error::Io {
        path: document.to_path_buf(),
        source,
    })?;
    let signature_bytes = std::fs::read(signature).map_err(|source| Error::Io {
        path: signature.to_path_buf(),
        source,
    })?;
    let signing = read_signing_key(key)?;
    let signature = hex::decode(String::from_utf8_lossy(&signature_bytes).trim())
        .map_err(|error| Error::Preview(format!("invalid descriptor signature hex: {error}")))?;
    let signature: [u8; 64] = signature
        .try_into()
        .map_err(|_| Error::Preview("descriptor signature is not 64 bytes".to_owned()))?;
    let signature = Signature::from_bytes(&signature);
    if signing
        .verifying_key()
        .verify_strict(&document_bytes, &signature)
        .is_err()
    {
        return Err(Error::Preview(
            "the preview key does not verify the descriptor".to_owned(),
        ));
    }
    let descriptor: PreviewDescriptor = serde_json::from_slice(&document_bytes)?;
    if descriptor.schema != PREVIEW_DESCRIPTOR_SCHEMA_V2
        && descriptor.schema != zerodeck_protocol::PREVIEW_DESCRIPTOR_SCHEMA_V1
    {
        return Err(Error::Preview(
            "unsupported preview descriptor schema".to_owned(),
        ));
    }
    if descriptor.pr == 0
        || descriptor.run_id == 0
        || descriptor.run_attempt == 0
        || descriptor.artifact_id == 0
        || descriptor.tested_sha.len() != 40
        || descriptor.digest.len() != 64
        || descriptor.size == 0
        || descriptor.expires <= now
        || descriptor.build_id.is_empty()
    {
        return Err(Error::Preview(
            "preview descriptor identity is incomplete".to_owned(),
        ));
    }
    if descriptor.scope == PreviewScope::Full && descriptor.assets.is_none() {
        return Err(Error::Preview(
            "full preview descriptor has no asset table".to_owned(),
        ));
    }
    if let Some(assets) = &descriptor.assets {
        for asset in [
            &assets.managed,
            &assets.manual,
            &assets.installer,
            &assets.recover,
        ] {
            if asset.name.is_empty()
                || asset.name.contains('/')
                || asset.digest.len() != 64
                || asset.size == 0
            {
                return Err(Error::Preview(format!(
                    "preview descriptor asset `{}` is invalid",
                    asset.name
                )));
            }
        }
    }
    Ok(descriptor)
}

/// Reads and verifies a signed preview index with the publisher's key.
pub fn verify_index_with_key(index: &Path, key: &Path) -> Result<PreviewIndex, Error> {
    let document = std::fs::read(index).map_err(|source| Error::Io {
        path: index.to_path_buf(),
        source,
    })?;
    let signature_path = PathBuf::from(format!("{}.sig", index.display()));
    let signature = std::fs::read(&signature_path).map_err(|source| Error::Io {
        path: signature_path,
        source,
    })?;
    let keyring = keyring_from_signing_key(key)?;
    verify_signed_index(&document, &signature, &keyring, 0, 0)
}

/// Builds an index entry from a descriptor.
#[must_use]
pub fn index_entry(
    descriptor: &PreviewDescriptor,
    managed_name: String,
    tag: String,
    release_id: u64,
    descriptor_name: String,
    signature_name: String,
) -> PreviewIndexEntry {
    PreviewIndexEntry {
        pr: descriptor.pr,
        tag,
        release_id,
        scope: descriptor.scope,
        tested_sha: descriptor.tested_sha.clone(),
        digest: descriptor.digest.clone(),
        size: descriptor.size,
        managed: managed_name,
        manual: descriptor
            .assets
            .as_ref()
            .map(|assets| assets.manual.name.clone()),
        installer: descriptor
            .assets
            .as_ref()
            .map(|assets| assets.installer.name.clone()),
        recover: descriptor
            .assets
            .as_ref()
            .map(|assets| assets.recover.name.clone()),
        descriptor: descriptor_name,
        descriptor_signature: signature_name,
        expires: descriptor.expires,
    }
}

/// Updates or inserts an entry, keeping the index monotonic and idempotent for the same digest.
pub fn upsert_entry(
    index: &mut PreviewIndex,
    entry: PreviewIndexEntry,
    sequence: u64,
    expires: u64,
) -> bool {
    if let Some(existing) = index
        .entries
        .iter_mut()
        .find(|existing| existing.pr == entry.pr && existing.digest == entry.digest)
    {
        if *existing == entry {
            return false;
        }
        *existing = entry;
    } else {
        index.entries.push(entry);
    }
    index.schema = PREVIEW_INDEX_SCHEMA;
    index.sequence = index.sequence.max(sequence);
    index.expires = index.expires.max(expires);
    true
}

#[cfg(test)]
mod tests {
    use super::{
        DescriptorInput, PreviewIndex, PreviewIndexEntry, PreviewScope, asset, units_digest,
        upsert_entry, verify_descriptor_with_key, verify_index_with_key, write_signed_index,
    };
    use crate::preview_publish::{PreviewPrepareOptions, prepare};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};

    struct Temp(PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-preview-{label}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn archive(path: &Path) {
        let encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(path).expect("file"),
            flate2::Compression::default(),
        );
        let mut builder = tar::Builder::new(encoder);
        for (name, bytes) in [
            ("wrapper/systemd/zerodeck.service", b"[Unit]\n".as_slice()),
            (
                "wrapper/systemd/zerodeck-check.timer",
                b"[Timer]\n".as_slice(),
            ),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, name, bytes)
                .expect("append");
        }
        builder.into_inner().expect("tar").finish().expect("gzip");
    }

    fn key(path: &Path) {
        use base64::Engine as _;
        use ed25519_dalek::pkcs8::EncodePrivateKey as _;
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let der = signing.to_pkcs8_der().expect("der");
        let encoded = base64::engine::general_purpose::STANDARD.encode(der.as_bytes());
        let mut pem = String::from("-----BEGIN PRIVATE KEY-----\n");
        for chunk in encoded.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(chunk).expect("base64"));
            pem.push('\n');
        }
        pem.push_str("-----END PRIVATE KEY-----\n");
        std::fs::write(path, pem).expect("key");
    }

    #[test]
    fn prepare_builds_a_schema_two_full_descriptor_and_signature() {
        let temp = Temp::new("prepare");
        let managed = temp.0.join("managed.tar.gz");
        std::fs::write(&managed, b"managed").expect("managed");
        let manual = temp.0.join("manual.tar.gz");
        archive(&manual);
        let installer = temp.0.join("installer");
        std::fs::write(&installer, b"installer").expect("installer");
        let recover = temp.0.join("recover");
        std::fs::write(&recover, b"recover").expect("recover");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let input = DescriptorInput {
            pr: 7,
            head_sha: "a".repeat(40),
            tested_sha: "b".repeat(40),
            base_sha: "c".repeat(40),
            run_id: 9,
            run_attempt: 1,
            artifact_id: 10,
            scope: PreviewScope::Full,
            version: "0.1.7".to_owned(),
            build_id: "build".to_owned(),
            managed: asset(&managed).expect("asset"),
            manual: Some(asset(&manual).expect("asset")),
            installer: Some(asset(&installer).expect("asset")),
            recover: Some(asset(&recover).expect("asset")),
            units: Some(units_digest(&manual).expect("units")),
            qualification: None,
            expires: 4_000_000_000,
        };
        let input_path = temp.0.join("input.json");
        crate::util::write_json(&input_path, &input).expect("input");
        let output = temp.0.join("descriptor.json");
        let outcome = prepare(&PreviewPrepareOptions {
            input: input_path,
            key: key_path,
            output: output.clone(),
        })
        .expect("prepare");
        assert_eq!(outcome.tag, "preview-pr-7-run-9-attempt-1");
        let descriptor: zerodeck_protocol::PreviewDescriptor =
            crate::util::read_json(&output).expect("descriptor");
        assert_eq!(descriptor.schema, 2);
        assert!(descriptor.assets.is_some());
        assert!(outcome.signature.is_file());
    }

    fn entry(digest: &str) -> PreviewIndexEntry {
        PreviewIndexEntry {
            pr: 7,
            tag: "preview-pr-7-run-9-attempt-1".to_owned(),
            release_id: 1,
            scope: PreviewScope::Managed,
            tested_sha: "b".repeat(40),
            digest: digest.to_owned(),
            size: 1,
            managed: "managed.tar.gz".to_owned(),
            manual: None,
            installer: None,
            recover: None,
            descriptor: "descriptor.json".to_owned(),
            descriptor_signature: "descriptor.json.sig".to_owned(),
            expires: 4_000_000_000,
        }
    }

    #[test]
    fn index_upsert_is_idempotent_and_rejects_replay_expiry_and_revocation() {
        let mut index = PreviewIndex {
            schema: 1,
            sequence: 1,
            expires: 4_000_000_000,
            revocations: Vec::new(),
            entries: Vec::new(),
        };
        assert!(upsert_entry(
            &mut index,
            entry("a".repeat(64).as_str()),
            2,
            4_000_000_001
        ));
        assert!(!upsert_entry(
            &mut index,
            entry("a".repeat(64).as_str()),
            2,
            4_000_000_001
        ));
        assert_eq!(index.entries.len(), 1);
        assert_eq!(index.sequence, 2);
        assert!(index.validate(0, 1).is_ok());
        assert!(index.validate(3, 1).is_err());
        let mut revoked = index.clone();
        revoked.revocations.push(format!("7/{}", "a".repeat(64)));
        assert!(revoked.validate(0, 1).is_ok());
        let mut expired = index;
        expired.expires = 1;
        assert!(expired.validate(0, 2).is_err());
    }

    #[test]
    fn signed_index_and_descriptor_are_verified_before_merge() {
        let temp = Temp::new("verify-before-merge");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let index = PreviewIndex {
            schema: 1,
            sequence: 3,
            expires: 4_000_000_000,
            revocations: vec![format!("7/{}", "a".repeat(64))],
            entries: vec![entry(&"a".repeat(64))],
        };
        let output = temp.0.join("previews.json");
        write_signed_index(&index, &key_path, &output).expect("write");
        let verified = verify_index_with_key(&output, &key_path).expect("verified");
        assert_eq!(verified, index);
        let mut tampered = index.clone();
        tampered.sequence = 4;
        std::fs::write(&output, serde_json::to_vec(&tampered).expect("json")).expect("tamper");
        assert!(verify_index_with_key(&output, &key_path).is_err());
    }

    #[test]
    fn descriptor_signature_is_verified_before_publication() {
        let temp = Temp::new("descriptor-verify");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let managed = temp.0.join("managed.tar.gz");
        std::fs::write(&managed, b"managed").expect("managed");
        let input = temp.0.join("input.json");
        let descriptor = DescriptorInput {
            pr: 7,
            head_sha: "a".repeat(40),
            tested_sha: "b".repeat(40),
            base_sha: "c".repeat(40),
            run_id: 42,
            run_attempt: 1,
            artifact_id: 9,
            scope: PreviewScope::Managed,
            version: "0.1.7".to_owned(),
            build_id: "build".to_owned(),
            managed: asset(&managed).expect("asset"),
            manual: None,
            installer: None,
            recover: None,
            units: None,
            qualification: None,
            expires: 4_000_000_000,
        };
        std::fs::write(&input, serde_json::to_vec(&descriptor).expect("json")).expect("input");
        let outcome = prepare(&PreviewPrepareOptions {
            input,
            key: key_path.clone(),
            output: temp.0.join("descriptor.json"),
        })
        .expect("prepare");
        let now = 1_800_000_000;
        let verified =
            verify_descriptor_with_key(&outcome.descriptor, &outcome.signature, &key_path, now)
                .expect("verified");
        assert_eq!(verified.pr, 7);
        let mut tampered = std::fs::read(&outcome.descriptor).expect("read");
        tampered.push(b' ');
        std::fs::write(&outcome.descriptor, tampered).expect("tamper");
        assert!(
            verify_descriptor_with_key(&outcome.descriptor, &outcome.signature, &key_path, now)
                .is_err()
        );
    }

    #[test]
    fn revoke_requires_the_verified_index_and_preserves_history() {
        let temp = Temp::new("revoke");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let index = PreviewIndex {
            schema: 1,
            sequence: 3,
            expires: 4_000_000_000,
            revocations: Vec::new(),
            entries: vec![entry(&"a".repeat(64))],
        };
        let path = temp.0.join("previews.json");
        write_signed_index(&index, &key_path, &path).expect("write");
        let output = temp.0.join("revoked.json");
        assert!(
            crate::preview_publish::revoke(&path, 7, &"a".repeat(64), &key_path, &output, 3,)
                .expect("revoke")
        );
        let revoked = verify_index_with_key(&output, &key_path).expect("verified");
        assert_eq!(revoked.sequence, 4);
        assert_eq!(revoked.entries, index.entries);
        assert_eq!(revoked.revocations, vec![format!("7/{}", "a".repeat(64))]);
    }

    #[test]
    fn an_index_write_failure_does_not_leave_a_selectable_index() {
        let temp = Temp::new("index-failure");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let index = PreviewIndex {
            schema: 1,
            sequence: 1,
            expires: 4_000_000_000,
            revocations: Vec::new(),
            entries: vec![entry(&"a".repeat(64))],
        };
        let output = temp.0.join("output");
        std::fs::create_dir(&output).expect("directory");
        let error = write_signed_index(&index, &key_path, &output).expect_err("write failure");
        assert!(!output.join("previews.json").exists(), "{error}");
        let _ = std::io::stdout().flush();
    }
}
