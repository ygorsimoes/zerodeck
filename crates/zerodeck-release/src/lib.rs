//! Release tooling shared library. Not distributed on the Steam Deck.

#![forbid(unsafe_code)]

pub mod archive;
mod assets;
mod channel;
pub mod docs_links;
mod github;
mod package;
mod preview;
mod preview_publish;
pub mod provenance;
mod publish;
mod release;
mod signature;
mod tag;
pub mod util;
mod versions;

pub use assets::{
    CANDIDATE, INSTALL, LAUNCHER, SUMS, installer, managed, manual, recover, release_assets,
};
pub use channel::{
    ChannelDocument, InstallDescriptor, InstallManifestDocument, NamedAsset, SignOptions,
    SignOutcome, UpdateChannelsOptions, UpdateChannelsOutcome, read_descriptor, select_beta,
    select_stable, select_testing, sign_release, update_channels, verify_channel_directory,
    verify_channel_remote,
};
pub use github::{Asset, Gh, Release};
pub use package::{PackageMode, PackageOptions, PackageOutcome, package};
pub use preview::{
    DescriptorInput, PreviewIndex, PreviewIndexEntry, asset as preview_asset, index_entry,
    units_digest as preview_units_digest, upsert_entry, verify_signed_index, write_signed_index,
};
pub use preview_publish::{
    PreviewPrepareOptions, PreviewPrepareOutcome, PreviewPublishOptions, PreviewPublishOutcome,
    prepare as prepare_preview, publish as publish_preview, revoke as revoke_preview,
};
pub use provenance::{Allowlist, QUALIFICATION_PREDICATE_TYPE};
pub use publish::{ASSETS, PublishOptions, PublishOutcome, asset_table, publish, render_body};
pub use release::{
    CandidateOptions, CandidateOutcome, CutOptions, CutOutcome, Plan, bump_version, compute_plan,
    cut, verify_candidate, verify_postconditions, write_candidate_manifest,
};
pub use tag::ReleaseTag;
pub use util::{TempDir, sha256_file};
pub use versions::{check as check_versions, sync as sync_versions};

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Current qualification predicate schema.
pub const PREDICATE_SCHEMA: u32 = 2;
/// Qualification suite identity.
pub const QUALIFICATION_SUITE: &str = "lifecycle-v2";
/// Only `x86_64` Linux artifacts are qualified for the Steam Deck.
pub const QUALIFICATION_PLATFORM: &str = "linux-x86_64";

/// Qualification profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// Pull-request and beta coverage.
    Pr,
    /// Stable and full-preview coverage.
    Full,
}

impl Profile {
    /// Parses the profile name.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pr" => Some(Self::Pr),
            "full" => Some(Self::Full),
            _ => None,
        }
    }

    /// Stable name used by the predicate.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pr => "pr",
            Self::Full => "full",
        }
    }
}

/// Scenarios the PR profile must exercise.
pub const PR_SCENARIOS: &[&str] = &["install", "confirm", "recovery", "negative-identity"];
/// Scenarios the full profile must exercise. These names are emitted only when the Docker harness
/// actually ran the matching packaged scenario.
pub const FULL_SCENARIOS: &[&str] = &[
    "install",
    "confirm",
    "baseline",
    "upgrade",
    "rollback",
    "recovery",
    "negative-identity",
];

/// Inputs for one qualification predicate.
#[derive(Debug, Clone)]
pub struct PredicateInput {
    /// Directory containing the exact release assets.
    pub dist: PathBuf,
    /// Release tag, for example `v0.2.0`.
    pub tag: String,
    /// Qualification profile.
    pub profile: Profile,
    /// Source commit.
    pub source_sha: String,
    /// Source ref, which must be `refs/tags/<tag>`.
    pub source_ref: String,
    /// GitHub release id; numeric and non-empty.
    pub release_id: String,
    /// GitHub Actions workflow run id.
    pub run_id: u64,
    /// GitHub Actions workflow run attempt.
    pub run_attempt: u32,
    /// Commit of the protected qualification harness.
    pub harness_sha: String,
    /// Scenarios the harness reported as passed.
    pub scenarios: Vec<String>,
    /// Completion time in Unix seconds.
    pub completed_at: u64,
    /// Digest from the signed release evidence.
    pub expected_manual_sha256: String,
    /// Digest from the signed release evidence.
    pub expected_managed_sha256: String,
}

/// The signed qualification evidence for one exact release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Predicate {
    /// Predicate schema.
    pub schema: u32,
    /// Release tag.
    pub tag: String,
    /// Source commit.
    pub source_sha: String,
    /// Source ref.
    pub source_ref: String,
    /// GitHub release id.
    pub release_id: String,
    /// Workflow run id.
    pub run_id: u64,
    /// Workflow run attempt.
    pub run_attempt: u32,
    /// Protected harness commit.
    pub harness_sha: String,
    /// Qualified platform.
    pub platform: String,
    /// Qualification suite identity.
    pub suite: String,
    /// Profile that was exercised.
    pub profile: Profile,
    /// Scenarios that passed.
    pub scenarios: Vec<String>,
    /// Completion time in Unix seconds.
    pub completed_at: u64,
    /// Manual archive digest.
    pub manual_sha256: String,
    /// Managed archive digest.
    pub managed_sha256: String,
    /// Installer digest.
    pub installer_sha256: String,
    /// Desktop launcher digest.
    pub launcher_sha256: String,
    /// Initial install script digest.
    pub install_sha256: String,
    /// Host installer digest.
    pub host_sha256: String,
    /// Deterministic systemd units digest from the manual archive.
    pub units_sha256: String,
    /// Independent recovery binary digest, when the release ships one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recover_sha256: Option<String>,
}

impl Predicate {
    /// Hashes the exact release assets, compares signed evidence and validates every identity.
    ///
    /// # Errors
    ///
    /// Fails closed on an invalid tag/SHA/ref/release id, an all-zero digest, an unsupported
    /// scenario set, a missing required asset or a digest that differs from the signed evidence.
    pub fn build(input: PredicateInput) -> Result<Self, Error> {
        validate_tag(&input.tag)?;
        validate_source_sha(&input.source_sha)?;
        validate_source_sha(&input.harness_sha)?;
        validate_release_id(&input.release_id)?;
        if input.run_id == 0 || input.run_attempt == 0 {
            return Err(Error::InvalidRunIdentity);
        }
        let expected_ref = format!("refs/tags/{}", input.tag);
        if input.source_ref != expected_ref {
            return Err(Error::SourceRefMismatch {
                actual: input.source_ref,
                tag: input.tag,
            });
        }
        validate_scenarios(input.profile, &input.scenarios)?;
        validate_sha(&input.expected_manual_sha256)?;
        validate_sha(&input.expected_managed_sha256)?;

        let manual = manual_asset(&input.tag);
        let managed = managed_asset(&input.tag);
        let installer = installer("x86_64");
        let launcher = LAUNCHER.to_owned();
        let install = INSTALL.to_owned();
        let host = installer.clone();
        let recover = recover("x86_64");

        let manual_sha256 = hash_required(&input.dist, &manual)?;
        let managed_sha256 = hash_required(&input.dist, &managed)?;
        if manual_sha256 != input.expected_manual_sha256 {
            return Err(Error::DigestMismatch {
                asset: manual,
                expected: input.expected_manual_sha256,
                actual: manual_sha256,
            });
        }
        if managed_sha256 != input.expected_managed_sha256 {
            return Err(Error::DigestMismatch {
                asset: managed,
                expected: input.expected_managed_sha256,
                actual: managed_sha256,
            });
        }
        let installer_sha256 = hash_required(&input.dist, &installer)?;
        let launcher_sha256 = hash_required(&input.dist, &launcher)?;
        let install_sha256 = hash_required(&input.dist, &install)?;
        let host_sha256 = hash_required(&input.dist, &host)?;
        let units_sha256 = units_digest(&input.dist.join(&manual))?;
        let recover_sha256 = hash_optional(&input.dist, &recover)?;
        verify_candidate_assets(
            &input.dist,
            &[
                (&manual, &manual_sha256),
                (&managed, &managed_sha256),
                (&installer, &installer_sha256),
                (&launcher, &launcher_sha256),
                (&install, &install_sha256),
                (&host, &host_sha256),
            ],
            recover_sha256.as_ref().map(|digest| (&recover, digest)),
            Some(&units_sha256),
        )?;

        Ok(Self {
            schema: PREDICATE_SCHEMA,
            tag: input.tag,
            source_sha: input.source_sha,
            source_ref: input.source_ref,
            release_id: input.release_id,
            run_id: input.run_id,
            run_attempt: input.run_attempt,
            harness_sha: input.harness_sha,
            platform: QUALIFICATION_PLATFORM.to_owned(),
            suite: QUALIFICATION_SUITE.to_owned(),
            profile: input.profile,
            scenarios: input.scenarios,
            completed_at: input.completed_at,
            manual_sha256,
            managed_sha256,
            installer_sha256,
            launcher_sha256,
            install_sha256,
            host_sha256,
            units_sha256,
            recover_sha256,
        })
    }

    /// Revalidates a predicate read from disk or an attestation.
    ///
    /// # Errors
    ///
    /// Fails closed on an unknown schema, unsupported suite/platform/profile, malformed digest,
    /// invalid identity or an incomplete scenario set.
    pub fn verify(&self) -> Result<(), Error> {
        if self.schema != PREDICATE_SCHEMA {
            return Err(Error::UnsupportedPredicateSchema(self.schema));
        }
        if self.suite != QUALIFICATION_SUITE {
            return Err(Error::UnsupportedSuite(self.suite.clone()));
        }
        if self.platform != QUALIFICATION_PLATFORM {
            return Err(Error::UnsupportedPlatform(self.platform.clone()));
        }
        validate_tag(&self.tag)?;
        validate_source_sha(&self.source_sha)?;
        validate_source_sha(&self.harness_sha)?;
        validate_release_id(&self.release_id)?;
        if self.run_id == 0 || self.run_attempt == 0 {
            return Err(Error::InvalidRunIdentity);
        }
        let expected_ref = format!("refs/tags/{}", self.tag);
        if self.source_ref != expected_ref {
            return Err(Error::SourceRefMismatch {
                actual: self.source_ref.clone(),
                tag: self.tag.clone(),
            });
        }
        validate_scenarios(self.profile, &self.scenarios)?;
        for (name, digest) in [
            ("manualSha256", &self.manual_sha256),
            ("managedSha256", &self.managed_sha256),
            ("installerSha256", &self.installer_sha256),
            ("launcherSha256", &self.launcher_sha256),
            ("installSha256", &self.install_sha256),
            ("hostSha256", &self.host_sha256),
            ("unitsSha256", &self.units_sha256),
        ] {
            validate_sha(digest).map_err(|_| Error::InvalidDigest {
                field: name.to_owned(),
                value: digest.clone(),
            })?;
        }
        if let Some(digest) = &self.recover_sha256 {
            validate_sha(digest)?;
        }
        Ok(())
    }

    /// Serializes the predicate as pretty JSON with a trailing newline.
    ///
    /// # Errors
    ///
    /// Fails when the value cannot be serialized.
    pub fn to_json(&self) -> Result<Vec<u8>, Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Writes the predicate atomically (temp + `sync_all` + rename).
    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let bytes = self.to_json()?;
        atomic_write(path, &bytes).map_err(|source| Error::WritePredicate {
            path: path.to_path_buf(),
            source,
        })
    }
}

/// Machine-readable result emitted by the lifecycle harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LifecycleResult {
    /// Harness suite identity.
    pub suite: String,
    /// Profile that ran.
    pub profile: Profile,
    /// Scenarios that passed.
    pub scenarios: Vec<String>,
}

/// Canonical manual asset name.
#[must_use]
pub fn manual_asset(tag: &str) -> String {
    manual(tag, "x86_64")
}

/// Canonical managed asset name.
#[must_use]
pub fn managed_asset(tag: &str) -> String {
    managed(tag, "x86_64")
}

/// Canonical installer asset name.
pub const INSTALLER_ASSET: &str = "zerodeck-install-linux-x86_64";
/// Canonical launcher asset name.
pub const LAUNCHER_ASSET: &str = "ZeroDeck-Install.desktop";
/// Canonical install script asset name.
pub const INSTALL_ASSET: &str = "install.sh";

fn validate_scenarios(profile: Profile, scenarios: &[String]) -> Result<(), Error> {
    if scenarios.is_empty() {
        return Err(Error::EmptyScenarios);
    }
    let allowed = match profile {
        Profile::Pr => PR_SCENARIOS,
        Profile::Full => FULL_SCENARIOS,
    };
    let mut seen = std::collections::BTreeSet::new();
    for scenario in scenarios {
        if !seen.insert(scenario) {
            return Err(Error::DuplicateScenario(scenario.clone()));
        }
        if !allowed.contains(&scenario.as_str()) {
            return Err(Error::UnknownScenario(scenario.clone()));
        }
    }
    for required in match profile {
        Profile::Pr => PR_SCENARIOS,
        Profile::Full => FULL_SCENARIOS,
    } {
        if !seen.iter().any(|value| value == required) {
            return Err(Error::MissingScenario((*required).to_owned()));
        }
    }
    Ok(())
}

fn validate_release_id(value: &str) -> Result<(), Error> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::InvalidReleaseId(value.to_owned()));
    }
    Ok(())
}

fn verify_candidate_assets(
    dist: &Path,
    assets: &[(&String, &String)],
    recover: Option<(&String, &String)>,
    units: Option<&String>,
) -> Result<(), Error> {
    let path = dist.join(CANDIDATE);
    let document: serde_json::Value = crate::util::read_json(&path).map_err(|error| {
        Error::InvalidCandidate(format!(
            "cannot read {} while checking self-hashes: {error}",
            path.display()
        ))
    })?;
    let table = document
        .get("assets")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| Error::InvalidCandidate(format!("{} has no asset table", path.display())))?;
    let mut checked: Vec<(&String, &String)> = assets.to_vec();
    if let Some(recover) = recover {
        checked.push(recover);
    }
    for (name, actual) in checked {
        let expected = table
            .get(name.as_str())
            .and_then(|record| record.get("sha256"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                Error::InvalidCandidate(format!("candidate.json does not list {name}"))
            })?;
        if expected != actual.as_str() {
            return Err(Error::DigestMismatch {
                asset: name.clone(),
                expected: expected.to_owned(),
                actual: actual.clone(),
            });
        }
    }
    if let Some(units) = units
        && let Some(expected) = document
            .get("unitsSha256")
            .and_then(serde_json::Value::as_str)
        && expected != units.as_str()
    {
        return Err(Error::DigestMismatch {
            asset: "systemd units".to_owned(),
            expected: expected.to_owned(),
            actual: units.clone(),
        });
    }
    Ok(())
}

fn validate_sha(value: &str) -> Result<(), Error> {
    let valid = value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && value.bytes().any(|byte| byte != b'0');
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidDigest {
            field: "sha256".to_owned(),
            value: value.to_owned(),
        })
    }
}

#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn units_digest(manual: &Path) -> Result<String, Error> {
    let file = File::open(manual).map_err(|source| Error::ReadAsset {
        asset: manual.display().to_string(),
        source,
    })?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut entries = Vec::new();
    for entry in archive.entries().map_err(|source| Error::ReadAsset {
        asset: manual.display().to_string(),
        source,
    })? {
        let mut entry = entry.map_err(|source| Error::ReadAsset {
            asset: manual.display().to_string(),
            source,
        })?;
        let path = entry
            .path()
            .map_err(|source| Error::ReadAsset {
                asset: manual.display().to_string(),
                source,
            })?
            .to_string_lossy()
            .into_owned();
        if !path.contains("/systemd/") || !(path.ends_with(".service") || path.ends_with(".timer"))
        {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|source| Error::ReadAsset {
                asset: manual.display().to_string(),
                source,
            })?;
        entries.push((path, bytes));
    }
    if entries.is_empty() {
        return Err(Error::MissingAsset {
            asset: "systemd units in the manual archive".to_owned(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "no units"),
        });
    }
    Ok(zerodeck_protocol::units_digest(entries))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        ".{}.tmp.{}",
        path.file_name()
            .map_or_else(|| "predicate".into(), |name| name.to_string_lossy()),
        uuid::Uuid::new_v4()
    ));
    let result = (|| {
        use std::io::Write as _;
        let mut file = File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn validate_tag(tag: &str) -> Result<(), Error> {
    let version = tag
        .strip_prefix('v')
        .ok_or_else(|| Error::InvalidTag(tag.to_owned()))?;
    let parsed = Version::parse(version).map_err(|_| Error::InvalidTag(tag.to_owned()))?;
    if parsed.major == 0 && parsed.minor == 0 && parsed.patch == 0 {
        return Err(Error::InvalidTag(tag.to_owned()));
    }
    Ok(())
}

fn validate_source_sha(sha: &str) -> Result<(), Error> {
    let valid = sha.len() == 40
        && sha
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && sha.bytes().any(|byte| byte != b'0');
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidSourceSha(sha.to_owned()))
    }
}

fn hash_required(dist: &Path, name: &str) -> Result<String, Error> {
    hash_optional(dist, name)?.ok_or_else(|| {
        let source = std::io::Error::new(std::io::ErrorKind::NotFound, "missing required asset");
        Error::MissingAsset {
            asset: name.to_owned(),
            source,
        }
    })
}

fn hash_optional(dist: &Path, name: &str) -> Result<Option<String>, Error> {
    let path = dist.join(name);
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(Error::ReadAsset {
                asset: path.display().to_string(),
                source,
            });
        }
    };
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| Error::ReadAsset {
            asset: path.display().to_string(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(Some(hex::encode(hasher.finalize())))
}

impl From<std::io::Error> for Error {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            path: PathBuf::from("<unknown>"),
            source,
        }
    }
}

/// Release tooling errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The tag is not a `v<SemVer>` release tag.
    #[error("invalid tag: {0}")]
    InvalidTag(String),
    /// The source SHA is not a 40-character lowercase commit.
    #[error("invalid source SHA: {0}")]
    InvalidSourceSha(String),
    /// The source ref is not the exact tag ref.
    #[error("source ref {actual} does not match refs/tags/{tag}")]
    SourceRefMismatch {
        /// Ref supplied by the caller.
        actual: String,
        /// Expected tag.
        tag: String,
    },
    /// The release id is not a non-empty number.
    #[error("invalid release id: {0:?}")]
    InvalidReleaseId(String),
    /// The workflow run id or attempt is zero.
    #[error("qualification requires a positive run id and attempt")]
    InvalidRunIdentity,
    /// A digest is malformed or all zeroes.
    #[error("invalid {field}: {value:?}")]
    InvalidDigest {
        /// Field name.
        field: String,
        /// Supplied value.
        value: String,
    },
    /// The candidate manifest cannot prove the exact packaged bytes.
    #[error("invalid candidate manifest: {0}")]
    InvalidCandidate(String),
    /// A digest differs from the signed release evidence.
    #[error("digest mismatch for {asset}: expected {expected}, got {actual}")]
    DigestMismatch {
        /// Asset name.
        asset: String,
        /// Signed digest.
        expected: String,
        /// Actual digest.
        actual: String,
    },
    /// The scenario is listed twice.
    #[error("duplicate qualification scenario: {0}")]
    DuplicateScenario(String),
    /// The scenario is not part of the suite.
    #[error("unknown qualification scenario: {0}")]
    UnknownScenario(String),
    /// A required profile scenario is missing.
    #[error("missing qualification scenario: {0}")]
    MissingScenario(String),
    /// The predicate schema is unknown.
    #[error("unsupported qualification predicate schema: {0}")]
    UnsupportedPredicateSchema(u32),
    /// The predicate suite is unknown.
    #[error("unsupported qualification suite: {0}")]
    UnsupportedSuite(String),
    /// The predicate platform is unsupported.
    #[error("unsupported qualification platform: {0}")]
    UnsupportedPlatform(String),
    /// The qualification profile is unknown.
    #[error("unknown profile: {0}")]
    InvalidProfile(String),
    /// The scenario list is empty.
    #[error("qualification needs at least one scenario")]
    EmptyScenarios,
    /// A required asset is missing.
    #[error("missing required asset {asset}: {source}")]
    MissingAsset {
        /// Asset name.
        asset: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// An asset could not be read.
    #[error("cannot read asset {asset}: {source}")]
    ReadAsset {
        /// Asset path.
        asset: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// The predicate could not be serialized.
    #[error("cannot serialize predicate: {0}")]
    Serialize(#[from] serde_json::Error),
    /// The predicate could not be written.
    #[error("cannot write predicate {path}: {source}")]
    WritePredicate {
        /// Output path.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// A filesystem operation failed.
    #[error("filesystem error at `{path}`: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// A command could not be started.
    #[error("cannot run `{program}`: {source}")]
    Command {
        /// Program.
        program: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// A command exited unsuccessfully.
    #[error("`{command}` exited {status}: {stderr}{stdout}")]
    CommandFailed {
        /// Command line with secrets redacted.
        command: String,
        /// Exit status.
        status: String,
        /// Standard error.
        stderr: String,
        /// Standard output.
        stdout: String,
    },
    /// An HTTP request failed.
    #[error("HTTP request to `{url}` failed: {source}")]
    Http {
        /// URL.
        url: String,
        /// Underlying error.
        source: Box<reqwest::Error>,
    },
    /// A release operation was rejected.
    #[error("release: {0}")]
    Release(String),
    /// Provenance or qualification evidence was rejected.
    #[error("provenance: {0}")]
    Provenance(String),
    /// Stable signing requires qualification evidence that is not available.
    #[error("qualification: {0}")]
    QualificationMissing(String),
    /// A channel document or signing operation failed.
    #[error("channel: {0}")]
    Channel(String),
    /// A publish or reconcile operation failed.
    #[error("publish: {0}")]
    Publish(String),
    /// Packaging a release archive failed.
    #[error("package: {0}")]
    Package(String),
    /// A preview publisher operation failed.
    #[error("preview: {0}")]
    Preview(String),
    /// A version marker or lockfile is inconsistent.
    #[error("versions: {0}")]
    Versions(String),
}
