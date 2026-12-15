//! Signed channel documents, install manifests and release-history promotion.
//!
//! The private signing key is only read by [`sign_document`], which signs the exact document bytes
//! with `ed25519-dalek`; document construction, identity validation and selection stay in Rust.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::VerifyingKey;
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
/// Renew channel documents when less than 30 days remain.
const CHANNEL_RENEW: u64 = 30 * DAY;
/// Minimum controller version advertised by every channel document.
const MIN_UPDATER: &str = "0.1.0";
/// Current channel/install manifest schema.
const MANIFEST_SCHEMA: u32 = 1;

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
pub fn sign_release(
    gh: &Gh,
    options: &SignOptions,
    qualification: Option<&provenance::QualificationExpectation<'_>>,
) -> Result<SignOutcome, Error> {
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
        if let Some(expected) = qualification {
            provenance::verify_qualification(
                gh,
                &options.archive,
                &options.tag,
                qualification_profile,
                expected,
            )?;
        } else {
            let source_ref = format!("refs/tags/{}", options.tag);
            provenance::verify_qualification(
                gh,
                &options.archive,
                &options.tag,
                qualification_profile,
                &provenance::QualificationExpectation {
                    source_sha: &options.source_sha,
                    source_ref: &source_ref,
                    release_id: None,
                    release: None,
                },
            )?;
        }
    }

    reject_symlink(&options.out)?;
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
    /// Pinned channel public keys.
    pub trusted_root: PathBuf,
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
    let allowlist = Allowlist::load(&options.allowlist)?;
    reject_symlink(&options.trusted_root)?;
    let trusted = crate::signature::keys_from_document(
        &std::fs::read(&options.trusted_root).map_err(|source| Error::Io {
            path: options.trusted_root.clone(),
            source,
        })?,
    )?;
    let signing = crate::signature::read_signing_key(&options.key)?;
    if !crate::signature::key_is_trusted(&signing, &trusted) {
        return Err(Error::Channel(
            "the channel signing key is not present in trusted-root.json".to_owned(),
        ));
    }
    reject_symlink(&options.directory)?;
    make_dir(&options.directory)?;
    let releases = gh.releases()?;
    let stable = select_stable(&releases);
    let beta = select_beta(&releases);
    let testing = select_testing(&releases);
    let sequence = now()?;
    let mut changed = false;
    let mut stable_signed = None;
    for tag in stable {
        match sign_from_release(gh, options, &tag, "stable", sequence, &allowlist, &trusted) {
            Ok(wrote) => {
                stable_signed = Some(tag);
                changed |= wrote;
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
    for tag in beta {
        match sign_from_release(gh, options, &tag, "beta", sequence, &allowlist, &trusted) {
            Ok(wrote) => {
                beta_signed = Some(tag);
                changed |= wrote;
                break;
            }
            Err(Error::QualificationMissing(message)) => {
                eprintln!("update-channels: {message}");
            }
            Err(error) => return Err(error),
        }
    }
    if beta_signed.is_none() {
        eprintln!("update-channels: no qualified Beta release is available; leaving it unchanged");
    }
    let mut testing_signed = None;
    if let Some(tag) = testing {
        let wrote =
            sign_from_release(gh, options, &tag, "testing", sequence, &allowlist, &trusted)?;
        testing_signed = Some(tag);
        changed |= wrote;
    } else {
        eprintln!("update-channels: no published immutable release for Testing; leaving it alone");
    }
    changed |= refresh_descriptors(gh, options, &trusted)?;
    Ok(UpdateChannelsOutcome {
        stable: stable_signed,
        beta: beta_signed,
        testing: testing_signed,
        changed,
    })
}

struct VerifiedRelease {
    tag: String,
    version: String,
    build_id: String,
    source_sha: String,
    managed_name: String,
    managed_digest: String,
    managed_size: u64,
    manual_name: String,
    manual_digest: String,
    manual_size: u64,
    target: String,
}

#[derive(Clone, Copy)]
struct DescriptorInput<'a> {
    release: &'a Release,
    expected: &'a VerifiedRelease,
    sequence: u64,
    now: u64,
}

fn sign_from_release(
    gh: &Gh,
    options: &UpdateChannelsOptions,
    tag: &str,
    channel: &str,
    sequence: u64,
    allowlist: &Allowlist,
    trusted: &[VerifyingKey],
) -> Result<bool, Error> {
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
    let managed_size = file_size(&managed)?;
    let manual_size = file_size(&manual)?;
    let release_tag = ReleaseTag::parse(tag)?;
    let version = release_tag.version.to_string();
    let build_id = archive_build_id(&managed, &release_tag.version, true)?;
    let managed_file = file_name(&managed);
    let manual_file = file_name(&manual);
    let target = format!("{tag}/{managed_file}");
    let expected = VerifiedRelease {
        tag: tag.to_owned(),
        version,
        build_id,
        source_sha,
        managed_name: managed_file,
        managed_digest,
        managed_size,
        manual_name: manual_file,
        manual_digest,
        manual_size,
        target,
    };
    let now = now()?;
    let historical = channel == "stable"
        && allowlist.contains(
            tag,
            &expected.source_sha,
            &expected.manual_digest,
            &expected.managed_digest,
            "full",
        );
    let previous = previous_sequence(&options.directory, channel, trusted)?;
    let sequence = sequence.max(previous.map_or(0, |value| value.saturating_add(1)));
    if documents_fresh(&options.directory, channel, &expected, trusted, now)? {
        return write_descriptor(
            gh,
            options,
            DescriptorInput {
                release: &release,
                expected: &expected,
                sequence,
                now,
            },
            trusted,
        );
    }
    let source_ref = format!("refs/tags/{tag}");
    sign_release(
        gh,
        &SignOptions {
            archive: managed.clone(),
            manual: manual.clone(),
            tag: tag.to_owned(),
            channel: channel.to_owned(),
            repository: options.repository.clone(),
            source_sha: expected.source_sha.clone(),
            sequence,
            key: options.key.clone(),
            out: options.directory.clone(),
            min_updater: Version::parse(MIN_UPDATER).expect("hard-coded SemVer"),
            expires_days: 90,
            allow_historical: historical,
        },
        Some(&provenance::QualificationExpectation {
            source_sha: &expected.source_sha,
            source_ref: &source_ref,
            release_id: Some(release.id),
            release: Some(&release),
        }),
    )?;
    write_descriptor(
        gh,
        options,
        DescriptorInput {
            release: &release,
            expected: &expected,
            sequence,
            now,
        },
        trusted,
    )?;
    Ok(true)
}

fn previous_sequence(
    directory: &Path,
    channel: &str,
    trusted: &[VerifyingKey],
) -> Result<Option<u64>, Error> {
    let manifest: Option<InstallManifestDocument> =
        read_verified(&directory.join(format!("{channel}-install.json")), trusted)?;
    let document: Option<ChannelDocument> =
        read_verified(&directory.join(format!("{channel}.json")), trusted)?;
    let mut sequences = Vec::new();
    if let Some(manifest) = manifest {
        if manifest.channel != channel {
            return Err(Error::Channel(format!(
                "the previous {channel} install manifest names channel {}",
                manifest.channel
            )));
        }
        sequences.push(manifest.sequence);
    }
    if let Some(document) = document {
        if document.channel != channel {
            return Err(Error::Channel(format!(
                "the previous {channel} document names channel {}",
                document.channel
            )));
        }
        sequences.push(document.sequence);
    }
    Ok(sequences.into_iter().max())
}

fn documents_fresh(
    directory: &Path,
    channel: &str,
    expected: &VerifiedRelease,
    trusted: &[VerifyingKey],
    now: u64,
) -> Result<bool, Error> {
    let Some(channel_document): Option<ChannelDocument> =
        read_verified(&directory.join(format!("{channel}.json")), trusted)?
    else {
        return Ok(false);
    };
    let Some(install_document): Option<InstallManifestDocument> =
        read_verified(&directory.join(format!("{channel}-install.json")), trusted)?
    else {
        return Ok(false);
    };
    validate_channel_identity(&channel_document, &install_document, channel)?;
    Ok(channel_document.expires.saturating_sub(now) > CHANNEL_RENEW
        && install_document.expires.saturating_sub(now) > CHANNEL_RENEW
        && channel_document.version == expected.version
        && channel_document.digest == expected.managed_digest
        && channel_document.size == expected.managed_size
        && channel_document.build_id == expected.build_id
        && channel_document.min_updater == MIN_UPDATER
        && channel_document.target == expected.target
        && install_document.version == expected.version
        && install_document.build_id == expected.build_id
        && install_document.tag == expected.tag
        && install_document.manual.name == expected.manual_name
        && install_document.manual.digest == expected.manual_digest
        && install_document.manual.size == expected.manual_size
        && install_document.managed.name == expected.managed_name
        && install_document.managed.digest == expected.managed_digest
        && install_document.managed.size == expected.managed_size)
}

/// Verifies a channel document pair from a local `channels` checkout.
pub fn verify_channel_directory(
    directory: &Path,
    channel: &str,
    trusted_root: &Path,
    expected_tag: Option<&str>,
) -> Result<ChannelDocument, Error> {
    reject_symlink(directory)?;
    reject_symlink(trusted_root)?;
    let trusted =
        crate::signature::keys_from_document(&std::fs::read(trusted_root).map_err(|source| {
            Error::Io {
                path: trusted_root.to_path_buf(),
                source,
            }
        })?)?;
    let document: ChannelDocument =
        read_verified(&directory.join(format!("{channel}.json")), &trusted)?
            .ok_or_else(|| Error::Channel(format!("{channel}.json is missing")))?;
    let install: InstallManifestDocument =
        read_verified(&directory.join(format!("{channel}-install.json")), &trusted)?
            .ok_or_else(|| Error::Channel(format!("{channel}-install.json is missing")))?;
    validate_channel_pair(&document, &install, channel, expected_tag, now()?)?;
    Ok(document)
}

/// Verifies a channel document pair from the `channels` branch.
pub fn verify_channel_remote(
    gh: &Gh,
    channel: &str,
    trusted_root: &Path,
    expected_tag: Option<&str>,
) -> Result<Option<ChannelDocument>, Error> {
    let Some(document) = gh.channel_contents(&format!("{channel}.json"))? else {
        return Ok(None);
    };
    reject_symlink(trusted_root)?;
    let trusted =
        crate::signature::keys_from_document(&std::fs::read(trusted_root).map_err(|source| {
            Error::Io {
                path: trusted_root.to_path_buf(),
                source,
            }
        })?)?;
    let signature = gh
        .channel_contents(&format!("{channel}.json.sig"))?
        .ok_or_else(|| Error::Channel(format!("{channel}.json.sig is missing")))?;
    let install = gh
        .channel_contents(&format!("{channel}-install.json"))?
        .ok_or_else(|| Error::Channel(format!("{channel}-install.json is missing")))?;
    let install_signature = gh
        .channel_contents(&format!("{channel}-install.json.sig"))?
        .ok_or_else(|| Error::Channel(format!("{channel}-install.json.sig is missing")))?;
    crate::signature::verify_detached(&document, &signature, &trusted)?;
    crate::signature::verify_detached(&install, &install_signature, &trusted)?;
    let document: ChannelDocument = serde_json::from_slice(&document)?;
    let install: InstallManifestDocument = serde_json::from_slice(&install)?;
    validate_channel_pair(&document, &install, channel, expected_tag, now()?)?;
    Ok(Some(document))
}

fn validate_channel_identity(
    document: &ChannelDocument,
    install: &InstallManifestDocument,
    channel: &str,
) -> Result<(), Error> {
    if document.channel != channel || install.channel != channel {
        return Err(Error::Channel(format!(
            "the {channel} documents name a different channel"
        )));
    }
    if document.schema != MANIFEST_SCHEMA || install.schema != MANIFEST_SCHEMA {
        return Err(Error::Channel(format!(
            "the {channel} documents use an unsupported schema"
        )));
    }
    if document.sequence != install.sequence {
        return Err(Error::Channel(format!(
            "the {channel} document and install manifest sequences differ"
        )));
    }
    if document.expires != install.expires {
        return Err(Error::Channel(format!(
            "the {channel} document and install manifest expiry differ"
        )));
    }
    if document.version != install.version || document.build_id != install.build_id {
        return Err(Error::Channel(format!(
            "the {channel} document and install manifest identity differ"
        )));
    }
    if install.tag != format!("v{}", document.version) {
        return Err(Error::Channel(format!(
            "the {channel} install manifest tag does not match its version"
        )));
    }
    if document.digest != install.managed.digest || document.size != install.managed.size {
        return Err(Error::Channel(format!(
            "the {channel} document and install manifest managed asset differ"
        )));
    }
    if document.target != format!("{}/{}", install.tag, install.managed.name) {
        return Err(Error::Channel(format!(
            "the {channel} document target does not match the install manifest"
        )));
    }
    Ok(())
}

fn validate_channel_pair(
    document: &ChannelDocument,
    install: &InstallManifestDocument,
    channel: &str,
    expected_tag: Option<&str>,
    now: u64,
) -> Result<(), Error> {
    validate_channel_identity(document, install, channel)?;
    if document.expires <= now {
        return Err(Error::Channel(format!("the {channel} document is expired")));
    }
    if let Some(expected) = expected_tag
        && install.tag != expected
    {
        return Err(Error::Channel(format!(
            "the {channel} channel selects {}, expected {expected}",
            install.tag
        )));
    }
    Ok(())
}

fn reject_symlink(path: &Path) -> Result<(), Error> {
    if let Ok(metadata) = std::fs::symlink_metadata(path)
        && metadata.file_type().is_symlink()
    {
        return Err(Error::Channel(format!(
            "{} is a symbolic link",
            path.display()
        )));
    }
    Ok(())
}

fn read_verified<T: serde::de::DeserializeOwned>(
    path: &Path,
    trusted: &[VerifyingKey],
) -> Result<Option<T>, Error> {
    let signature_path = PathBuf::from(format!("{}.sig", path.display()));
    reject_symlink(path)?;
    reject_symlink(&signature_path)?;
    if !path.is_file() {
        return if signature_path.is_file() {
            Err(Error::Channel(format!(
                "{} has a detached signature but no document",
                path.display()
            )))
        } else {
            Ok(None)
        };
    }
    let document = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let signature = std::fs::read(&signature_path).map_err(|source| Error::Io {
        path: signature_path,
        source,
    })?;
    crate::signature::verify_detached(&document, &signature, trusted)?;
    Ok(Some(serde_json::from_slice(&document)?))
}

fn write_descriptor(
    gh: &Gh,
    options: &UpdateChannelsOptions,
    input: DescriptorInput<'_>,
    trusted: &[VerifyingKey],
) -> Result<bool, Error> {
    let releases = options.directory.join("releases");
    let directory = releases.join(&input.expected.tag);
    let path = directory.join("install-release.json");
    reject_symlink(&releases)?;
    reject_symlink(&directory)?;
    if let Some(existing) = read_verified::<InstallDescriptor>(&path, trusted)? {
        if descriptor_matches(&existing, input.expected, input.release) {
            return Ok(false);
        }
        return Err(Error::Channel(format!(
            "existing install descriptor for {} does not match the immutable release",
            input.expected.tag
        )));
    }
    make_dir(&directory)?;
    let Some(installer) = input.release.asset(crate::assets::INSTALL) else {
        eprintln!(
            "update-channels: {} has no installer assets; channel signed without a descriptor",
            input.expected.tag
        );
        return Ok(false);
    };
    let Some(launcher) = input.release.asset(crate::assets::LAUNCHER) else {
        eprintln!(
            "update-channels: {} has no installer assets; channel signed without a descriptor",
            input.expected.tag
        );
        return Ok(false);
    };
    let helper_name = crate::assets::installer("x86_64");
    let Some(helper) = input.release.asset(&helper_name) else {
        eprintln!(
            "update-channels: {} has no installer assets; channel signed without a descriptor",
            input.expected.tag
        );
        return Ok(false);
    };
    let work = crate::util::TempDir::new("zerodeck-descriptor")?;
    let installer_path = gh.download_release_asset(input.release, &installer.name, work.path())?;
    let launcher_path = gh.download_release_asset(input.release, &launcher.name, work.path())?;
    let helper_path = gh.download_release_asset(input.release, &helper.name, work.path())?;
    let document = InstallDescriptor {
        schema: MANIFEST_SCHEMA,
        tag: input.expected.tag.clone(),
        version: input.expected.version.clone(),
        build_id: input.expected.build_id.clone(),
        source_sha: input.expected.source_sha.clone(),
        expires: input.now + DESCRIPTOR_LIFETIME,
        sequence: input.sequence,
        manual: NamedAsset {
            name: input.expected.manual_name.clone(),
            digest: input.expected.manual_digest.clone(),
            size: input.expected.manual_size,
        },
        managed: NamedAsset {
            name: input.expected.managed_name.clone(),
            digest: input.expected.managed_digest.clone(),
            size: input.expected.managed_size,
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
    write_json(&path, &document)?;
    sign_document(&path, &options.key)?;
    Ok(true)
}

fn descriptor_matches(
    existing: &InstallDescriptor,
    expected: &VerifiedRelease,
    release: &Release,
) -> bool {
    existing.schema == MANIFEST_SCHEMA
        && existing.tag == expected.tag
        && existing.version == expected.version
        && existing.build_id == expected.build_id
        && existing.source_sha == expected.source_sha
        && existing.manual.name == expected.manual_name
        && existing.manual.digest == expected.manual_digest
        && existing.manual.size == expected.manual_size
        && existing.managed.name == expected.managed_name
        && existing.managed.digest == expected.managed_digest
        && existing.managed.size == expected.managed_size
        && asset_matches(&existing.installer, release, crate::assets::INSTALL)
        && asset_matches(&existing.launcher, release, crate::assets::LAUNCHER)
        && asset_matches(
            &existing.helper,
            release,
            &crate::assets::installer("x86_64"),
        )
}

fn asset_matches(asset: &NamedAsset, release: &Release, name: &str) -> bool {
    asset.name == name
        && release
            .asset(name)
            .is_some_and(|candidate| asset_identity_matches(asset, candidate))
}

fn release_asset_matches(asset: &NamedAsset, release: &Release) -> bool {
    release
        .asset(&asset.name)
        .is_some_and(|candidate| asset_identity_matches(asset, candidate))
}

fn asset_identity_matches(asset: &NamedAsset, candidate: &crate::github::Asset) -> bool {
    candidate.size == asset.size
        && candidate
            .digest
            .as_deref()
            .is_none_or(|digest| digest == format!("sha256:{}", asset.digest))
}

fn descriptor_assets_match(document: &InstallDescriptor, release: &Release) -> bool {
    document.installer.name == crate::assets::INSTALL
        && document.launcher.name == crate::assets::LAUNCHER
        && document.helper.name == crate::assets::installer("x86_64")
        && release_asset_matches(&document.manual, release)
        && release_asset_matches(&document.managed, release)
        && release_asset_matches(&document.installer, release)
        && release_asset_matches(&document.launcher, release)
        && release_asset_matches(&document.helper, release)
}

fn refresh_descriptors(
    gh: &Gh,
    options: &UpdateChannelsOptions,
    trusted: &[VerifyingKey],
) -> Result<bool, Error> {
    let releases = options.directory.join("releases");
    reject_symlink(&releases)?;
    let entries = match std::fs::read_dir(&releases) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(Error::Io {
                path: releases,
                source,
            });
        }
    };
    let now = now()?;
    let mut changed = false;
    for entry in entries {
        let entry = entry.map_err(|source| Error::Io {
            path: options.directory.join("releases"),
            source,
        })?;
        if !entry
            .file_type()
            .map_err(|source| Error::Io {
                path: entry.path(),
                source,
            })?
            .is_dir()
        {
            continue;
        }
        let tag = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path().join("install-release.json");
        let Some(mut document): Option<InstallDescriptor> = read_verified(&path, trusted)? else {
            continue;
        };
        if document.tag != tag {
            return Err(Error::Channel(format!(
                "descriptor in releases/{tag} names {}",
                document.tag
            )));
        }
        if document.expires.saturating_sub(now) > DESCRIPTOR_RENEW {
            continue;
        }
        let Some(release) = gh.release_by_tag(&tag)? else {
            eprintln!(
                "update-channels: release {tag} is unavailable; leaving its descriptor alone"
            );
            continue;
        };
        if release.draft || !release.immutable {
            eprintln!("update-channels: {tag} is draft or mutable; refusing renewal");
            continue;
        }
        let release_tag = ReleaseTag::parse(&tag)?;
        if document.version != release_tag.version.to_string() {
            return Err(Error::Channel(format!(
                "descriptor for {tag} names version {}",
                document.version
            )));
        }
        if document.source_sha != gh.commit_for_tag(&tag)? {
            return Err(Error::Channel(format!(
                "descriptor for {tag} names a different source commit"
            )));
        }
        if !descriptor_assets_match(&document, &release) {
            return Err(Error::Channel(format!(
                "descriptor for {tag} does not match the immutable release assets"
            )));
        }
        document.expires = now + DESCRIPTOR_LIFETIME;
        document.sequence = now.max(document.sequence.saturating_add(1));
        write_json(&path, &document)?;
        sign_document(&path, &options.key)?;
        changed = true;
        eprintln!("update-channels: renewed install descriptor for {tag}");
    }
    Ok(changed)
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
pub fn select_beta(releases: &[Release]) -> Vec<String> {
    let mut tags: Vec<ReleaseTag> = releases
        .iter()
        .filter(|release| !release.draft && release.immutable && release.prerelease)
        .filter_map(|release| ReleaseTag::parse(&release.tag_name).ok())
        .filter(ReleaseTag::is_prerelease)
        .collect();
    tags.sort_by(|left, right| right.version.cmp(&left.version));
    tags.into_iter().map(|tag| tag.text).collect()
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
    use ed25519_dalek::Signer as _;
    let signing = crate::signature::read_signing_key(key)?;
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
    use super::{
        InstallDescriptor, InstallManifestDocument, NamedAsset, UpdateChannelsOptions,
        previous_sequence, refresh_descriptors, select_beta, select_stable, sign_document,
        update_channels, verify_channel_directory,
    };
    use crate::github::Release;
    use std::path::Path;

    fn key_seed(path: &Path, seed: u8) {
        use base64::Engine as _;
        use ed25519_dalek::pkcs8::EncodePrivateKey as _;
        let signing = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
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

    fn key(path: &Path) {
        key_seed(path, 7);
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
            release("v1.6.0-beta.2", false, true),
        ];
        assert_eq!(select_stable(&releases), vec!["v1.5.0", "v1.0.0"]);
        assert_eq!(
            select_beta(&releases),
            vec!["v1.6.0-beta.2", "v1.6.0-beta.1"]
        );
    }

    fn trusted_keys() -> (ed25519_dalek::SigningKey, Vec<ed25519_dalek::VerifyingKey>) {
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let document = serde_json::json!({
            "keys": [hex::encode(signing.verifying_key().to_bytes())]
        });
        let keys = crate::signature::keys_from_document(&serde_json::to_vec(&document).unwrap())
            .expect("trusted keys");
        (signing, keys)
    }

    fn fake_gh(directory: &Path, release: &Path, source: &str) -> crate::github::Gh {
        let script = directory.join("gh");
        let body = format!(
            "#!/usr/bin/env bash\n\
             set -euo pipefail\n\
             [[ \"$1\" == \"api\" ]] || exit 1\n\
             case \"$2\" in\n\
               repos/o/r/releases/tags/v0.1.8) cat \"{}\" ;;\n\
               repos/o/r/commits/v0.1.8) printf '{{\"sha\":\"{}\"}}\\n' ;;\n\
               *) exit 1 ;;\n\
             esac\n",
            release.display(),
            source
        );
        crate::util::write_executable(&script, &body);
        crate::github::Gh::new(script.display().to_string(), "o/r")
    }

    fn descriptor() -> InstallDescriptor {
        let source = "a".repeat(40);
        InstallDescriptor {
            schema: 1,
            tag: "v0.1.8".to_owned(),
            version: "0.1.8".to_owned(),
            build_id: "v0.1.8-deadbeef".to_owned(),
            source_sha: source,
            expires: 1,
            sequence: 10,
            manual: NamedAsset {
                name: "zerodeck-v0.1.8-linux-x86_64.tar.gz".to_owned(),
                digest: "b".repeat(64),
                size: 20,
            },
            managed: NamedAsset {
                name: "zerodeck-v0.1.8-linux-x86_64.managed.tar.gz".to_owned(),
                digest: "c".repeat(64),
                size: 30,
            },
            installer: NamedAsset {
                name: crate::assets::INSTALL.to_owned(),
                digest: "d".repeat(64),
                size: 10,
            },
            launcher: NamedAsset {
                name: crate::assets::LAUNCHER.to_owned(),
                digest: "e".repeat(64),
                size: 5,
            },
            helper: NamedAsset {
                name: crate::assets::installer("x86_64"),
                digest: "f".repeat(64),
                size: 7,
            },
        }
    }

    fn release_document() -> String {
        serde_json::json!({
            "id": 1,
            "tag_name": "v0.1.8",
            "draft": false,
            "prerelease": false,
            "immutable": true,
            "assets": [
                {"id": 1, "name": "zerodeck-v0.1.8-linux-x86_64.tar.gz", "size": 20,
                 "digest": format!("sha256:{}", "b".repeat(64))},
                {"id": 2, "name": "zerodeck-v0.1.8-linux-x86_64.managed.tar.gz", "size": 30,
                 "digest": format!("sha256:{}", "c".repeat(64))},
                {"id": 3, "name": "install.sh", "size": 10,
                 "digest": format!("sha256:{}", "d".repeat(64))},
                {"id": 4, "name": "ZeroDeck-Install.desktop", "size": 5,
                 "digest": format!("sha256:{}", "e".repeat(64))},
                {"id": 5, "name": "zerodeck-install-linux-x86_64", "size": 7,
                 "digest": format!("sha256:{}", "f".repeat(64))}
            ]
        })
        .to_string()
    }

    #[test]
    fn refresh_renews_an_authentic_descriptor() {
        let temp = std::env::temp_dir().join(format!("zerodeck-refresh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let key_path = temp.join("key.pem");
        key(&key_path);
        let (_, trusted) = trusted_keys();
        let release_path = temp.join("release.json");
        std::fs::write(&release_path, release_document()).expect("release");
        let source = "a".repeat(40);
        let gh = fake_gh(&temp, &release_path, &source);
        let channels = temp.join("channels");
        let release_dir = channels.join("releases/v0.1.8");
        std::fs::create_dir_all(&release_dir).expect("release dir");
        let descriptor_path = release_dir.join("install-release.json");
        std::fs::write(
            &descriptor_path,
            serde_json::to_vec(&descriptor()).expect("descriptor"),
        )
        .expect("descriptor");
        sign_document(&descriptor_path, &key_path).expect("sign");
        let options = UpdateChannelsOptions {
            repository: "o/r".to_owned(),
            directory: channels,
            key: key_path,
            allowlist: temp.join("allowlist.json"),
            trusted_root: temp.join("trusted-root.json"),
        };
        assert!(
            refresh_descriptors(&gh, &options, &trusted).expect("refresh"),
            "the expired descriptor must be renewed"
        );
        let document = std::fs::read(&descriptor_path).expect("document");
        let signature = std::fs::read(format!("{}.sig", descriptor_path.display())).expect("sig");
        crate::signature::verify_detached(&document, &signature, &trusted)
            .expect("the renewed signature must verify");
        let renewed: InstallDescriptor = serde_json::from_slice(&document).expect("json");
        assert!(renewed.sequence > 10);
        assert!(renewed.expires > 1);
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn refresh_skips_the_github_lookup_when_the_descriptor_is_not_due() {
        let temp = std::env::temp_dir().join(format!("zerodeck-not-due-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let key_path = temp.join("key.pem");
        key(&key_path);
        let (_, trusted) = trusted_keys();
        let called = temp.join("gh-called");
        let script = temp.join("gh");
        crate::util::write_executable(
            &script,
            &format!(
                "#!/usr/bin/env bash\nset -euo pipefail\ntouch '{}'\nexit 1\n",
                called.display()
            ),
        );
        let gh = crate::github::Gh::new(script.display().to_string(), "o/r");
        let channels = temp.join("channels");
        let release_dir = channels.join("releases/v0.1.8");
        std::fs::create_dir_all(&release_dir).expect("release dir");
        let descriptor_path = release_dir.join("install-release.json");
        let mut document = descriptor();
        document.expires = 4_000_000_000;
        std::fs::write(
            &descriptor_path,
            serde_json::to_vec(&document).expect("descriptor"),
        )
        .expect("descriptor");
        sign_document(&descriptor_path, &key_path).expect("sign");
        let options = UpdateChannelsOptions {
            repository: "o/r".to_owned(),
            directory: channels,
            key: key_path,
            allowlist: temp.join("allowlist.json"),
            trusted_root: temp.join("trusted-root.json"),
        };
        assert!(!refresh_descriptors(&gh, &options, &trusted).expect("refresh"));
        assert!(
            !called.exists(),
            "a descriptor far from expiry must not query GitHub"
        );
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn refresh_never_renews_a_tampered_descriptor() {
        let temp = std::env::temp_dir().join(format!("zerodeck-tampered-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let key_path = temp.join("key.pem");
        key(&key_path);
        let (_, trusted) = trusted_keys();
        let release_path = temp.join("release.json");
        std::fs::write(&release_path, release_document()).expect("release");
        let source = "a".repeat(40);
        let gh = fake_gh(&temp, &release_path, &source);
        let channels = temp.join("channels");
        let release_dir = channels.join("releases/v0.1.8");
        std::fs::create_dir_all(&release_dir).expect("release dir");
        let descriptor_path = release_dir.join("install-release.json");
        std::fs::write(
            &descriptor_path,
            serde_json::to_vec(&descriptor()).expect("descriptor"),
        )
        .expect("descriptor");
        sign_document(&descriptor_path, &key_path).expect("sign");
        let signature_path = std::path::PathBuf::from(format!("{}.sig", descriptor_path.display()));
        let before_signature = std::fs::read(&signature_path).expect("signature");
        let mut document = std::fs::read(&descriptor_path).expect("document");
        document.push(b' ');
        std::fs::write(&descriptor_path, &document).expect("tampered");
        let options = UpdateChannelsOptions {
            repository: "o/r".to_owned(),
            directory: channels,
            key: key_path,
            allowlist: temp.join("allowlist.json"),
            trusted_root: temp.join("trusted-root.json"),
        };
        let error = refresh_descriptors(&gh, &options, &trusted)
            .expect_err("a tampered descriptor must never be re-signed");
        assert!(matches!(error, crate::Error::Channel(_)));
        assert_eq!(
            std::fs::read(&signature_path).expect("signature"),
            before_signature,
            "the old signature must not be replaced"
        );
        assert_eq!(
            std::fs::read(&descriptor_path).expect("document"),
            document,
            "the tampered document must not be rewritten"
        );
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn fresh_documents_must_match_the_immutable_release() {
        use super::{ChannelDocument, VerifiedRelease, documents_fresh};
        let temp = std::env::temp_dir().join(format!("zerodeck-fresh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let key_path = temp.join("key.pem");
        key(&key_path);
        let (_, trusted) = trusted_keys();
        let expected = VerifiedRelease {
            tag: "v0.1.8".to_owned(),
            version: "0.1.8".to_owned(),
            build_id: "v0.1.8-deadbeef".to_owned(),
            source_sha: "a".repeat(40),
            managed_name: "zerodeck-v0.1.8-linux-x86_64.managed.tar.gz".to_owned(),
            managed_digest: "c".repeat(64),
            managed_size: 30,
            manual_name: "zerodeck-v0.1.8-linux-x86_64.tar.gz".to_owned(),
            manual_digest: "b".repeat(64),
            manual_size: 20,
            target: "v0.1.8/zerodeck-v0.1.8-linux-x86_64.managed.tar.gz".to_owned(),
        };
        let channel_document = ChannelDocument {
            schema: 1,
            channel: "stable".to_owned(),
            sequence: 10,
            expires: 4_000_000_000,
            version: expected.version.clone(),
            digest: expected.managed_digest.clone(),
            size: expected.managed_size,
            build_id: expected.build_id.clone(),
            min_updater: "0.1.0".to_owned(),
            target: expected.target.clone(),
        };
        let install_document = InstallManifestDocument {
            schema: 1,
            channel: "stable".to_owned(),
            sequence: 10,
            expires: 4_000_000_000,
            version: expected.version.clone(),
            build_id: expected.build_id.clone(),
            tag: expected.tag.clone(),
            manual: NamedAsset {
                name: expected.manual_name.clone(),
                digest: expected.manual_digest.clone(),
                size: expected.manual_size,
            },
            managed: NamedAsset {
                name: expected.managed_name.clone(),
                digest: expected.managed_digest.clone(),
                size: expected.managed_size,
            },
        };
        let channel_path = temp.join("stable.json");
        let install_path = temp.join("stable-install.json");
        std::fs::write(
            &channel_path,
            serde_json::to_vec(&channel_document).expect("channel"),
        )
        .expect("channel");
        sign_document(&channel_path, &key_path).expect("sign channel");
        std::fs::write(
            &install_path,
            serde_json::to_vec(&install_document).expect("install"),
        )
        .expect("install");
        sign_document(&install_path, &key_path).expect("sign install");
        assert!(
            documents_fresh(&temp, "stable", &expected, &trusted, 1_700_000_000).expect("fresh"),
            "the matching signed documents must be recognized as fresh"
        );
        let mut divergent = install_document;
        divergent.sequence = 9;
        std::fs::write(
            &install_path,
            serde_json::to_vec(&divergent).expect("install"),
        )
        .expect("install");
        sign_document(&install_path, &key_path).expect("sign install");
        assert!(
            documents_fresh(&temp, "stable", &expected, &trusted, 1_700_000_000).is_err(),
            "document and install manifest sequences must agree"
        );
        let mut tampered = std::fs::read(&channel_path).expect("channel");
        tampered.push(b' ');
        std::fs::write(&channel_path, tampered).expect("tampered");
        assert!(
            documents_fresh(&temp, "stable", &expected, &trusted, 1_700_000_000).is_err(),
            "a tampered document must not be treated as fresh"
        );
        std::fs::write(
            &channel_path,
            serde_json::to_vec(&channel_document).expect("channel"),
        )
        .expect("channel");
        sign_document(&channel_path, &key_path).expect("sign channel");
        divergent.sequence = 10;
        std::fs::write(
            &install_path,
            serde_json::to_vec(&divergent).expect("install"),
        )
        .expect("install");
        sign_document(&install_path, &key_path).expect("sign install");
        let trusted_root = temp.join("trusted-root.json");
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        std::fs::write(
            &trusted_root,
            serde_json::json!({
                "keys": [hex::encode(signing.verifying_key().to_bytes())]
            })
            .to_string(),
        )
        .expect("trusted root");
        let verified = verify_channel_directory(&temp, "stable", &trusted_root, Some("v0.1.8"))
            .expect("signed channel pair");
        assert_eq!(verified.version, "0.1.8");
        assert!(
            verify_channel_directory(&temp, "stable", &trusted_root, Some("v0.2.0")).is_err(),
            "a different expected tag must fail"
        );
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn read_verified_rejects_symlinks() {
        use std::os::unix::fs::symlink;
        let temp = std::env::temp_dir().join(format!("zerodeck-link-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let document = temp.join("document.json");
        std::fs::write(&document, b"{}").expect("document");
        let link = temp.join("link.json");
        symlink(&document, &link).expect("symlink");
        let (_, trusted) = trusted_keys();
        assert!(
            super::read_verified::<serde_json::Value>(&link, &trusted).is_err(),
            "a symlinked metadata path must be rejected"
        );
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn update_channels_rejects_a_key_outside_the_trusted_root() {
        let temp = std::env::temp_dir().join(format!("zerodeck-key-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let trusted_key = temp.join("trusted.pem");
        let wrong_key = temp.join("wrong.pem");
        key_seed(&trusted_key, 7);
        key_seed(&wrong_key, 8);
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        std::fs::write(
            temp.join("trusted-root.json"),
            serde_json::json!({
                "keys": [hex::encode(signing.verifying_key().to_bytes())]
            })
            .to_string(),
        )
        .expect("trusted root");
        let options = UpdateChannelsOptions {
            repository: "o/r".to_owned(),
            directory: temp.join("channels"),
            key: wrong_key,
            allowlist: temp.join("missing-allowlist.json"),
            trusted_root: temp.join("trusted-root.json"),
        };
        let error = update_channels(
            &crate::github::Gh::new("definitely-not-gh", "o/r"),
            &options,
        )
        .expect_err("an untrusted signing key must be rejected before any mutation");
        assert!(matches!(error, crate::Error::Channel(_)));
        let _ = std::fs::remove_dir_all(temp);
    }

    #[test]
    fn previous_sequence_requires_an_authenticated_manifest() {
        let temp = std::env::temp_dir().join(format!("zerodeck-sequence-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).expect("temp");
        let key_path = temp.join("key.pem");
        key(&key_path);
        let (_, trusted) = trusted_keys();
        let channels = temp.join("channels");
        std::fs::create_dir_all(&channels).expect("channels");
        let path = channels.join("stable-install.json");
        let manifest = InstallManifestDocument {
            schema: 1,
            channel: "stable".to_owned(),
            sequence: u64::MAX,
            expires: 1,
            version: "0.1.8".to_owned(),
            build_id: "v0.1.8-deadbeef".to_owned(),
            tag: "v0.1.8".to_owned(),
            manual: NamedAsset {
                name: "zerodeck-v0.1.8-linux-x86_64.tar.gz".to_owned(),
                digest: "b".repeat(64),
                size: 20,
            },
            managed: NamedAsset {
                name: "zerodeck-v0.1.8-linux-x86_64.managed.tar.gz".to_owned(),
                digest: "c".repeat(64),
                size: 30,
            },
        };
        std::fs::write(&path, serde_json::to_vec(&manifest).expect("manifest")).expect("manifest");
        std::fs::write(format!("{}.sig", path.display()), b"00").expect("bad signature");
        assert!(
            previous_sequence(&channels, "stable", &trusted).is_err(),
            "an unauthenticated sequence must never be trusted"
        );
        sign_document(&path, &key_path).expect("sign");
        assert_eq!(
            previous_sequence(&channels, "stable", &trusted).expect("authenticated"),
            Some(u64::MAX)
        );
        let _ = std::fs::remove_dir_all(temp);
    }
}
