//! Release tooling shared library. Not distributed on the Steam Deck.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use semver::Version;
use serde::Serialize;
use sha2::{Digest as _, Sha256};

/// Current qualification predicate schema.
pub const PREDICATE_SCHEMA: u32 = 2;
/// Qualification suite identity.
pub const QUALIFICATION_SUITE: &str = "lifecycle-v2";
/// Only `x86_64` Linux artifacts are qualified for the Steam Deck.
pub const QUALIFICATION_PLATFORM: &str = "linux-x86_64";

/// Qualification profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
    /// GitHub release or draft id.
    pub release_id: String,
    /// GitHub Actions workflow run id.
    pub run_id: u64,
    /// GitHub Actions workflow run attempt.
    pub run_attempt: u32,
    /// Scenarios that passed.
    pub scenarios: Vec<String>,
    /// Completion time in Unix seconds.
    pub completed_at: u64,
}

/// The signed qualification evidence for one exact release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Predicate {
    /// Predicate schema.
    pub schema: u32,
    /// Release tag.
    pub tag: String,
    /// Source commit.
    pub source_sha: String,
    /// Source ref.
    pub source_ref: String,
    /// GitHub release or draft id.
    pub release_id: String,
    /// Workflow run id.
    pub run_id: u64,
    /// Workflow run attempt.
    pub run_attempt: u32,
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
    /// Independent recovery binary digest, when the release ships one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recover_sha256: Option<String>,
}

impl Predicate {
    /// Hashes the exact release assets and validates every identity field.
    ///
    /// # Errors
    ///
    /// Fails closed on an invalid tag/SHA/ref, an empty scenario list or a missing required
    /// asset.
    pub fn build(input: PredicateInput) -> Result<Self, Error> {
        validate_tag(&input.tag)?;
        validate_source_sha(&input.source_sha)?;
        let expected_ref = format!("refs/tags/{}", input.tag);
        if input.source_ref != expected_ref {
            return Err(Error::SourceRefMismatch {
                actual: input.source_ref,
                tag: input.tag,
            });
        }
        if input.scenarios.is_empty() || input.scenarios.iter().any(String::is_empty) {
            return Err(Error::EmptyScenarios);
        }

        let manual = format!("zerodeck-{}-linux-x86_64.tar.gz", input.tag);
        let managed = format!("zerodeck-{}-linux-x86_64.managed.tar.gz", input.tag);
        let installer = "zerodeck-install-linux-x86_64".to_owned();
        let launcher = "ZeroDeck-Install.desktop".to_owned();
        let install = "install.sh".to_owned();
        let recover = "zerodeck-recover-linux-x86_64".to_owned();

        let manual_sha256 = hash_required(&input.dist, &manual)?;
        let managed_sha256 = hash_required(&input.dist, &managed)?;
        let installer_sha256 = hash_required(&input.dist, &installer)?;
        let launcher_sha256 = hash_required(&input.dist, &launcher)?;
        let install_sha256 = hash_required(&input.dist, &install)?;
        let recover_sha256 = hash_optional(&input.dist, &recover)?;

        Ok(Self {
            schema: PREDICATE_SCHEMA,
            tag: input.tag,
            source_sha: input.source_sha,
            source_ref: input.source_ref,
            release_id: input.release_id,
            run_id: input.run_id,
            run_attempt: input.run_attempt,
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
            recover_sha256,
        })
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
}

fn validate_tag(tag: &str) -> Result<(), Error> {
    let version = tag
        .strip_prefix('v')
        .ok_or_else(|| Error::InvalidTag(tag.to_owned()))?;
    Version::parse(version).map_err(|_| Error::InvalidTag(tag.to_owned()))?;
    Ok(())
}

fn validate_source_sha(sha: &str) -> Result<(), Error> {
    let valid = sha.len() == 40
        && sha
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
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
}
