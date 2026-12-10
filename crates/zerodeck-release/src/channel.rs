//! Signed channel documents, install manifests and release-history promotion.
//!
//! The private signing key is only read by [`sign_document`], which shells out to OpenSSL with
//! `pkeyutl -sign -rawin`; document construction, identity validation and selection stay in Rust.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Error;
use crate::github::{Gh, Release};
use crate::provenance::{self, Allowlist};
use crate::tag::ReleaseTag;
use crate::util::{make_dir, sha256_file, write_json};

/// Number of seconds in a day.
const DAY: u64 = 86_400;
/// Install descriptors are valid for 180 days.
const DESCRIPTOR_LIFETIME: u64 = 180 * DAY;
/// Renew a descriptor when less than 30 days remain.
const DESCRIPTOR_RENEW: u64 = 30 * DAY;

/// One signed channel document (schema 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelDocument {
    /// Schema.
    pub schema: u32,
    /// Channel name.
    pub channel: String,
    /// Never-decreasing sequence.
    pub sequence: u64,
    /// Unix expiry.
    pub expires: u64,
    /// Release version.
    pub version: String,
    /// Managed archive digest, also the generation identity.
    pub digest: String,
    /// Managed archive size.
    pub size: u64,
    /// Build identity.
    pub build_id: String,
    /// Minimum controller version.
    pub min_updater: String,
    /// `<tag>/<asset>` target.
    pub target: String,
}

/// Signed install manifest binding both archives and the installer assets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallManifestDocument {
    /// Schema.
    pub schema: u32,
    /// Channel name.
    pub channel: String,
    /// Never-decreasing sequence.
    pub sequence: u64,
    /// Unix expiry.
    pub expires: u64,
    /// Release version.
    pub version: String,
    /// Build identity.
    pub build_id: String,
    /// Release tag.
    pub tag: String,
    /// Manual archive.
    pub manual: NamedAsset,
    /// Managed archive.
    pub managed: NamedAsset,
}

/// One named asset with digest and size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedAsset {
    /// File name.
    pub name: String,
    /// SHA-256.
    pub digest: String,
    /// Exact size.
    pub size: u64,
}

/// Signed, release-specific installer authorization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallDescriptor {
    /// Schema.
    pub schema: u32,
    /// Release tag.
    pub tag: String,
    /// Release version.
    pub version: String,
    /// Build identity.
    pub build_id: String,
    /// Source commit.
    pub source_sha: String,
    /// Unix expiry.
    pub expires: u64,
    /// Sequence (Unix time of this signing).
    pub sequence: u64,
    /// Manual archive.
    pub manual: NamedAsset,
    /// Managed archive.
    pub managed: NamedAsset,
    /// Installer script.
    pub installer: NamedAsset,
    /// Desktop launcher.
    pub launcher: NamedAsset,
    /// Rust installer helper.
    pub helper: NamedAsset,
}

/// Options for one channel signing operation.
#[derive(Debug, Clone)]
pub struct SignOptions {
    /// Managed archive.
    pub archive: PathBuf,
    /// Manual archive.
    pub manual: PathBuf,
    /// Release tag.
    pub tag: String,
    /// Channel (`stable`, `beta`, `testing`).
    pub channel: String,
    /// GitHub repository.
    pub repository: String,
    /// Source commit.
    pub source_sha: String,
    /// Sequence.
    pub sequence: u64,
    /// PEM signing key.
    pub key: PathBuf,
    /// Output directory.
    pub out: PathBuf,
    /// Minimum controller version.
    pub min_updater: Version,
    /// Validity in days.
    pub expires_days: u64,
    /// Whether a historical allowlist entry replaces qualification evidence.
    pub allow_historical: bool,
}

/// Result of signing one channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignOutcome {
    /// Written channel document.
    pub document: PathBuf,
    /// Written signature (hex).
    pub signature: PathBuf,
    /// Written install manifest.
    pub install: PathBuf,
    /// Written install signature.
    pub install_signature: PathBuf,
}

/// Signs one release into a channel after verifying archive identity and provenance.
#[allow(clippy::too_many_lines)]
pub fn sign_release(gh: &Gh, options: &SignOptions) -> Result<SignOutcome, Error> {
    if !matches!(options.channel.as_str(), "stable" | "beta" | "testing") {
        return Err(Error::Channel(
            "--channel must be stable, beta or testing".to_owned(),
        ));
    }
    let tag = ReleaseTag::parse(&options.tag)?;
    if options.channel == "stable" && tag.is_prerelease() {
        return Err(Error::Channel(
            "a prerelease cannot be signed into the stable channel".to_owned(),
        ));
    }
    if options.source_sha.len() != 40
        || !options
            .source_sha
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(Error::Channel(
            "--source-sha must be a 40-character commit".to_owned(),
        ));
    }
    if !options.archive.is_file() || !options.manual.is_file() || !options.key.is_file() {
        return Err(Error::Channel(
            "archive, manual archive or key not found".to_owned(),
        ));
    }
    let version = &tag.version;
    let managed_build = archive_build_id(&options.archive, version, true)?;
    let manual_build = archive_build_id(&options.manual, version, false)?;
    if managed_build != manual_build {
        return Err(Error::Channel(
            "manual and managed archives were not built from the same inputs".to_owned(),
        ));
    }
    let managed_digest = sha256_file(&options.archive)?;
    let managed_size = file_size(&options.archive)?;
    let manual_digest = sha256_file(&options.manual)?;
    let manual_size = file_size(&options.manual)?;

    provenance::verify_build(
        gh,
        &options.archive,
        &options.tag,
        &options.source_sha,
        &format!("refs/tags/{}", options.tag),
    )?;
    provenance::verify_build(
        gh,
        &options.manual,
        &options.tag,
        &options.source_sha,
        &format!("refs/tags/{}", options.tag),
    )?;
    let qualification_profile = match options.channel.as_str() {
        "stable" => "full",
        "beta" => "pr",
        _ => "",
    };
    if !qualification_profile.is_empty() && !options.allow_historical {
        provenance::verify_qualification(
            gh,
            &options.archive,
            &options.tag,
            &format!("refs/tags/{}", options.tag),
            qualification_profile,
        )
        .map_err(|_| {
            Error::QualificationMissing(format!(
                "no verified release-qualification/v2 evidence for {} ({managed_digest})",
                options.tag
            ))
        })?;
    }

    make_dir(&options.out)?;
    let expires = now()? + options.expires_days * DAY;
    let document = ChannelDocument {
        schema: 1,
        channel: options.channel.clone(),
        sequence: options.sequence,
        expires,
        version: version.to_string(),
        digest: managed_digest.clone(),
        size: managed_size,
        build_id: managed_build,
        min_updater: options.min_updater.to_string(),
        target: format!(
            "{}/{}",
            options.tag,
            options
                .archive
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        ),
    };
    let document_path = options.out.join(format!("{}.json", options.channel));
    write_json(&document_path, &document)?;
    let signature_path = sign_document(&document_path, &options.key)?;

    let install = InstallManifestDocument {
        schema: 1,
        channel: options.channel.clone(),
        sequence: options.sequence,
        expires,
        version: version.to_string(),
        build_id: document.build_id.clone(),
        tag: options.tag.clone(),
        manual: NamedAsset {
            name: file_name(&options.manual),
            digest: manual_digest,
            size: manual_size,
        },
        managed: NamedAsset {
            name: file_name(&options.archive),
            digest: managed_digest,
            size: managed_size,
        },
    };
    let install_path = options
        .out
        .join(format!("{}-install.json", options.channel));
    write_json(&install_path, &install)?;
    let install_signature = sign_document(&install_path, &options.key)?;
    Ok(SignOutcome {
        document: document_path,
        signature: signature_path,
        install: install_path,
        install_signature,
    })
}

/// Options for one `update-channels` run.
#[derive(Debug, Clone)]
pub struct UpdateChannelsOptions {
    /// Repository.
    pub repository: String,
    /// Channels directory.
    pub directory: PathBuf,
    /// Signing key.
    pub key: PathBuf,
    /// Historical qualification allowlist.
    pub allowlist: PathBuf,
}

/// Summary of a channel reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateChannelsOutcome {
    /// Selected stable tag, when signed.
    pub stable: Option<String>,
    /// Selected beta tag, when signed.
    pub beta: Option<String>,
    /// Selected testing tag, when signed.
    pub testing: Option<String>,
    /// Whether any document changed.
    pub changed: bool,
}

/// Reconciles the signed channel documents from immutable release history.
pub fn update_channels(
    gh: &Gh,
    options: &UpdateChannelsOptions,
) -> Result<UpdateChannelsOutcome, Error> {
    make_dir(&options.directory)?;
    let allowlist = Allowlist::load(&options.allowlist)?;
    let releases = gh.releases()?;
    let stable = select_stable(&releases);
    let beta = select_beta(&releases);
    let testing = select_testing(&releases);
    let sequence = now()?;
    let mut changed = false;
    let mut stable_signed = None;
    for tag in stable {
        match sign_from_release(gh, options, &tag, "stable", sequence, &allowlist) {
            Ok(()) => {
                stable_signed = Some(tag);
                changed = true;
                break;
            }
            Err(Error::QualificationMissing(message)) => {
                eprintln!("update-channels: {message}");
            }
            Err(error) => return Err(error),
        }
    }
    if stable_signed.is_none() {
        eprintln!(
            "update-channels: no qualified Stable release is available; leaving it unchanged"
        );
    }
    let mut beta_signed = None;
    if let Some(tag) = beta {
        match sign_from_release(gh, options, &tag, "beta", sequence, &allowlist) {
            Ok(()) => {
                beta_signed = Some(tag);
                changed = true;
            }
            Err(Error::QualificationMissing(message)) => {
                eprintln!("update-channels: {message}");
            }
            Err(error) => return Err(error),
        }
    }
    let mut testing_signed = None;
    if let Some(tag) = testing {
        sign_from_release(gh, options, &tag, "testing", sequence, &allowlist)?;
        testing_signed = Some(tag);
        changed = true;
    } else {
        eprintln!("update-channels: no published immutable release for Testing; leaving it alone");
    }
    refresh_descriptors(gh, options)?;
    Ok(UpdateChannelsOutcome {
        stable: stable_signed,
        beta: beta_signed,
        testing: testing_signed,
        changed,
    })
}

fn sign_from_release(
    gh: &Gh,
    options: &UpdateChannelsOptions,
    tag: &str,
    channel: &str,
    sequence: u64,
    allowlist: &Allowlist,
) -> Result<(), Error> {
    let release = gh
        .release_by_tag(tag)?
        .ok_or_else(|| Error::Release(format!("release {tag} disappeared")))?;
    if release.draft || !release.immutable {
        return Err(Error::Release(format!(
            "{tag} is not a published immutable release"
        )));
    }
    let work = crate::util::TempDir::new("zerodeck-channels")?;
    let managed_name = crate::assets::managed(tag, "x86_64");
    let manual_name = crate::assets::manual(tag, "x86_64");
    let managed = gh.download_release_asset(&release, &managed_name, work.path())?;
    let manual = gh.download_release_asset(&release, &manual_name, work.path())?;
    let source_sha = gh.commit_for_tag(tag)?;
    let managed_digest = sha256_file(&managed)?;
    let manual_digest = sha256_file(&manual)?;
    let historical = channel == "stable"
        && allowlist.contains(tag, &source_sha, &manual_digest, &managed_digest, "full");
    if channel == "stable" && !historical {
        provenance::verify_qualification(gh, &managed, tag, &format!("refs/tags/{tag}"), "full")?;
    }
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(options.directory.join(format!("{channel}-install.json")))
            .unwrap_or_default(),
    )
    .unwrap_or(Value::Null);
    let sequence = sequence.max(
        manifest
            .get("sequence")
            .and_then(Value::as_u64)
            .unwrap_or_default()
            .saturating_add(1),
    );
    sign_release(
        gh,
        &SignOptions {
            archive: managed.clone(),
            manual: manual.clone(),
            tag: tag.to_owned(),
            channel: channel.to_owned(),
            repository: options.repository.clone(),
            source_sha,
            sequence,
            key: options.key.clone(),
            out: options.directory.clone(),
            min_updater: Version::parse("0.1.0").expect("hard-coded SemVer"),
            expires_days: 90,
            allow_historical: historical,
        },
    )?;
    write_descriptor(gh, options, tag, &release, &managed, &manual)?;
    Ok(())
}

fn write_descriptor(
    gh: &Gh,
    options: &UpdateChannelsOptions,
    tag: &str,
    release: &Release,
    managed: &Path,
    manual: &Path,
) -> Result<(), Error> {
    let directory = options.directory.join("releases").join(tag);
    make_dir(&directory)?;
    let Some(installer) = release.asset("install.sh") else {
        eprintln!(
            "update-channels: {tag} has no installer assets; channel signed without a descriptor"
        );
        return Ok(());
    };
    let Some(launcher) = release.asset("ZeroDeck-Install.desktop") else {
        eprintln!(
            "update-channels: {tag} has no installer assets; channel signed without a descriptor"
        );
        return Ok(());
    };
    let Some(helper) = release.asset("zerodeck-install-linux-x86_64") else {
        eprintln!(
            "update-channels: {tag} has no installer assets; channel signed without a descriptor"
        );
        return Ok(());
    };
    let work = crate::util::TempDir::new("zerodeck-descriptor")?;
    let installer_path = gh.download_release_asset(release, &installer.name, work.path())?;
    let launcher_path = gh.download_release_asset(release, &launcher.name, work.path())?;
    let helper_path = gh.download_release_asset(release, &helper.name, work.path())?;
    let build_id = archive_build_id(managed, &ReleaseTag::parse(tag)?.version, true)?;
    let source_sha = gh.commit_for_tag(tag)?;
    let document = InstallDescriptor {
        schema: 1,
        tag: tag.to_owned(),
        version: ReleaseTag::parse(tag)?.version.to_string(),
        build_id,
        source_sha,
        expires: now()? + DESCRIPTOR_LIFETIME,
        sequence: now()?,
        manual: NamedAsset {
            name: file_name(manual),
            digest: sha256_file(manual)?,
            size: file_size(manual)?,
        },
        managed: NamedAsset {
            name: file_name(managed),
            digest: sha256_file(managed)?,
            size: file_size(managed)?,
        },
        installer: NamedAsset {
            name: installer.name.clone(),
            digest: sha256_file(&installer_path)?,
            size: file_size(&installer_path)?,
        },
        launcher: NamedAsset {
            name: launcher.name.clone(),
            digest: sha256_file(&launcher_path)?,
            size: file_size(&launcher_path)?,
        },
        helper: NamedAsset {
            name: helper.name.clone(),
            digest: sha256_file(&helper_path)?,
            size: file_size(&helper_path)?,
        },
    };
    let path = directory.join("install-release.json");
    write_json(&path, &document)?;
    sign_document(&path, &options.key)?;
    Ok(())
}

fn refresh_descriptors(gh: &Gh, options: &UpdateChannelsOptions) -> Result<(), Error> {
    let releases = options.directory.join("releases");
    let Ok(entries) = std::fs::read_dir(&releases) else {
        return Ok(());
    };
    let now = now()?;
    for entry in entries.flatten() {
        let path = entry.path().join("install-release.json");
        if !path.is_file() {
            continue;
        }
        let Ok(mut document) = crate::util::read_json::<InstallDescriptor>(&path) else {
            continue;
        };
        if document.expires.saturating_sub(now) > DESCRIPTOR_RENEW {
            continue;
        }
        let Ok(Some(release)) = gh.release_by_tag(&document.tag) else {
            continue;
        };
        if release.draft || !release.immutable {
            continue;
        }
        document.expires = now + DESCRIPTOR_LIFETIME;
        document.sequence = now;
        write_json(&path, &document)?;
        sign_document(&path, &options.key)?;
        eprintln!(
            "update-channels: renewed install descriptor for {}",
            document.tag
        );
    }
    Ok(())
}

/// Selects Stable tags: published immutable non-prereleases, newest first.
#[must_use]
pub fn select_stable(releases: &[Release]) -> Vec<String> {
    let mut tags: Vec<ReleaseTag> = releases
        .iter()
        .filter(|release| !release.draft && release.immutable && !release.prerelease)
        .filter_map(|release| ReleaseTag::parse(&release.tag_name).ok())
        .filter(|tag| !tag.is_prerelease())
        .collect();
    tags.sort_by(|left, right| right.version.cmp(&left.version));
    tags.into_iter().map(|tag| tag.text).collect()
}

/// Selects Beta tags: published immutable prereleases, newest full `SemVer` first.
#[must_use]
pub fn select_beta(releases: &[Release]) -> Option<String> {
    releases
        .iter()
        .filter(|release| !release.draft && release.immutable && release.prerelease)
        .filter_map(|release| ReleaseTag::parse(&release.tag_name).ok())
        .filter(ReleaseTag::is_prerelease)
        .max_by(|left, right| left.version.cmp(&right.version))
        .map(|tag| tag.text)
}

/// Selects Testing tags: every published immutable release, newest full `SemVer` first.
#[must_use]
pub fn select_testing(releases: &[Release]) -> Option<String> {
    releases
        .iter()
        .filter(|release| !release.draft && release.immutable)
        .filter_map(|release| ReleaseTag::parse(&release.tag_name).ok())
        .max_by(|left, right| left.version.cmp(&right.version))
        .map(|tag| tag.text)
}

/// Signs exact document bytes and writes a lowercase hex detached signature.
pub fn sign_document(document: &Path, key: &Path) -> Result<PathBuf, Error> {
    use base64::Engine as _;
    use ed25519_dalek::Signer as _;
    use ed25519_dalek::pkcs8::DecodePrivateKey as _;
    let pem = std::fs::read_to_string(key).map_err(|source| Error::Io {
        path: key.to_path_buf(),
        source,
    })?;
    let der = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<String>();
    let der = base64::engine::general_purpose::STANDARD
        .decode(der)
        .map_err(|error| Error::Channel(format!("invalid PEM key: {error}")))?;
    let signing = ed25519_dalek::SigningKey::from_pkcs8_der(&der)
        .map_err(|error| Error::Channel(format!("invalid PKCS#8 key: {error}")))?;
    let bytes = std::fs::read(document).map_err(|source| Error::Io {
        path: document.to_path_buf(),
        source,
    })?;
    let signature = signing.sign(&bytes);
    let signature_path = PathBuf::from(format!("{}.sig", document.display()));
    crate::util::write_bytes(
        &signature_path,
        format!("{}\n", hex::encode(signature.to_bytes())).as_bytes(),
    )?;
    Ok(signature_path)
}

/// Reads `release.json` from a managed archive root or a manual wrapper.
fn archive_build_id(path: &Path, version: &Version, managed: bool) -> Result<String, Error> {
    let file = File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut archive = tar::Archive::new(GzDecoder::new(file));
    let mut found = None;
    for entry in archive.entries().map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })? {
        let mut entry = entry.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let name = entry
            .path()
            .map_err(|source| Error::Io {
                path: path.to_path_buf(),
                source,
            })?
            .to_string_lossy()
            .into_owned();
        let matches = if managed {
            name == "release.json" || name == "./release.json"
        } else {
            name.matches('/').count() == 1 && name.ends_with("/release.json")
        };
        if !matches {
            continue;
        }
        if found.is_some() {
            return Err(Error::Channel(
                "the archive contains more than one release.json".to_owned(),
            ));
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let document: Value = serde_json::from_slice(&bytes)?;
        if document.get("schema").and_then(Value::as_u64) != Some(1)
            || document.get("version").and_then(Value::as_str) != Some(version.to_string().as_str())
        {
            return Err(Error::Channel(format!(
                "release.json is not schema 1 for version {version}"
            )));
        }
        let build_id = document
            .get("build_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if build_id.is_empty() {
            return Err(Error::Channel("release.json has no build_id".to_owned()));
        }
        found = Some(build_id);
    }
    found.ok_or_else(|| Error::Channel("archive has no usable release.json".to_owned()))
}

fn file_size(path: &Path) -> Result<u64, Error> {
    std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn now() -> Result<u64, Error> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|_| Error::Release("system clock predates the Unix epoch".to_owned()))
}

/// Reads a signed install descriptor.
pub fn read_descriptor(path: &Path) -> Result<InstallDescriptor, Error> {
    crate::util::read_json(path)
}

#[cfg(test)]
mod tests {
    use super::{select_beta, select_stable, sign_document};
    use crate::github::Release;
    use std::path::Path;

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
    fn signing_a_document_produces_a_verifiable_detached_signature() {
        use ed25519_dalek::Verifier as _;
        let temp =
            std::env::temp_dir().join(format!("zerodeck-channel-sign-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let key_path = temp.join("key.pem");
        key(&key_path);
        let document = temp.join("stable.json");
        std::fs::write(&document, br#"{"schema":1,"channel":"stable"}"#).expect("document");
        let signature_path = sign_document(&document, &key_path).expect("sign");
        let signature = std::fs::read_to_string(&signature_path).expect("signature");
        let signature = hex::decode(signature.trim()).expect("hex");
        let signature: [u8; 64] = signature.try_into().expect("64 bytes");
        let signature = ed25519_dalek::Signature::from_bytes(&signature);
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        signing
            .verifying_key()
            .verify(&std::fs::read(&document).expect("document"), &signature)
            .expect("verified");
        let mut tampered = std::fs::read(&document).expect("document");
        tampered.push(b' ');
        assert!(
            signing
                .verifying_key()
                .verify(&tampered, &signature)
                .is_err()
        );
        let _ = std::fs::remove_dir_all(temp);
    }

    fn release(tag: &str, draft: bool, prerelease: bool) -> Release {
        Release {
            id: 1,
            tag_name: tag.to_owned(),
            draft,
            prerelease,
            immutable: true,
            target_commitish: String::new(),
            body: String::new(),
            upload_url: String::new(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn channel_selection_ignores_drafts_and_orders_versions() {
        let releases = vec![
            release("v1.0.0", false, false),
            release("v2.0.0", true, false),
            release("v1.5.0", false, false),
            release("v1.6.0-beta.1", false, true),
        ];
        assert_eq!(select_stable(&releases), vec!["v1.5.0", "v1.0.0"]);
        assert_eq!(select_beta(&releases).as_deref(), Some("v1.6.0-beta.1"));
    }
}
