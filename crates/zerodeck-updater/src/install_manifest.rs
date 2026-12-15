//! Signed install-manifest verification and planning.
//!
//! The installer verifies the detached signature over the exact manifest bytes, then bounds every
//! field before downloading anything. This is a typed, shared implementation of the checks that
//! previously lived only in shell and embedded Python.

use std::path::Path;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::catalog::{parse_trusted_keys, signature_matches};
use crate::{Channel, UpdateError};

/// Only install-manifest schema this build accepts.
pub const INSTALL_MANIFEST_SCHEMA: u32 = 1;
/// Exact-release descriptor schema.
pub const EXACT_INSTALL_DESCRIPTOR_SCHEMA: u32 = 1;
/// Largest manifest document accepted; it is small JSON.
pub const MAX_INSTALL_MANIFEST_BYTES: usize = 1024 * 1024;
/// Largest release asset accepted, matching the managed archive budget.
pub const MAX_INSTALL_ASSET_BYTES: u64 = 512 * 1024 * 1024;
/// Extra room for extraction, staging and filesystem overhead.
const INSTALL_OVERHEAD_BYTES: u64 = 64 * 1024 * 1024;

/// One release archive bound to the signed manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallAsset {
    /// Archive file name; never a path.
    pub name: String,
    /// Lowercase SHA-256 of the exact bytes.
    pub digest: String,
    /// Exact archive length.
    pub size: u64,
}

/// Signed description of the archives an installer may execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallManifest {
    pub schema: u32,
    pub channel: String,
    pub sequence: u64,
    pub expires: u64,
    pub version: String,
    pub build_id: String,
    pub tag: String,
    pub manual: InstallAsset,
    pub managed: InstallAsset,
}

/// Validated, bounded plan for one installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallPlan {
    pub channel: Channel,
    pub version: Version,
    pub build_id: String,
    pub tag: String,
    pub manual: InstallAsset,
    pub managed: InstallAsset,
    pub download_bytes: u64,
    pub required_disk_bytes: u64,
}

impl InstallManifest {
    fn validate(
        &self,
        channel: Channel,
        now: u64,
        sequence_floor: Option<u64>,
    ) -> Result<Version, UpdateError> {
        if self.schema != INSTALL_MANIFEST_SCHEMA {
            return Err(rejected(format!(
                "install manifest schema is {}",
                self.schema
            )));
        }
        if self.channel != channel.as_str() {
            return Err(rejected(format!(
                "install manifest is for channel `{}`, not `{}`",
                self.channel,
                channel.as_str()
            )));
        }
        if self.expires <= now {
            return Err(rejected("install manifest is expired"));
        }
        if let Some(floor) = sequence_floor
            && self.sequence < floor
        {
            return Err(rejected(format!(
                "install manifest sequence {} is below the verified floor {floor}",
                self.sequence
            )));
        }
        let version = Version::parse(&self.version)
            .map_err(|error| rejected(format!("install manifest version: {error}")))?;
        if self.tag != format!("v{version}") {
            return Err(rejected(
                "install manifest tag does not match its version".to_owned(),
            ));
        }
        validate_build_id(&self.build_id)?;
        validate_asset("manual", &self.manual)?;
        validate_asset("managed", &self.managed)?;
        Ok(version)
    }
}

fn validate_build_id(build_id: &str) -> Result<(), UpdateError> {
    if build_id.is_empty() || build_id.len() > 200 || build_id.chars().any(char::is_control) {
        return Err(rejected(
            "install manifest build id is empty or unsafe".to_owned(),
        ));
    }
    Ok(())
}

fn validate_asset(label: &str, asset: &InstallAsset) -> Result<(), UpdateError> {
    let name = &asset.name;
    if name.is_empty()
        || name.len() > 255
        || name.contains("..")
        || name.contains('/')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(rejected(format!(
            "install manifest {label} name is not a plain file name"
        )));
    }
    if asset.digest.len() != 64
        || !asset
            .digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(rejected(format!(
            "install manifest {label} digest is not a lowercase SHA-256"
        )));
    }
    if asset.size == 0 || asset.size > MAX_INSTALL_ASSET_BYTES {
        return Err(rejected(format!(
            "install manifest {label} size {} is outside 1..={MAX_INSTALL_ASSET_BYTES}",
            asset.size
        )));
    }
    Ok(())
}

/// Verifies the detached signature over the exact bytes and validates every field.
///
/// # Errors
///
/// Fails closed on an oversized document, an untrusted signature, malformed JSON, a wrong
/// schema/channel, an expired manifest, a sequence below the floor or an unsafe asset.
pub fn verify_install_manifest(
    document: &[u8],
    signature_hex: &[u8],
    keys_document: &[u8],
    channel: Channel,
    now: u64,
    sequence_floor: Option<u64>,
) -> Result<InstallManifest, UpdateError> {
    if document.len() > MAX_INSTALL_MANIFEST_BYTES {
        return Err(rejected(
            "install manifest is larger than the accepted maximum".to_owned(),
        ));
    }
    let keys = parse_trusted_keys(keys_document)?;
    // Verify before interpreting any field, so an unsigned document cannot steer validation.
    if !signature_matches(&keys, document, signature_hex) {
        return Err(rejected(
            "install manifest signature is not trusted".to_owned(),
        ));
    }
    let manifest: InstallManifest = serde_json::from_slice(document)
        .map_err(|error| rejected(format!("malformed install manifest: {error}")))?;
    manifest.validate(channel, now, sequence_floor)?;
    Ok(manifest)
}

/// Release-specific installer descriptor from `channels/releases/<tag>/install-release.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExactInstallDescriptor {
    pub schema: u32,
    pub tag: String,
    pub version: String,
    pub build_id: String,
    #[serde(default)]
    pub source_sha: String,
    pub expires: u64,
    #[serde(default)]
    pub sequence: u64,
    pub manual: InstallAsset,
    pub managed: InstallAsset,
    pub installer: InstallAsset,
    pub launcher: InstallAsset,
    pub helper: InstallAsset,
}

/// Verifies an exact-release descriptor from files.
pub fn verify_exact_descriptor_files(
    descriptor: &Path,
    signature: &Path,
    keys: &Path,
    expected_tag: &str,
    now: u64,
    sequence_floor: Option<u64>,
) -> Result<ExactInstallDescriptor, UpdateError> {
    let document = read_bounded(descriptor, MAX_INSTALL_MANIFEST_BYTES)?;
    let signature = read_bounded(signature, 1024)?;
    let keys = read_bounded(keys, MAX_INSTALL_MANIFEST_BYTES)?;
    let keys = crate::catalog::parse_trusted_keys(&keys)?;
    if !crate::catalog::signature_matches(&keys, &document, &signature) {
        return Err(rejected(
            "exact release descriptor signature is not trusted".to_owned(),
        ));
    }
    let descriptor: ExactInstallDescriptor = serde_json::from_slice(&document)
        .map_err(|error| rejected(format!("malformed exact release descriptor: {error}")))?;
    descriptor.validate(now, sequence_floor)?;
    if descriptor.tag != expected_tag {
        return Err(rejected(format!(
            "exact release descriptor is for {}, not {expected_tag}",
            descriptor.tag
        )));
    }
    Ok(descriptor)
}

impl ExactInstallDescriptor {
    fn validate(&self, now: u64, sequence_floor: Option<u64>) -> Result<(), UpdateError> {
        if self.schema != INSTALL_MANIFEST_SCHEMA {
            return Err(rejected(format!(
                "exact release descriptor schema is {}",
                self.schema
            )));
        }
        if self.expires <= now {
            return Err(rejected("exact release descriptor is expired".to_owned()));
        }
        if let Some(floor) = sequence_floor
            && self.sequence < floor
        {
            return Err(rejected(format!(
                "exact release descriptor sequence {} is below the floor {floor}",
                self.sequence
            )));
        }
        let version = Version::parse(&self.version)
            .map_err(|error| rejected(format!("exact release version: {error}")))?;
        if self.tag != format!("v{version}") {
            return Err(rejected(
                "exact release tag does not match its version".to_owned(),
            ));
        }
        validate_build_id(&self.build_id)?;
        for (label, asset) in [
            ("manual", &self.manual),
            ("managed", &self.managed),
            ("installer", &self.installer),
            ("launcher", &self.launcher),
            ("helper", &self.helper),
        ] {
            validate_asset(label, asset)?;
        }
        Ok(())
    }
}

/// Plans an exact-version install without downloading or mutating.
pub fn plan_exact_install(
    descriptor: &ExactInstallDescriptor,
    installed: Option<&Version>,
    free_bytes: u64,
    now: u64,
    sequence_floor: Option<u64>,
    allow_downgrade: bool,
) -> Result<InstallPlan, UpdateError> {
    descriptor.validate(now, sequence_floor)?;
    let version = Version::parse(&descriptor.version)
        .map_err(|error| rejected(format!("exact release version: {error}")))?;
    if !allow_downgrade
        && let Some(installed) = installed
        && installed > &version
    {
        return Err(UpdateError::DowngradeRejected {
            installed: installed.clone(),
            candidate: version,
        });
    }
    let download_bytes = descriptor
        .manual
        .size
        .checked_add(descriptor.managed.size)
        .ok_or_else(|| rejected("exact release asset sizes overflow".to_owned()))?;
    let required_disk_bytes = download_bytes
        .checked_add(INSTALL_OVERHEAD_BYTES)
        .ok_or_else(|| rejected("exact release disk requirement overflows".to_owned()))?;
    if free_bytes < required_disk_bytes {
        return Err(rejected(format!(
            "not enough free space: need {required_disk_bytes} bytes, have {free_bytes}"
        )));
    }
    Ok(InstallPlan {
        channel: if version.pre.is_empty() {
            Channel::Stable
        } else {
            Channel::Beta
        },
        version,
        build_id: descriptor.build_id.clone(),
        tag: descriptor.tag.clone(),
        manual: descriptor.manual.clone(),
        managed: descriptor.managed.clone(),
        download_bytes,
        required_disk_bytes,
    })
}

/// Verifies a manifest from files.
///
/// # Errors
///
/// Same as [`verify_install_manifest`], plus file I/O errors.
pub fn verify_install_manifest_files(
    manifest: &Path,
    signature: &Path,
    keys: &Path,
    channel: Channel,
    now: u64,
    sequence_floor: Option<u64>,
) -> Result<InstallManifest, UpdateError> {
    let document = read_bounded(manifest, MAX_INSTALL_MANIFEST_BYTES)?;
    let signature = read_bounded(signature, 1024)?;
    let keys = read_bounded(keys, MAX_INSTALL_MANIFEST_BYTES)?;
    verify_install_manifest(&document, &signature, &keys, channel, now, sequence_floor)
}

fn read_bounded(path: &Path, maximum: usize) -> Result<Vec<u8>, UpdateError> {
    let metadata = std::fs::metadata(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > maximum as u64 {
        return Err(rejected(format!(
            "{} is larger than the accepted maximum",
            path.display()
        )));
    }
    std::fs::read(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Plans an install without downloading or mutating anything.
///
/// # Errors
///
/// Fails when the manifest would downgrade an installed generation or the free space is short.
pub fn plan_install(
    manifest: &InstallManifest,
    installed: Option<&Version>,
    free_bytes: u64,
    sequence_floor: Option<u64>,
    now: u64,
) -> Result<InstallPlan, UpdateError> {
    let channel = Channel::parse(&manifest.channel)
        .ok_or_else(|| rejected("install manifest channel is unknown".to_owned()))?;
    let version = manifest.validate(channel, now, sequence_floor)?;
    if let Some(installed) = installed
        && installed > &version
    {
        return Err(UpdateError::DowngradeRejected {
            installed: installed.clone(),
            candidate: version,
        });
    }
    let download_bytes = manifest
        .manual
        .size
        .checked_add(manifest.managed.size)
        .ok_or_else(|| rejected("install manifest asset sizes overflow".to_owned()))?;
    let required_disk_bytes = download_bytes
        .checked_add(INSTALL_OVERHEAD_BYTES)
        .ok_or_else(|| rejected("install disk requirement overflows".to_owned()))?;
    if free_bytes < required_disk_bytes {
        return Err(rejected(format!(
            "not enough free space: need {required_disk_bytes} bytes, have {free_bytes}"
        )));
    }
    Ok(InstallPlan {
        channel,
        version,
        build_id: manifest.build_id.clone(),
        tag: manifest.tag.clone(),
        manual: manifest.manual.clone(),
        managed: manifest.managed.clone(),
        download_bytes,
        required_disk_bytes,
    })
}

fn rejected(reason: impl Into<String>) -> UpdateError {
    UpdateError::InstallRejected(reason.into())
}

#[cfg(test)]
mod tests {
    use super::{
        INSTALL_MANIFEST_SCHEMA, InstallAsset, InstallManifest, plan_install,
        verify_install_manifest,
    };
    use crate::{Channel, UpdateError};
    use ed25519_dalek::{Signer, SigningKey};

    fn asset(name: &str, size: u64) -> InstallAsset {
        InstallAsset {
            name: name.to_owned(),
            digest: "a".repeat(64),
            size,
        }
    }

    fn manifest() -> InstallManifest {
        InstallManifest {
            schema: INSTALL_MANIFEST_SCHEMA,
            channel: "stable".to_owned(),
            sequence: 10,
            expires: 4_000_000_000,
            version: "0.1.4".to_owned(),
            build_id: "v0.1.4-deadbeef".to_owned(),
            tag: "v0.1.4".to_owned(),
            manual: asset("zerodeck-v0.1.4-linux-x86_64.tar.gz", 10),
            managed: asset("zerodeck-v0.1.4-linux-x86_64.managed.tar.gz", 20),
        }
    }

    fn signed(manifest: &InstallManifest) -> (Vec<u8>, Vec<u8>) {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let document = serde_json::to_vec(manifest).expect("json");
        let signature = key.sign(&document);
        let keys = serde_json::json!({
            "keys": [hex::encode(key.verifying_key().to_bytes())]
        })
        .to_string();
        (
            hex::encode(signature.to_bytes()).into_bytes(),
            keys.into_bytes(),
        )
    }

    fn verify(manifest: &InstallManifest) -> Result<InstallManifest, UpdateError> {
        let (signature, keys) = signed(manifest);
        let document = serde_json::to_vec(manifest).expect("json");
        verify_install_manifest(
            &document,
            &signature,
            &keys,
            Channel::Stable,
            1_700_000_000,
            Some(1),
        )
    }

    #[test]
    fn accepts_a_valid_signed_manifest() {
        assert_eq!(verify(&manifest()).expect("valid"), manifest());
    }

    #[test]
    fn exact_release_descriptor_binds_one_tag_and_plans() {
        use super::{ExactInstallDescriptor, plan_exact_install};
        let descriptor = ExactInstallDescriptor {
            schema: 1,
            tag: "v0.1.7".to_owned(),
            version: "0.1.7".to_owned(),
            build_id: "v0.1.7-deadbeef".to_owned(),
            source_sha: "a".repeat(40),
            expires: 4_000_000_000,
            sequence: 10,
            manual: asset("zerodeck-v0.1.7-linux-x86_64.tar.gz", 10),
            managed: asset("zerodeck-v0.1.7-linux-x86_64.managed.tar.gz", 20),
            installer: asset("zerodeck-install-linux-x86_64", 5),
            launcher: asset("ZeroDeck-Install.desktop", 5),
            helper: asset("zerodeck-install-linux-x86_64", 5),
        };
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let document = serde_json::to_vec(&descriptor).expect("json");
        let signature = hex::encode(key.sign(&document).to_bytes());
        let keys = serde_json::json!({
            "keys": [hex::encode(key.verifying_key().to_bytes())]
        });
        let directory =
            std::env::temp_dir().join(format!("zerodeck-exact-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        let descriptor_path = directory.join("install-release.json");
        let signature_path = directory.join("install-release.json.sig");
        let keys_path = directory.join("keys.json");
        std::fs::write(&descriptor_path, &document).expect("descriptor");
        std::fs::write(&signature_path, signature).expect("signature");
        std::fs::write(&keys_path, keys.to_string()).expect("keys");
        let verified = super::verify_exact_descriptor_files(
            &descriptor_path,
            &signature_path,
            &keys_path,
            "v0.1.7",
            1_700_000_000,
            Some(1),
        )
        .expect("verified");
        let plan = plan_exact_install(
            &verified,
            None,
            1_000_000_000,
            1_700_000_000,
            Some(1),
            false,
        )
        .expect("plan");
        assert_eq!(plan.tag, "v0.1.7");
        assert_eq!(plan.version.to_string(), "0.1.7");
        let installed = semver::Version::parse("0.2.0").expect("version");
        assert!(matches!(
            plan_exact_install(
                &verified,
                Some(&installed),
                1_000_000_000,
                1_700_000_000,
                Some(1),
                false,
            ),
            Err(UpdateError::DowngradeRejected { .. })
        ));
        plan_exact_install(
            &verified,
            Some(&installed),
            1_000_000_000,
            1_700_000_000,
            Some(1),
            true,
        )
        .expect("an explicit exact switch may downgrade");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn exact_release_descriptor_rejects_a_different_requested_tag() {
        use super::ExactInstallDescriptor;
        let descriptor = ExactInstallDescriptor {
            schema: 1,
            tag: "v0.1.7".to_owned(),
            version: "0.1.7".to_owned(),
            build_id: "v0.1.7-deadbeef".to_owned(),
            source_sha: "a".repeat(40),
            expires: 4_000_000_000,
            sequence: 10,
            manual: asset("zerodeck-v0.1.7-linux-x86_64.tar.gz", 10),
            managed: asset("zerodeck-v0.1.7-linux-x86_64.managed.tar.gz", 20),
            installer: asset("zerodeck-install-linux-x86_64", 5),
            launcher: asset("ZeroDeck-Install.desktop", 5),
            helper: asset("zerodeck-install-linux-x86_64", 5),
        };
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let document = serde_json::to_vec(&descriptor).expect("json");
        let signature = hex::encode(key.sign(&document).to_bytes());
        let keys = serde_json::json!({
            "keys": [hex::encode(key.verifying_key().to_bytes())]
        });
        let directory =
            std::env::temp_dir().join(format!("zerodeck-exact-tag-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        let descriptor_path = directory.join("install-release.json");
        let signature_path = directory.join("install-release.json.sig");
        let keys_path = directory.join("keys.json");
        std::fs::write(&descriptor_path, &document).expect("descriptor");
        std::fs::write(&signature_path, signature).expect("signature");
        std::fs::write(&keys_path, keys.to_string()).expect("keys");
        let error = super::verify_exact_descriptor_files(
            &descriptor_path,
            &signature_path,
            &keys_path,
            "v0.1.8",
            1_700_000_000,
            Some(1),
        )
        .expect_err("a descriptor from another tag must be rejected");
        assert!(matches!(error, UpdateError::InstallRejected(_)));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_a_modified_document() {
        let manifest = manifest();
        let (signature, keys) = signed(&manifest);
        let mut document = serde_json::to_vec(&manifest).expect("json");
        document[0] ^= 1;
        assert!(matches!(
            verify_install_manifest(
                &document,
                &signature,
                &keys,
                Channel::Stable,
                1_700_000_000,
                None
            ),
            Err(UpdateError::InstallRejected(_))
        ));
    }

    #[test]
    fn rejects_expiry_channel_and_sequence_regressions() {
        let mut expired = manifest();
        expired.expires = 1;
        assert!(verify(&expired).is_err());

        let mut wrong_channel = manifest();
        wrong_channel.channel = "testing".to_owned();
        assert!(verify(&wrong_channel).is_err());

        let mut old = manifest();
        old.sequence = 0;
        assert!(verify(&old).is_err());
    }

    #[test]
    fn rejects_unsafe_asset_names_and_digests() {
        for name in ["../escape.tar.gz", "a/b.tar.gz", "", "a b.tar.gz"] {
            let mut bad = manifest();
            bad.manual.name = name.to_owned();
            assert!(verify(&bad).is_err(), "{name}");
        }
        let mut bad = manifest();
        bad.managed.digest = "A".repeat(64);
        assert!(verify(&bad).is_err());
    }

    #[test]
    fn plans_only_with_enough_space_and_no_downgrade() {
        let manifest = manifest();
        let plan = plan_install(
            &manifest,
            Some(&semver::Version::new(0, 1, 3)),
            1_000_000_000,
            Some(1),
            1_700_000_000,
        )
        .expect("plan");
        assert_eq!(plan.download_bytes, 30);
        assert!(plan.required_disk_bytes > plan.download_bytes);

        assert!(matches!(
            plan_install(&manifest, None, 1, None, 1_700_000_000),
            Err(UpdateError::InstallRejected(_))
        ));
        assert!(matches!(
            plan_install(
                &manifest,
                Some(&semver::Version::new(0, 1, 5)),
                1_000_000_000,
                None,
                1_700_000_000
            ),
            Err(UpdateError::DowngradeRejected { .. })
        ));
    }
}
