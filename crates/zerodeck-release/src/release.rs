//! Release planning, candidate verification and the tag-only cut.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Error;
use crate::github::{Gh, Release};
use crate::provenance::{self, Allowlist};
use crate::publish::asset_table;
use crate::tag::ReleaseTag;
use crate::util::{TempDir, read_json, sha256_file, write_bytes, write_json};

/// One release plan derived from git history and immutable releases.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// Schema.
    pub schema: u32,
    /// Channel.
    pub channel: String,
    /// Source commit.
    pub source_sha: String,
    /// Version floor.
    pub version_floor: String,
    /// Stable floor.
    pub stable_floor: String,
    /// Commit used as the version baseline.
    pub version_base_sha: String,
    /// Planned version.
    pub version: String,
    /// Planned tag.
    pub tag: String,
    /// Next stable version.
    pub next_stable: String,
    /// Previous stable tag.
    pub previous_stable_tag: Option<String>,
    /// Previous stable source commit.
    pub previous_stable_source_sha: Option<String>,
    /// Notes baseline commit.
    pub notes_base_sha: String,
    /// Notes baseline tag.
    pub notes_base_tag: Option<String>,
    /// Changelog baseline ref.
    pub changelog_base_ref: String,
    /// Highest reserved beta number.
    pub reserved_beta: u64,
    /// Active draft that can be resumed.
    pub active_draft: Option<ActiveDraft>,
    /// A blocker that forbids the cut.
    pub blocked_reason: Option<String>,
}

/// One draft that may be resumed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveDraft {
    /// Release id.
    pub id: u64,
    /// Tag.
    pub tag: String,
    /// Source commit.
    pub source: Option<String>,
    /// Whether this draft can be resumed for the same source/channel.
    pub resumable: bool,
}

/// Candidate decision consumed by the release pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CandidateOutcome {
    /// Tag.
    pub tag: String,
    /// `draft` or `published`.
    pub state: String,
    /// Whether a build is needed.
    pub needs_build: u8,
    /// Whether qualification is needed.
    pub needs_qualify: u8,
    /// Version.
    pub version: String,
    /// OCI image digest.
    pub image_digest: String,
    /// Manual archive digest.
    pub manual_sha256: String,
    /// Managed archive digest.
    pub managed_sha256: String,
    /// Qualification profile.
    pub profile: String,
}

/// Options for `candidate --verify`.
#[derive(Debug, Clone)]
pub struct CandidateOptions {
    /// Repository root (for the allowlist).
    pub root: PathBuf,
    /// Release tag.
    pub tag: String,
    /// Optional release id.
    pub release_id: Option<u64>,
    /// Source commit.
    pub source_sha: String,
    /// Channel.
    pub channel: String,
    /// Operation.
    pub operation: String,
    /// Work directory.
    pub work_dir: PathBuf,
}

/// Verifies a draft or published candidate and reports what the pipeline must do.
#[allow(clippy::too_many_lines)]
pub fn verify_candidate(gh: &Gh, options: &CandidateOptions) -> Result<CandidateOutcome, Error> {
    if options.channel != "stable" && options.channel != "beta" {
        return Err(Error::Release(
            "--channel must be stable or beta".to_owned(),
        ));
    }
    crate::tag::ReleaseTag::parse(&options.tag)?;
    if options.operation != "release"
        && options.operation != "prepare"
        && options.operation != "publish"
    {
        return Err(Error::Release(
            "--operation must be release, prepare or publish".to_owned(),
        ));
    }
    let release = match options.release_id {
        Some(id) => gh
            .release(id)?
            .ok_or_else(|| Error::Release(format!("release {id} not found")))?,
        None => gh
            .release_by_tag(&options.tag)?
            .ok_or_else(|| Error::Release(format!("release {} not found", options.tag)))?,
    };
    if release.tag_name != options.tag {
        return Err(Error::Release(format!(
            "release id names {}, expected {}",
            release.tag_name, options.tag
        )));
    }
    if release.prerelease != (options.channel == "beta") {
        return Err(Error::Release(format!(
            "{} does not belong to the {} channel",
            options.tag, options.channel
        )));
    }
    let expected_profile = if options.channel == "stable" {
        "full"
    } else {
        "pr"
    };
    let work = &options.work_dir;
    std::fs::create_dir_all(work).map_err(|source| Error::Io {
        path: work.clone(),
        source,
    })?;
    if !release.draft {
        if !release.immutable {
            return Err(Error::Release(format!(
                "{} is published but not immutable",
                options.tag
            )));
        }
        if options.operation != "publish" {
            return Err(Error::Release(format!(
                "{} is already published; only reconcile can run",
                options.tag
            )));
        }
        let manifest_path = download_named(gh, &release, "candidate.json", work)?;
        let manifest: Value = read_json(&manifest_path)?;
        provenance::verify_build(
            gh,
            &manifest_path,
            &options.tag,
            &options.source_sha,
            &format!("refs/tags/{}", options.tag),
        )?;
        validate_manifest(
            &manifest,
            &options.tag,
            &options.channel,
            &options.source_sha,
            expected_profile,
            release.id,
        )?;
        let assets = manifest
            .get("assets")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::Release("candidate.json has no asset table".to_owned()))?;
        return Ok(CandidateOutcome {
            tag: options.tag.clone(),
            state: "published".to_owned(),
            needs_build: 0,
            needs_qualify: 0,
            version: options.tag.trim_start_matches('v').to_owned(),
            image_digest: manifest
                .get("imageDigest")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            manual_sha256: asset_digest(
                assets,
                &format!("zerodeck-{}-linux-x86_64.tar.gz", options.tag),
            ),
            managed_sha256: asset_digest(
                assets,
                &format!("zerodeck-{}-linux-x86_64.managed.tar.gz", options.tag),
            ),
            profile: expected_profile.to_owned(),
        });
    }
    if options.source_sha.len() == 40
        && release.target_commitish.len() == 40
        && release.target_commitish != options.source_sha
    {
        return Err(Error::Release(format!(
            "draft {} targets {}, expected {}",
            options.tag, release.target_commitish, options.source_sha
        )));
    }
    let Some(_candidate_asset) = release.asset("candidate.json") else {
        if options.operation == "publish" {
            return Err(Error::Release(format!(
                "draft {} has no candidate.json; run prepare first",
                options.tag
            )));
        }
        if !release.assets.is_empty() {
            return Err(Error::Release(format!(
                "draft {} has assets but no candidate.json; abandon it instead of rebuilding",
                options.tag
            )));
        }
        return Ok(CandidateOutcome {
            tag: options.tag.clone(),
            state: "draft".to_owned(),
            needs_build: 1,
            needs_qualify: 1,
            version: options.tag.trim_start_matches('v').to_owned(),
            image_digest: String::new(),
            manual_sha256: String::new(),
            managed_sha256: String::new(),
            profile: expected_profile.to_owned(),
        });
    };
    let manifest_path = download_named(gh, &release, "candidate.json", work)?;
    let manifest: Value = read_json(&manifest_path)?;
    provenance::verify_build(
        gh,
        &manifest_path,
        &options.tag,
        &options.source_sha,
        &format!("refs/tags/{}", options.tag),
    )?;
    validate_manifest(
        &manifest,
        &options.tag,
        &options.channel,
        &options.source_sha,
        expected_profile,
        options.release_id.unwrap_or(release.id),
    )?;
    let assets = manifest
        .get("assets")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Release("candidate.json has no asset table".to_owned()))?;
    for name in required_assets(&options.tag) {
        let declared = assets.get(&name);
        let actual = release.asset(&name);
        if declared.is_none() || actual.is_none() {
            return Err(Error::Release(format!(
                "candidate.json or draft is missing {name}"
            )));
        }
    }
    let managed_name = crate::assets::managed(&options.tag, "x86_64");
    let managed = download_named(gh, &release, &managed_name, work)?;
    let expected = asset_digest(assets, &managed_name);
    if sha256_file(&managed)? != expected {
        return Err(Error::Release(
            "the draft managed archive does not match candidate.json".to_owned(),
        ));
    }
    let mut needs_qualify = 1;
    let source_ref = format!("refs/tags/{}", options.tag);
    match provenance::verify_qualification(
        gh,
        &managed,
        &options.tag,
        expected_profile,
        &provenance::QualificationExpectation {
            source_sha: &options.source_sha,
            source_ref: &source_ref,
            release_id: Some(release.id),
            release: Some(&release),
        },
    ) {
        Ok(()) => needs_qualify = 0,
        Err(Error::QualificationMissing(_)) => {
            let allowlist = Allowlist::load(
                &options
                    .root
                    .join("deploy/update/qualification-allowlist.json"),
            )?;
            let manual_name = crate::assets::manual(&options.tag, "x86_64");
            if allowlist.contains(
                &options.tag,
                &options.source_sha,
                &asset_digest(assets, &manual_name),
                &expected,
                expected_profile,
            ) {
                needs_qualify = 0;
            }
        }
        Err(error) => return Err(error),
    }
    if needs_qualify == 1 && options.operation == "publish" {
        return Err(Error::Release(format!(
            "{} has no verified release-qualification/v2 evidence; run prepare first",
            options.tag
        )));
    }
    Ok(CandidateOutcome {
        tag: options.tag.clone(),
        state: "draft".to_owned(),
        needs_build: 0,
        needs_qualify,
        version: options.tag.trim_start_matches('v').to_owned(),
        image_digest: manifest
            .get("imageDigest")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        manual_sha256: asset_digest(
            assets,
            &format!("zerodeck-{}-linux-x86_64.tar.gz", options.tag),
        ),
        managed_sha256: expected,
        profile: expected_profile.to_owned(),
    })
}

fn download_named(
    gh: &Gh,
    release: &Release,
    name: &str,
    directory: &Path,
) -> Result<PathBuf, Error> {
    let asset = release
        .asset(name)
        .ok_or_else(|| Error::Release(format!("{} has no {name}", release.tag_name)))?;
    let path = directory.join(name);
    gh.download_asset(asset.id, &path)?;
    Ok(path)
}

fn asset_digest(assets: &serde_json::Map<String, Value>, name: &str) -> String {
    assets
        .get(name)
        .and_then(|asset| asset.get("sha256"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn required_assets(tag: &str) -> Vec<String> {
    let mut assets = crate::assets::checksum_assets(tag, "x86_64");
    assets.push(crate::assets::SUMS.to_owned());
    assets
}

fn validate_manifest(
    manifest: &Value,
    tag: &str,
    channel: &str,
    source_sha: &str,
    profile: &str,
    release_id: u64,
) -> Result<(), Error> {
    if manifest.get("schema").and_then(Value::as_u64) != Some(1) {
        return Err(Error::Release("candidate.json is not schema 1".to_owned()));
    }
    for (key, expected) in [
        ("tag", tag),
        ("version", tag.trim_start_matches('v')),
        ("channel", channel),
        ("sourceSha", source_sha),
        ("releaseSha", source_sha),
        ("qualificationProfile", profile),
    ] {
        if manifest.get(key).and_then(Value::as_str) != Some(expected) {
            return Err(Error::Release(format!(
                "candidate.json {key} is {:?}, expected {expected:?}",
                manifest.get(key)
            )));
        }
    }
    if manifest.get("releaseId").and_then(Value::as_u64) != Some(release_id) {
        return Err(Error::Release(
            "candidate.json names a different release id".to_owned(),
        ));
    }
    Ok(())
}

/// Options for `cut`.
#[derive(Debug, Clone)]
pub struct CutOptions {
    /// Repository root.
    pub root: PathBuf,
    /// Channel.
    pub channel: String,
    /// Operation.
    pub operation: String,
    /// Optional explicit source.
    pub sha: Option<String>,
    /// Optional explicit version.
    pub version: Option<String>,
    /// Optional explicit tag (publish only).
    pub tag: Option<String>,
    /// Offline git-cliff.
    pub offline: bool,
    /// Git-cliff binary.
    pub cliff: String,
}

/// Result of a cut or publish dispatch.
#[derive(Debug, Clone, Serialize)]
pub struct CutOutcome {
    /// Tag.
    pub tag: String,
    /// Version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Release id.
    pub release_id: u64,
    /// Source commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_sha: Option<String>,
    /// Whether an existing draft was resumed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumed: Option<bool>,
    /// Workflow dispatch response.
    #[serde(flatten)]
    pub dispatch: Value,
}

/// Cuts a release (or dispatches publish for an existing candidate).
#[allow(clippy::too_many_lines)]
pub fn cut(gh: &Gh, options: &CutOptions) -> Result<CutOutcome, Error> {
    if options.channel != "stable" && options.channel != "beta" {
        return Err(Error::Release(
            "--channel must be beta or stable".to_owned(),
        ));
    }
    if !matches!(
        options.operation.as_str(),
        "release" | "prepare" | "publish"
    ) {
        return Err(Error::Release(format!(
            "--operation must be release, prepare or publish, got {}",
            options.operation
        )));
    }
    if options.operation == "publish" {
        let mut tag = options.tag.clone();
        if tag.is_none()
            && let Some(version) = &options.version
        {
            tag = Some(format!("v{}", version.trim_start_matches('v')));
        }
        let candidate = match find_draft(gh, tag.as_deref(), &options.channel)? {
            Some(candidate) => candidate,
            None => find_published(gh, tag.as_deref(), &options.channel)?,
        };
        let dispatch = dispatch_publish(
            gh,
            &candidate.tag_name,
            candidate.id,
            &options.channel,
            "publish",
        )?;
        return Ok(CutOutcome {
            tag: candidate.tag_name,
            version: None,
            release_id: candidate.id,
            source_sha: None,
            resumed: None,
            dispatch,
        });
    }
    let source = match &options.sha {
        Some(sha) => sha.clone(),
        None => git(&options.root, &["rev-parse", "origin/main"])?
            .trim()
            .to_owned(),
    };
    let plan = compute_plan(
        gh,
        &options.root,
        &options.channel,
        &source,
        &options.cliff,
        options.version.as_deref(),
    )?;
    if let Some(reason) = &plan.blocked_reason {
        return Err(Error::Release(reason.clone()));
    }
    if let Some(draft) = &plan.active_draft
        && draft.resumable
    {
        let dispatch = dispatch_publish(
            gh,
            &draft.tag,
            draft.id,
            &options.channel,
            &options.operation,
        )?;
        return Ok(CutOutcome {
            tag: draft.tag.clone(),
            version: Some(plan.version),
            release_id: draft.id,
            source_sha: Some(source),
            resumed: Some(true),
            dispatch,
        });
    }
    let work = TempDir::new("zerodeck-cut")?;
    let clone = work.path().join("clone");
    git(
        &options.root,
        &[
            "clone",
            "--quiet",
            &options.root.display().to_string(),
            &clone.display().to_string(),
        ],
    )?;
    git(&clone, &["checkout", "--quiet", &source])?;
    bump_version(&clone, &plan.version)?;
    if options.channel == "stable" {
        let base_changelog = git_show(&options.root, &plan.changelog_base_ref, "CHANGELOG.md")?;
        let top = changelog_top(&base_changelog);
        let previous_ref = match &top {
            Some(top) if tag_exists(&options.root, &format!("v{top}"))? => format!("v{top}"),
            _ => plan.changelog_base_ref.clone(),
        };
        let sections = cliff_output(
            &options.root,
            &clone,
            &source,
            &plan.version_base_sha,
            &plan.tag,
            &options.cliff,
            None,
            options.offline,
            gh.repo(),
        )?;
        let entry = changelog_entry(gh.repo(), &plan.version, &previous_ref, &sections);
        write_bytes(
            &clone.join("CHANGELOG.md"),
            prepend_changelog(&base_changelog, &entry).as_bytes(),
        )?;
    }
    let changes = cliff_output(
        &options.root,
        &clone,
        &source,
        &plan.notes_base_sha,
        &plan.tag,
        &options.cliff,
        Some(
            &options
                .root
                .join("deploy/update/release-notes/body.md.tera"),
        ),
        options.offline,
        gh.repo(),
    )?;
    let highlights = read_highlights(&options.root, &source, &plan.version);
    let body = compose_body(
        &options.channel,
        gh.repo(),
        &plan.version,
        &plan.tag,
        &source,
        plan.notes_base_tag.as_deref(),
        &changes,
        &highlights,
    );
    let mut allowed: BTreeSet<String> = [
        "Cargo.toml",
        "Cargo.lock",
        "fuzz/Cargo.lock",
        "Dockerfile",
        "frontend/package.json",
        "hosts/python/pyproject.toml",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if options.channel == "stable" {
        allowed.insert("CHANGELOG.md".to_owned());
    }
    let changed_files: BTreeSet<String> = git(&clone, &["diff", "--name-only"])?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if changed_files != allowed {
        return Err(Error::Release(format!(
            "the release commit changed unexpected files: {}",
            changed_files.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    let mut add = vec!["add".to_owned()];
    add.extend(allowed.iter().cloned());
    git(&clone, &add.iter().map(String::as_str).collect::<Vec<_>>())?;
    git(
        &clone,
        &[
            "-c",
            "user.name=github-actions[bot]",
            "-c",
            "user.email=41898282+github-actions[bot]@users.noreply.github.com",
            "commit",
            "--quiet",
            "-m",
            &format!("chore(release): cut {}", plan.tag),
            "-m",
            "Generated by zerodeck-release: version markers, lockfiles and changelog only.",
        ],
    )?;
    let commit = git(&clone, &["rev-parse", "HEAD"])?.trim().to_owned();
    git(&clone, &["tag", &plan.tag])?;
    let remote = git(&options.root, &["remote", "get-url", "origin"])?
        .trim()
        .to_owned();
    let mut push = vec![
        "push".to_owned(),
        "--quiet".to_owned(),
        "--atomic".to_owned(),
        remote.clone(),
        format!("refs/tags/{}", plan.tag),
    ];
    let mut command = vec!["-C".to_owned(), clone.display().to_string()];
    if let Ok(token) = std::env::var("GH_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN"))
        && remote.starts_with("https://github.com/")
    {
        use base64::Engine as _;
        let auth =
            base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}"));
        command.extend([
            "-c".to_owned(),
            format!("http.extraheader=AUTHORIZATION: basic {auth}"),
        ]);
    }
    command.append(&mut push);
    if !std::process::Command::new("git")
        .args(&command)
        .status()
        .map_err(|source| Error::Command {
            program: "git".to_owned(),
            source,
        })?
        .success()
    {
        return Err(Error::Release(format!(
            "cannot push the release tag {}",
            plan.tag
        )));
    }
    for _ in 0..15 {
        if gh.tag_exists(&plan.tag)? {
            break;
        }
        sleep(Duration::from_secs(1));
    }
    if !gh.tag_exists(&plan.tag)? {
        return Err(Error::Release(format!(
            "tag {} was pushed but is not visible through the GitHub API",
            plan.tag
        )));
    }
    let payload = serde_json::json!({
        "tag_name": plan.tag,
        "target_commitish": commit,
        "name": plan.tag,
        "body": body,
        "draft": true,
        "prerelease": options.channel == "beta",
    });
    let created = match gh.create_release(&payload) {
        Ok(created) => created,
        Err(error) => {
            // No draft exists, so leaving the tag would block every later cut at this version.
            let _ = gh.delete_tag(&plan.tag);
            return Err(error);
        }
    };
    let Some(release_id) = created.get("id").and_then(Value::as_u64) else {
        let _ = gh.delete_tag(&plan.tag);
        return Err(Error::Release(
            "draft creation returned no numeric release id".to_owned(),
        ));
    };
    if created.get("tag_name").and_then(Value::as_str) != Some(plan.tag.as_str()) {
        let _ = gh.delete_release(release_id);
        let _ = gh.delete_tag(&plan.tag);
        return Err(Error::Release(format!(
            "GitHub attached {:?} to the draft instead of {}; the draft and tag were removed",
            created.get("tag_name"),
            plan.tag
        )));
    }
    let dispatch = dispatch_publish(
        gh,
        &plan.tag,
        release_id,
        &options.channel,
        &options.operation,
    )?;
    Ok(CutOutcome {
        tag: plan.tag,
        version: Some(plan.version),
        release_id,
        source_sha: Some(source),
        resumed: Some(false),
        dispatch,
    })
}

fn dispatch_publish(
    gh: &Gh,
    tag: &str,
    release_id: u64,
    channel: &str,
    operation: &str,
) -> Result<Value, Error> {
    let payload = serde_json::json!({
        "ref": tag,
        "inputs": {
            "tag": tag,
            "release_id": release_id.to_string(),
            "channel": channel,
            "operation": operation,
        },
        "return_run_details": true,
    });
    let body = serde_json::to_vec(&payload)?;
    let args = vec![
        "api".to_owned(),
        "--method".to_owned(),
        "POST".to_owned(),
        format!(
            "repos/{}/actions/workflows/release-pipeline.yml/dispatches",
            gh.repo()
        ),
        "--input".to_owned(),
        "-".to_owned(),
    ];
    let text = crate::util::run_with_input(gh.binary(), &args, None, &body)?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).or(Ok(Value::Null))
}

fn find_draft(gh: &Gh, tag: Option<&str>, channel: &str) -> Result<Option<Release>, Error> {
    let mut drafts: Vec<Release> = gh
        .releases()?
        .into_iter()
        .filter(|release| {
            is_release(release)
                && release.draft
                && tag.is_none_or(|tag| release.tag_name == tag)
                && release.prerelease == (channel == "beta")
        })
        .collect();
    if drafts.is_empty() {
        return Ok(None);
    }
    if drafts.len() > 1 {
        return Err(Error::Release(format!(
            "more than one active draft candidate: {}",
            drafts
                .iter()
                .map(|release| release.tag_name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    Ok(Some(drafts.remove(0)))
}

fn find_published(gh: &Gh, tag: Option<&str>, channel: &str) -> Result<Release, Error> {
    let mut releases: Vec<Release> = gh
        .releases()?
        .into_iter()
        .filter(|release| {
            is_release(release)
                && !release.draft
                && release.immutable
                && tag.is_none_or(|tag| release.tag_name == tag)
                && release.prerelease == (channel == "beta")
        })
        .collect();
    if releases.is_empty() {
        return Err(Error::Release("no published release candidate".to_owned()));
    }
    releases.sort_by(|left, right| {
        let left = ReleaseTag::parse(&left.tag_name).ok();
        let right = ReleaseTag::parse(&right.tag_name).ok();
        match (left, right) {
            (Some(left), Some(right)) => left.version.cmp(&right.version),
            _ => std::cmp::Ordering::Equal,
        }
    });
    Ok(releases.pop().expect("non-empty"))
}

/// Computes the release plan.
#[allow(clippy::too_many_lines)]
pub fn compute_plan(
    gh: &Gh,
    root: &Path,
    channel: &str,
    source: &str,
    cliff: &str,
    explicit_version: Option<&str>,
) -> Result<Plan, Error> {
    if channel != "stable" && channel != "beta" {
        return Err(Error::Release(
            "--channel must be beta or stable".to_owned(),
        ));
    }
    if source.len() != 40 {
        return Err(Error::Release(
            "--sha must be a full 40-character commit".to_owned(),
        ));
    }
    let ancestor = std::process::Command::new("git")
        .args([
            "-C",
            &root.display().to_string(),
            "merge-base",
            "--is-ancestor",
            source,
            "origin/main",
        ])
        .status()
        .map_err(|source| Error::Command {
            program: "git".to_owned(),
            source,
        })?;
    if !ancestor.success() {
        return Err(Error::Release(
            "the release source must be on main".to_owned(),
        ));
    }
    let declared = cargo_version(root, source)?;
    let tags = git_tags(root)?;
    let mut stable_tags: BTreeSet<String> = BTreeSet::new();
    let mut beta_tags: BTreeMap<String, BTreeMap<u64, String>> = BTreeMap::new();
    for tag in &tags {
        if let Ok(parsed) = ReleaseTag::parse(tag) {
            let version = parsed.version.clone();
            let text = format!("{}.{}.{}", version.major, version.minor, version.patch);
            if version.pre.is_empty() {
                stable_tags.insert(text);
            } else {
                let number = version
                    .pre
                    .as_str()
                    .strip_prefix("beta.")
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(0);
                beta_tags
                    .entry(text)
                    .or_default()
                    .insert(number, tag.clone());
            }
        }
    }
    let published = gh.releases()?;
    let published_stable = latest_release(&published, true);
    let drafts: Vec<&Release> = published
        .iter()
        .filter(|release| is_release(release) && release.draft)
        .collect();
    let published_stable_version = published_stable
        .and_then(|release| ReleaseTag::parse(&release.tag_name).ok())
        .map(|tag| {
            format!(
                "{}.{}.{}",
                tag.version.major, tag.version.minor, tag.version.patch
            )
        });
    let mut beta_base_versions: BTreeSet<String> = published
        .iter()
        .filter(|release| !release.draft && release.immutable && release.prerelease)
        .filter_map(|release| ReleaseTag::parse(&release.tag_name).ok())
        .map(|tag| {
            format!(
                "{}.{}.{}",
                tag.version.major, tag.version.minor, tag.version.patch
            )
        })
        .collect();
    beta_base_versions.extend(beta_tags.keys().cloned());
    let mut stable_floor_candidates: Vec<String> = stable_tags.iter().cloned().collect();
    stable_floor_candidates.push(declared.clone());
    if let Some(version) = published_stable_version {
        stable_floor_candidates.push(version);
    }
    let stable_floor = stable_floor_candidates
        .into_iter()
        .max_by_key(|value| parse_stable(value).unwrap_or((0, 0, 0)))
        .ok_or_else(|| Error::Release("no stable version floor".to_owned()))?;
    let beta_base = beta_base_versions
        .into_iter()
        .max_by_key(|value| parse_stable(value).unwrap_or((0, 0, 0)));
    let floor = beta_base.as_ref().map_or_else(
        || stable_floor.clone(),
        |beta| {
            if parse_stable(beta).unwrap_or((0, 0, 0))
                > parse_stable(&stable_floor).unwrap_or((0, 0, 0))
            {
                beta.clone()
            } else {
                stable_floor.clone()
            }
        },
    );
    let (changelog_base_ref, version_base_sha): (String, String) =
        if stable_tags.contains(&stable_floor) {
            let tag = format!("v{stable_floor}");
            let commit = rev_parse(root, &tag)?;
            (commit.clone(), reachable_baseline(root, &tag, source)?)
        } else if stable_floor == declared {
            let migration: Value = read_json(&root.join("deploy/update/release-migration.json"))?;
            let version = migration
                .get("version")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::Release("migration baseline has no version".to_owned()))?;
            let sha = migration
                .get("sha")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::Release("migration baseline has no sha".to_owned()))?;
            if version != declared {
                return Err(Error::Release(format!(
                    "migration baseline declares {version}, but main declares {declared}"
                )));
            }
            if !is_ancestor(root, sha, source) {
                return Err(Error::Release(format!(
                    "migration baseline {sha} is not an ancestor of {source}"
                )));
            }
            if cargo_version(root, sha)? != declared {
                return Err(Error::Release(format!(
                    "migration baseline {sha} does not declare {declared}"
                )));
            }
            (sha.to_owned(), sha.to_owned())
        } else {
            return Err(Error::Release(format!(
                "no commit establishes the stable floor {stable_floor}"
            )));
        };
    let next_stable = bumped_version(root, source, &version_base_sha, &stable_floor, cliff)?;
    let next_stable = if parse_stable(&next_stable).unwrap_or((0, 0, 0))
        < parse_stable(&floor).unwrap_or((0, 0, 0))
    {
        floor.clone()
    } else {
        next_stable
    };
    let no_new_stable_commits = parse_stable(&next_stable) == parse_stable(&stable_floor);
    let reserved_beta_number = reserved_beta(&beta_tags, &next_stable);
    let previous_stable_tag = published_stable.map(|release| release.tag_name.clone());
    let previous_stable_source = match &previous_stable_tag {
        Some(tag) => Some(rev_parse(root, tag)?),
        None => None,
    };
    let notes_release = if channel == "stable" {
        published_stable
    } else {
        latest_release(&published, false)
    };
    let (notes_base_sha, notes_base_tag) = if let Some(release) = notes_release {
        (
            rev_parse(root, &release.tag_name)?,
            Some(release.tag_name.clone()),
        )
    } else {
        (
            git(root, &["rev-list", "--max-parents=0", source])?
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            None,
        )
    };
    let (version, tag) = if channel == "stable" {
        let version = explicit_version.unwrap_or(&next_stable).to_owned();
        if !is_stable_version(&version) {
            return Err(Error::Release(
                "an explicit stable version must be X.Y.Z".to_owned(),
            ));
        }
        if version != next_stable {
            return Err(Error::Release(format!(
                "explicit version {version} disagrees with the derived version {next_stable}"
            )));
        }
        (version.clone(), format!("v{version}"))
    } else {
        let base = next_stable.clone();
        let reserved = beta_tags.get(&base).cloned().unwrap_or_default();
        let next_number = reserved.keys().next_back().copied().unwrap_or(0) + 1;
        let version =
            explicit_version.map_or_else(|| format!("{base}-beta.{next_number}"), str::to_owned);
        let Some(rest) = version.strip_prefix(&format!("{base}-beta.")) else {
            return Err(Error::Release(format!(
                "an explicit beta version must be {base}-beta.N, got {version}"
            )));
        };
        let number = rest.parse::<u64>().map_err(|_| {
            Error::Release(format!(
                "an explicit beta version must be {base}-beta.N, got {version}"
            ))
        })?;
        if number < next_number && !tags.contains(&format!("v{version}")) {
            return Err(Error::Release(format!(
                "beta number {number} is already reserved"
            )));
        }
        (version.clone(), format!("v{version}"))
    };
    let mut active = None;
    let mut blocker = None;
    let published_tags: BTreeSet<&str> = published
        .iter()
        .filter(|release| !release.draft)
        .map(|release| release.tag_name.as_str())
        .collect();
    if published_tags.contains(tag.as_str()) {
        blocker = Some(format!("tag {tag} is already published"));
    }
    if drafts.len() > 1 {
        blocker = Some(format!(
            "more than one active draft candidate: {}; publish or abandon them before a new cut",
            drafts
                .iter()
                .map(|release| release.tag_name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    } else if let Some(draft) = drafts.first() {
        let draft_source = draft_source(gh, draft, root)?;
        let resumable =
            draft_source.as_deref() == Some(source) && draft.prerelease == (channel == "beta");
        let mut active_version = version.clone();
        if resumable {
            draft
                .tag_name
                .trim_start_matches('v')
                .clone_into(&mut active_version);
        } else {
            blocker = Some(format!(
                "draft {} is already active; publish it or abandon it before a new cut",
                draft.tag_name
            ));
        }
        active = Some(ActiveDraft {
            id: draft.id,
            tag: if resumable {
                draft.tag_name.clone()
            } else {
                tag.clone()
            },
            source: draft_source,
            resumable,
        });
        if resumable {
            return Ok(Plan {
                schema: 1,
                channel: channel.to_owned(),
                source_sha: source.to_owned(),
                version_floor: floor,
                stable_floor,
                version_base_sha,
                version: active_version,
                tag: draft.tag_name.clone(),
                next_stable,
                previous_stable_tag,
                previous_stable_source_sha: previous_stable_source,
                notes_base_sha,
                notes_base_tag,
                changelog_base_ref,
                reserved_beta: reserved_beta_number,
                active_draft: active,
                blocked_reason: blocker,
            });
        }
    }
    if blocker.is_none() {
        let latest_channel = if channel == "stable" {
            published_stable
        } else {
            latest_release(&published, false)
        };
        let selected = channel_tag(gh, channel, root)?;
        if let (Some(latest), Some(selected)) = (latest_channel, selected)
            && latest.tag_name != selected
        {
            blocker = Some(format!(
                "the {channel} channel still selects {selected}, not {}; run publish to reconcile",
                latest.tag_name
            ));
        }
    }
    if tags.contains(&tag)
        && active
            .as_ref()
            .is_none_or(|draft| !draft.resumable || draft.tag != tag)
    {
        blocker = Some(format!(
            "tag {tag} is already reserved; omit --version or choose the next number"
        ));
    }
    if no_new_stable_commits
        && blocker.is_none()
        && active
            .as_ref()
            .is_none_or(|draft| !draft.resumable || draft.tag != tag)
    {
        return Err(Error::Release(format!(
            "no releasable commits since {stable_floor}; refusing to cut an empty release"
        )));
    }
    Ok(Plan {
        schema: 1,
        channel: channel.to_owned(),
        source_sha: source.to_owned(),
        version_floor: floor,
        stable_floor,
        version_base_sha,
        version,
        tag,
        next_stable,
        previous_stable_tag,
        previous_stable_source_sha: previous_stable_source,
        notes_base_sha,
        notes_base_tag,
        changelog_base_ref,
        reserved_beta: reserved_beta_number,
        active_draft: active,
        blocked_reason: blocker,
    })
}

fn reserved_beta(tags: &BTreeMap<String, BTreeMap<u64, String>>, version: &str) -> u64 {
    tags.get(version)
        .and_then(|entries| entries.keys().next_back().copied())
        .unwrap_or(0)
}

fn parse_stable(value: &str) -> Option<(u64, u64, u64)> {
    let version = ReleaseTag::parse(&format!("v{value}")).ok()?;
    if !version.version.pre.is_empty() {
        return None;
    }
    Some((
        version.version.major,
        version.version.minor,
        version.version.patch,
    ))
}

fn is_stable_version(value: &str) -> bool {
    parse_stable(value).is_some()
}

fn is_release(release: &Release) -> bool {
    ReleaseTag::parse(&release.tag_name).is_ok()
}

fn latest_release(releases: &[Release], stable: bool) -> Option<&Release> {
    releases
        .iter()
        .filter(|release| !release.draft && release.immutable && (!stable || !release.prerelease))
        .filter_map(|release| {
            ReleaseTag::parse(&release.tag_name)
                .ok()
                .map(|tag| (tag, release))
        })
        .max_by(|(left, _), (right, _)| left.version.cmp(&right.version))
        .map(|(_, release)| release)
}

fn draft_source(gh: &Gh, draft: &Release, root: &Path) -> Result<Option<String>, Error> {
    let mut refs = vec![draft.tag_name.clone()];
    if draft.target_commitish.len() == 40 {
        refs.push(draft.target_commitish.clone());
    }
    for reference in refs {
        if let Some(value) = gh.api_optional(&format!("repos/{}/commits/{reference}", gh.repo()))?
            && let Some(parents) = value.get("parents").and_then(Value::as_array)
            && let Some(parent) = parents
                .first()
                .and_then(|parent| parent.get("sha"))
                .and_then(Value::as_str)
        {
            return Ok(Some(parent.to_owned()));
        }
    }
    let tag = &draft.tag_name;
    if !tag.is_empty() {
        return Ok(rev_parse(root, &format!("{tag}^")).ok());
    }
    Ok(None)
}

fn channel_tag(gh: &Gh, channel: &str, root: &Path) -> Result<Option<String>, Error> {
    let name = if channel == "testing" {
        "testing"
    } else {
        channel
    };
    let trusted_root = root.join("deploy/update/trusted-root.json");
    let Some(document) = crate::channel::verify_channel_remote(gh, name, &trusted_root, None)?
    else {
        return Ok(None);
    };
    let candidate = document
        .target
        .split('/')
        .next()
        .filter(|candidate| ReleaseTag::parse(candidate).is_ok())
        .ok_or_else(|| {
            Error::Release(format!("the {name} channel document has an invalid target"))
        })?;
    Ok(Some(candidate.to_owned()))
}

fn cargo_version(root: &Path, reference: &str) -> Result<String, Error> {
    let text = git_show(root, reference, "Cargo.toml")?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("version = \"")
            && let Some(value) = rest.split('"').next()
            && line.contains("# x-zerodeck-version")
        {
            return Ok(value.to_owned());
        }
    }
    Err(Error::Release(format!(
        "{reference}:Cargo.toml has no x-zerodeck-version marker"
    )))
}

fn changelog_top(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix("## [")?;
        let version = rest.split(']').next()?;
        is_stable_version(version).then(|| version.to_owned())
    })
}

fn git(root: &Path, args: &[&str]) -> Result<String, Error> {
    let mut full = vec!["-C".to_owned(), root.display().to_string()];
    full.extend(args.iter().map(|arg| (*arg).to_owned()));
    crate::util::run("git", &full, None)
}

fn git_show(root: &Path, reference: &str, path: &str) -> Result<String, Error> {
    git(root, &["show", &format!("{reference}:{path}")])
}

fn rev_parse(root: &Path, reference: &str) -> Result<String, Error> {
    Ok(git(
        root,
        &["rev-parse", "--verify", &format!("{reference}^{{commit}}")],
    )?
    .trim()
    .to_owned())
}

fn tag_exists(root: &Path, tag: &str) -> Result<bool, Error> {
    let status = std::process::Command::new("git")
        .args([
            "-C",
            &root.display().to_string(),
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/tags/{tag}"),
        ])
        .output()
        .map_err(|source| Error::Command {
            program: "git".to_owned(),
            source,
        })?;
    Ok(status.status.success())
}

fn git_tags(root: &Path) -> Result<Vec<String>, Error> {
    Ok(git(root, &["tag", "--list"])?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> bool {
    std::process::Command::new("git")
        .args([
            "-C",
            &root.display().to_string(),
            "merge-base",
            "--is-ancestor",
            ancestor,
            descendant,
        ])
        .status()
        .is_ok_and(|status| status.success())
}

fn reachable_baseline(root: &Path, reference: &str, source: &str) -> Result<String, Error> {
    let commit = rev_parse(root, reference)?;
    if is_ancestor(root, &commit, source) {
        return Ok(commit);
    }
    let parent = git(root, &["rev-parse", &format!("{commit}^")])?
        .trim()
        .to_owned();
    if !is_ancestor(root, &parent, source) {
        return Err(Error::Release(format!(
            "baseline {reference} is not reachable from main"
        )));
    }
    Ok(parent)
}

fn bumped_version(
    root: &Path,
    source: &str,
    base_sha: &str,
    base_version: &str,
    cliff: &str,
) -> Result<String, Error> {
    let work = TempDir::new("zerodeck-bump")?;
    let clone = work.path().join("clone");
    git(
        root,
        &[
            "clone",
            "--quiet",
            "--no-tags",
            "--no-hardlinks",
            &root.display().to_string(),
            &clone.display().to_string(),
        ],
    )?;
    git(&clone, &["checkout", "--quiet", source])?;
    git(
        &clone,
        &[
            "tag",
            &format!("zerodeck-baseline/v{base_version}"),
            base_sha,
        ],
    )?;
    let output = crate::util::run(
        cliff,
        &[
            "--config".to_owned(),
            root.join("cliff.toml").display().to_string(),
            "--workdir".to_owned(),
            clone.display().to_string(),
            "--bumped-version".to_owned(),
            "--tag-pattern".to_owned(),
            r"^(?:zerodeck-baseline/)?v[0-9]+\.[0-9]+\.[0-9]+$".to_owned(),
        ],
        None,
    )?;
    let value = output.trim();
    let value = value.strip_prefix("zerodeck-baseline/").unwrap_or(value);
    let value = value.strip_prefix('v').unwrap_or(value);
    if !is_stable_version(value) {
        return Err(Error::Release(format!(
            "git-cliff returned an unusable version: {value:?}"
        )));
    }
    Ok(value.to_owned())
}

#[allow(clippy::too_many_arguments)]
fn cliff_output(
    root: &Path,
    clone: &Path,
    source: &str,
    base: &str,
    tag: &str,
    cliff: &str,
    body_file: Option<&Path>,
    offline: bool,
    repo: &str,
) -> Result<String, Error> {
    let mut args = vec![
        "--config".to_owned(),
        root.join("cliff.toml").display().to_string(),
        "--workdir".to_owned(),
        clone.display().to_string(),
        format!("{base}..{source}"),
        "--tag".to_owned(),
        tag.to_owned(),
    ];
    if let Some(body_file) = body_file {
        args.extend([
            "--body-file".to_owned(),
            body_file.display().to_string(),
            "--strip".to_owned(),
            "all".to_owned(),
        ]);
    }
    if offline {
        args.push("--offline".to_owned());
    } else {
        args.extend(["--github-repo".to_owned(), repo.to_owned()]);
        if let Ok(token) = std::env::var("GH_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")) {
            args.extend(["--github-token".to_owned(), token]);
        }
    }
    let rendered = crate::util::run(cliff, &args, None)?;
    Ok(compact_lists(rendered.trim()))
}

fn compact_lists(value: &str) -> String {
    let mut output = String::new();
    let lines: Vec<&str> = value.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        output.push_str(lines[index]);
        output.push('\n');
        if (lines[index].starts_with("- ") || lines[index].starts_with("* "))
            && index + 2 < lines.len()
            && lines[index + 1].is_empty()
            && (lines[index + 2].starts_with("- ") || lines[index + 2].starts_with("* "))
        {
            index += 1;
        }
        index += 1;
    }
    output
}

fn read_highlights(root: &Path, source: &str, version: &str) -> String {
    for path in [
        format!("docs/releases/{version}.md"),
        format!(
            "docs/releases/{}.md",
            version.split('-').next().unwrap_or(version)
        ),
    ] {
        if let Ok(text) = git_show(root, source, &path) {
            return text.trim().to_owned();
        }
    }
    String::new()
}

#[allow(clippy::too_many_arguments)]
fn compose_body(
    channel: &str,
    repo: &str,
    version: &str,
    tag: &str,
    source: &str,
    previous_tag: Option<&str>,
    changes: &str,
    highlights: &str,
) -> String {
    let compare = format!(
        "https://github.com/{repo}/compare/{}...{tag}",
        previous_tag.unwrap_or(source)
    );
    let header = if channel == "stable" {
        format!(
            "# ZeroDeck {tag}\n\n`Stable` · {} · [Changelog](https://github.com/{repo}/blob/{tag}/CHANGELOG.md) · [Compare]({compare})\n",
            today()
        )
    } else {
        format!(
            "# ZeroDeck {tag}\n\n`Pre-release` · Beta · base {} · previous {} · [Compare]({compare})\n",
            version.split('-').next().unwrap_or(version),
            previous_tag.unwrap_or("none")
        )
    };
    let warning = if channel == "stable" {
        ""
    } else {
        "> This is a Beta. It is not a Stable release, never moves the Stable channel, and is not recommended for daily use.\n"
    };
    let update = if channel == "stable" {
        "## Update\n\n```bash\nzerodeck update --check\nzerodeck upgrade\n```\n\n`zerodeck update --check` reports the signed candidate without changing anything; `zerodeck upgrade` checks, downloads, verifies and activates it. Stable follows the signed `stable` channel; rollback stays offline.\n"
    } else {
        "## Opt in\n\n```bash\nzerodeck switch beta\nzerodeck update --check\nzerodeck upgrade\n```\n\n`zerodeck switch beta` opts into the prerelease channel; `zerodeck update --check` reports the candidate and `zerodeck upgrade` activates it.\n"
    };
    let mut parts = vec![header];
    if !warning.is_empty() {
        parts.push(warning.to_owned());
    }
    if !highlights.is_empty() {
        parts.push(format!("## Highlights\n\n{highlights}\n"));
    }
    if !changes.is_empty() {
        parts.push(format!("{changes}\n"));
    }
    parts.push(update.to_owned());
    parts.push("## Assets\n\n<!-- zerodeck-assets -->\n".to_owned());
    parts.push(
        "## Verification\n\n- Immutable GitHub Release with build provenance attestations.\n- Packaged-archive lifecycle tests on the exact draft bytes.\n- Qualification profile: `"
            .to_owned()
            + if channel == "stable" { "full" } else { "pr" }
            + "`.\n",
    );
    crate::util::normalize_markdown(&parts.join("\n"))
}

fn changelog_entry(repo: &str, version: &str, previous_ref: &str, sections: &str) -> String {
    format!(
        "## [{version}](https://github.com/{repo}/compare/{previous_ref}...v{version}) ({})\n\n{sections}\n",
        today()
    )
}

fn prepend_changelog(base: &str, entry: &str) -> String {
    let mut lines = base.lines();
    let header = lines
        .next()
        .filter(|line| line.starts_with("# Changelog"))
        .unwrap_or("# Changelog");
    let rest = lines.collect::<Vec<_>>().join("\n");
    format!(
        "{header}\n\n{entry}\n\n{}\n",
        rest.trim_start_matches('\n').trim_end()
    )
}

fn today() -> String {
    // The release workflow runs on a UTC runner; a fixed ISO date is enough for notes and changelog.
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => {
            let days = duration.as_secs() / 86_400;
            civil_from_days(i64::try_from(days).unwrap_or(0))
        }
        Err(_) => "1970-01-01".to_owned(),
    }
}

fn civil_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Writes the candidate manifest from a dist directory.
#[allow(clippy::too_many_arguments)]
pub fn write_candidate_manifest(
    dist: &Path,
    output: &Path,
    tag: &str,
    version: &str,
    channel: &str,
    release_id: u64,
    source_sha: &str,
    release_sha: &str,
    build_id: &str,
    image_digest: &str,
    profile: &str,
) -> Result<(), Error> {
    let assets = asset_table(dist, tag)?;
    let units_sha256 = crate::units_digest(&dist.join(crate::manual_asset(tag)))?;
    let manifest = serde_json::json!({
        "schema": 1,
        "tag": tag,
        "version": version,
        "channel": channel,
        "releaseId": release_id,
        "sourceSha": source_sha,
        "releaseSha": release_sha,
        "buildId": build_id,
        "imageDigest": image_digest,
        "qualificationProfile": profile,
        "unitsSha256": units_sha256,
        "assets": assets,
    });
    write_json(output, &manifest)
}

/// Verifies a cut's requested postconditions.
pub fn verify_postconditions(
    gh: &Gh,
    operation: &str,
    tag: &str,
    release_id: u64,
    channel: &str,
    root: &Path,
) -> Result<(), Error> {
    if !matches!(operation, "release" | "publish" | "prepare") {
        return Err(Error::Release(format!(
            "--operation must be release, publish or prepare, got {operation}"
        )));
    }
    if !matches!(channel, "stable" | "beta" | "testing") {
        return Err(Error::Release(format!(
            "--channel must be stable, beta or testing, got {channel}"
        )));
    }
    crate::tag::ReleaseTag::parse(tag)?;
    let release = match gh.release(release_id)? {
        Some(release) => release,
        None => gh
            .release_by_tag(tag)?
            .ok_or_else(|| Error::Release(format!("release {tag} not found")))?,
    };
    if release.tag_name != tag {
        return Err(Error::Release(format!(
            "release {release_id} has tag {}, expected {tag}",
            release.tag_name
        )));
    }
    let published = !release.draft;
    if matches!(operation, "release" | "publish") && (!published || !release.immutable) {
        return Err(Error::Release(format!(
            "release {tag} is not published and immutable (draft={}, immutable={})",
            release.draft, release.immutable
        )));
    }
    if operation == "prepare" {
        if published {
            return Err(Error::Release(format!("prepare left {tag} published")));
        }
        if release.asset("candidate.json").is_none() {
            return Err(Error::Release(format!(
                "prepare left {tag} without candidate.json"
            )));
        }
    }
    if matches!(operation, "release" | "publish")
        && channel_tag(gh, channel, root)?.as_deref() != Some(tag)
    {
        return Err(Error::Release(format!(
            "the {channel} channel does not select {tag}"
        )));
    }
    println!(
        "release: {tag} satisfies {operation} postconditions (draft={}, immutable={})",
        release.draft, release.immutable
    );
    Ok(())
}

/// Writes the version markers and synchronizes local crate versions in both lockfiles.
pub fn bump_version(root: &Path, version: &str) -> Result<(), Error> {
    let valid = regex::Regex::new(
        r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta|rc)\.[1-9][0-9]*)?$",
    )
    .expect("valid version regex")
    .is_match(version);
    if !valid {
        return Err(Error::Release(format!(
            "expected a SemVer like 1.2.3 or 1.2.3-beta.1, got {version:?}"
        )));
    }
    let cargo = root.join("Cargo.toml");
    let mut text = std::fs::read_to_string(&cargo).map_err(|source| Error::Io {
        path: cargo.clone(),
        source,
    })?;
    text = replace_once(
        &text,
        r#"(?m)^(version = )"[^"]+"( # x-zerodeck-version)$"#,
        &format!("${{1}}\"{version}\"${{2}}"),
        &cargo,
    )?;
    let start = text
        .find("# x-zerodeck-start-version")
        .ok_or_else(|| Error::Release("Cargo.toml has no x-zerodeck-start-version".to_owned()))?;
    let end = text[start..]
        .find("# x-zerodeck-end")
        .map(|offset| start + offset)
        .ok_or_else(|| Error::Release("Cargo.toml has no x-zerodeck-end".to_owned()))?;
    let mut block = text[start..end].to_owned();
    block = replace_regex(
        &block,
        r#"(zerodeck-[\w-]+ = \{ version = )"[^"]+""#,
        &format!("${{1}}\"{version}\""),
    )?;
    text.replace_range(start..end, &block);
    write_bytes(&cargo, text.as_bytes())?;
    let dockerfile = root.join("Dockerfile");
    let mut text = std::fs::read_to_string(&dockerfile).map_err(|source| Error::Io {
        path: dockerfile.clone(),
        source,
    })?;
    text = replace_once(
        &text,
        r"(?m)^(ARG VERSION=)\S+$",
        &format!("${{1}}{version}"),
        &dockerfile,
    )?;
    write_bytes(&dockerfile, text.as_bytes())?;
    let pyproject = root.join("hosts/python/pyproject.toml");
    let mut text = std::fs::read_to_string(&pyproject).map_err(|source| Error::Io {
        path: pyproject.clone(),
        source,
    })?;
    let python = python_version(version);
    text = replace_once(
        &text,
        r#"(?ms)^(\[project\].*?^version = )"[^"]+""#,
        &format!("${{1}}\"{python}\""),
        &pyproject,
    )?;
    write_bytes(&pyproject, text.as_bytes())?;
    let package = root.join("frontend/package.json");
    let mut document: Value = read_json(&package)?;
    document["version"] = Value::String(version.to_owned());
    write_json(&package, &document)?;
    sync_lock_versions(root, version)?;
    Ok(())
}

fn python_version(version: &str) -> String {
    if let Some((base, rest)) = version.split_once('-')
        && let Some((label, number)) = rest.split_once('.')
    {
        let label = match label {
            "alpha" => "a",
            "beta" => "b",
            other => other,
        };
        return format!("{base}{label}{number}");
    }
    version.to_owned()
}

fn sync_lock_versions(root: &Path, version: &str) -> Result<(), Error> {
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        let manifest = entry.path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("name = \"")
                && let Some(name) = rest.split('"').next()
            {
                names.insert(name.to_owned());
                break;
            }
        }
    }
    for relative in ["Cargo.lock", "fuzz/Cargo.lock"] {
        let path = root.join(relative);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let mut current = None;
        for line in &mut lines {
            if let Some(rest) = line.strip_prefix("name = \"")
                && let Some(name) = rest.split('"').next()
            {
                current = Some(name.to_owned());
                continue;
            }
            if let Some(rest) = line.strip_prefix("version = \"")
                && let Some(declared) = rest.split('"').next()
                && current
                    .as_ref()
                    .is_some_and(|name| names.contains(name) && declared != version)
            {
                *line = format!("version = \"{version}\"");
                current = None;
            }
        }
        write_bytes(&path, (lines.join("\n") + "\n").as_bytes())?;
    }
    Ok(())
}

fn replace_once(
    text: &str,
    pattern: &str,
    replacement: &str,
    path: &Path,
) -> Result<String, Error> {
    let re = regex::Regex::new(pattern)
        .map_err(|error| Error::Release(format!("internal regex: {error}")))?;
    let replaced = re.replace(text, replacement);
    if replaced == text {
        return Err(Error::Release(format!(
            "cannot update {}: pattern did not match",
            path.display()
        )));
    }
    Ok(replaced.into_owned())
}

fn replace_regex(text: &str, pattern: &str, replacement: &str) -> Result<String, Error> {
    let re = regex::Regex::new(pattern)
        .map_err(|error| Error::Release(format!("internal regex: {error}")))?;
    Ok(re.replace_all(text, replacement).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        CandidateOptions, CutOptions, compact_lists, compute_plan, cut, is_release, parse_stable,
        python_version, verify_candidate, verify_postconditions,
    };
    use crate::Error;
    use crate::github::Gh;
    use std::path::Path;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-release-{label}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fake_gh(temp: &Temp, release: &str, channel: &str) -> Gh {
        let path = temp.0.join(format!("gh-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
set -eu
if [ "$1" != "api" ]; then exit 1; fi
endpoint="$2"
case "$endpoint" in
  *"contents/stable.json?ref=channels") printf '%s' '{channel}' ;;
  *"contents/beta.json?ref=channels") printf '%s' '{channel}' ;;
  *"contents/testing.json?ref=channels") printf '%s' '{channel}' ;;
  *"releases/1") printf '%s' '{release}' ;;
  *"releases/tags/"*) printf '%s' '{release}' ;;
  *) exit 1 ;;
esac
"#
        );
        crate::util::write_executable(&path, &script);
        Gh::new(path.display().to_string(), "ygorsimoes/zerodeck")
    }

    fn signed_channel_gh(temp: &Temp, release: &str, channel: &str, tag: &str) -> Gh {
        use base64::Engine as _;
        use ed25519_dalek::pkcs8::EncodePrivateKey as _;
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let key_path = temp.0.join("channel-key.pem");
        let der = signing.to_pkcs8_der().expect("der");
        let encoded = base64::engine::general_purpose::STANDARD.encode(der.as_bytes());
        let mut pem = String::from("-----BEGIN PRIVATE KEY-----\n");
        for chunk in encoded.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(chunk).expect("base64"));
            pem.push('\n');
        }
        pem.push_str("-----END PRIVATE KEY-----\n");
        std::fs::write(&key_path, pem).expect("key");
        std::fs::create_dir_all(temp.0.join("deploy/update")).expect("trusted root dir");
        std::fs::write(
            temp.0.join("deploy/update/trusted-root.json"),
            serde_json::json!({
                "keys": [hex::encode(signing.verifying_key().to_bytes())]
            })
            .to_string(),
        )
        .expect("trusted root");
        let version = tag.trim_start_matches('v');
        let build_id = format!("{tag}-deadbeef");
        let managed_name = format!("zerodeck-{tag}-linux-x86_64.managed.tar.gz");
        let manual_name = format!("zerodeck-{tag}-linux-x86_64.tar.gz");
        let document = crate::channel::ChannelDocument {
            schema: 1,
            channel: channel.to_owned(),
            sequence: 1,
            expires: 4_000_000_000,
            version: version.to_owned(),
            digest: "c".repeat(64),
            size: 30,
            build_id: build_id.clone(),
            min_updater: "0.1.0".to_owned(),
            target: format!("{tag}/{managed_name}"),
        };
        let install = crate::channel::InstallManifestDocument {
            schema: 1,
            channel: channel.to_owned(),
            sequence: 1,
            expires: 4_000_000_000,
            version: version.to_owned(),
            build_id,
            tag: tag.to_owned(),
            manual: crate::channel::NamedAsset {
                name: manual_name,
                digest: "b".repeat(64),
                size: 20,
            },
            managed: crate::channel::NamedAsset {
                name: managed_name,
                digest: "c".repeat(64),
                size: 30,
            },
        };
        let document_path = temp.0.join(format!("{channel}.json"));
        let install_path = temp.0.join(format!("{channel}-install.json"));
        std::fs::write(
            &document_path,
            serde_json::to_vec(&document).expect("document"),
        )
        .expect("document");
        crate::channel::sign_document(&document_path, &key_path).expect("sign document");
        std::fs::write(
            &install_path,
            serde_json::to_vec(&install).expect("install"),
        )
        .expect("install");
        crate::channel::sign_document(&install_path, &key_path).expect("sign install");
        let release_path = temp.0.join("release.json");
        std::fs::write(&release_path, release).expect("release");
        let script = temp.0.join(format!("gh-{}", uuid::Uuid::new_v4()));
        let script_body = format!(
            r#"#!/bin/sh
set -eu
endpoint="$2"
case "$endpoint" in
  *"contents/{channel}.json?ref=channels") cat "{document}" ;;
  *"contents/{channel}.json.sig?ref=channels") cat "{document}.sig" ;;
  *"contents/{channel}-install.json?ref=channels") cat "{install}" ;;
  *"contents/{channel}-install.json.sig?ref=channels") cat "{install}.sig" ;;
  *"releases/1") cat "{release}" ;;
  *"releases/tags/"*) cat "{release}" ;;
  *) exit 1 ;;
esac
"#,
            channel = channel,
            document = document_path.display(),
            install = install_path.display(),
            release = release_path.display()
        );
        crate::util::write_executable(&script, &script_body);
        Gh::new(script.display().to_string(), "ygorsimoes/zerodeck")
    }

    #[test]
    fn postconditions_reject_a_published_release_that_is_not_immutable() {
        let temp = Temp::new("postconditions");
        let draft = fake_gh(
            &temp,
            r#"{"id":1,"tag_name":"v1.2.3","draft":true,"immutable":false,"assets":[]}"#,
            r#"{"target":"v1.2.3/manual.tar.gz"}"#,
        );
        assert!(matches!(
            verify_postconditions(&draft, "prepare", "v1.2.3", 1, "stable", &temp.0)
                .expect_err("draft"),
            Error::Release(_)
        ));
        let published = signed_channel_gh(
            &temp,
            r#"{"id":1,"tag_name":"v1.2.3","draft":false,"immutable":false,"assets":[]}"#,
            "stable",
            "v1.2.3",
        );
        assert!(
            verify_postconditions(&published, "release", "v1.2.3", 1, "stable", &temp.0).is_err()
        );
        let immutable = signed_channel_gh(
            &temp,
            r#"{"id":1,"tag_name":"v1.2.3","draft":false,"immutable":true,"assets":[]}"#,
            "stable",
            "v1.2.3",
        );
        verify_postconditions(&immutable, "release", "v1.2.3", 1, "stable", &temp.0)
            .expect("immutable published release satisfies release postconditions");
    }

    #[test]
    fn postconditions_prepare_requires_candidate_and_beta_channel() {
        let temp = Temp::new("prepare-postconditions");
        let draft = fake_gh(
            &temp,
            r#"{"id":1,"tag_name":"v1.2.3","draft":true,"immutable":false,"assets":[{"id":2,"name":"candidate.json"}]}"#,
            r#"{"target":"v1.2.3/manual.tar.gz"}"#,
        );
        assert!(verify_postconditions(&draft, "prepare", "v1.2.3", 1, "stable", &temp.0).is_ok());
        let beta = signed_channel_gh(
            &temp,
            r#"{"id":1,"tag_name":"v1.2.3-beta.1","draft":false,"immutable":true,"assets":[]}"#,
            "beta",
            "v1.2.3-beta.1",
        );
        assert!(
            verify_postconditions(&beta, "release", "v1.2.3-beta.1", 1, "beta", &temp.0).is_ok()
        );
    }

    #[test]
    fn postconditions_reject_an_unknown_operation_or_channel() {
        let gh = Gh::new("definitely-not-gh", "o/r");
        let temp = Temp::new("postconditions-unknown");
        assert!(verify_postconditions(&gh, "bogus", "v1.2.3", 1, "stable", &temp.0).is_err());
        assert!(verify_postconditions(&gh, "prepare", "v1.2.3", 1, "nightly", &temp.0).is_err());
    }

    #[test]
    fn candidate_rejects_unknown_operations_before_any_network_read() {
        let options = CandidateOptions {
            root: std::path::PathBuf::from("."),
            tag: "v1.2.3".to_owned(),
            release_id: None,
            source_sha: "a".repeat(40),
            channel: "nightly".to_owned(),
            operation: "release".to_owned(),
            work_dir: std::path::PathBuf::from("."),
        };
        let gh = Gh::new("definitely-not-gh", "o/r");
        assert!(matches!(
            verify_candidate(&gh, &options).expect_err("channel"),
            Error::Release(_)
        ));
    }

    #[test]
    fn candidate_reports_a_draft_without_assets_as_needing_a_build() {
        let temp = Temp::new("candidate-draft");
        let gh = fake_gh(
            &temp,
            r#"{"id":1,"tag_name":"v1.2.3","draft":true,"target_commitish":"","assets":[]}"#,
            r#"{"target":"v1.2.3/manual.tar.gz"}"#,
        );
        let outcome = verify_candidate(
            &gh,
            &CandidateOptions {
                root: temp.0.clone(),
                tag: "v1.2.3".to_owned(),
                release_id: Some(1),
                source_sha: "a".repeat(40),
                channel: "stable".to_owned(),
                operation: "prepare".to_owned(),
                work_dir: temp.0.join("work"),
            },
        )
        .expect("draft candidate");
        assert_eq!(outcome.state, "draft");
        assert_eq!(outcome.needs_build, 1);
        assert_eq!(outcome.needs_qualify, 1);
    }

    #[test]
    fn cut_dispatches_publish_for_the_single_draft() {
        let temp = Temp::new("cut-publish");
        let script = temp.0.join("gh");
        crate::util::write_executable(
            &script,
            r#"#!/bin/sh
set -eu
case "$*" in
  *"releases?per_page=100"*) printf '%s' '[{"id":7,"tag_name":"v1.2.3","draft":true,"prerelease":false}]' ;;
  *"workflows/release-pipeline.yml/dispatches"*) cat >/dev/null; printf '%s' '{"id":99}' ;;
  *) exit 1 ;;
esac
"#,
        );
        let gh = Gh::new(script.display().to_string(), "ygorsimoes/zerodeck");
        let outcome = cut(
            &gh,
            &CutOptions {
                root: temp.0.clone(),
                channel: "stable".to_owned(),
                operation: "publish".to_owned(),
                sha: None,
                version: None,
                tag: None,
                offline: true,
                cliff: "git-cliff".to_owned(),
            },
        )
        .expect("publish dispatch");
        assert_eq!(outcome.tag, "v1.2.3");
        assert_eq!(outcome.release_id, 7);
        assert_eq!(outcome.dispatch["id"], 99);
    }

    #[test]
    fn plan_rejects_an_invalid_channel_and_short_source_before_git() {
        let temp = Temp::new("plan");
        let gh = Gh::new("definitely-not-gh", "o/r");
        assert!(matches!(
            compute_plan(&gh, &temp.0, "nightly", &"a".repeat(40), "main", None)
                .expect_err("channel"),
            Error::Release(_)
        ));
        assert!(matches!(
            compute_plan(&gh, Path::new("."), "stable", "short", "main", None).expect_err("sha"),
            Error::Release(_)
        ));
    }

    #[test]
    fn release_selection_ignores_preview_tags() {
        let release = |tag: &str| crate::github::Release {
            id: 1,
            tag_name: tag.to_owned(),
            draft: false,
            prerelease: false,
            immutable: true,
            target_commitish: String::new(),
            body: String::new(),
            upload_url: String::new(),
            assets: Vec::new(),
        };
        assert!(is_release(&release("v1.2.3")));
        assert!(is_release(&release("v1.2.3-beta.1")));
        assert!(!is_release(&release("preview-pr-1-run-2-attempt-1")));
        assert!(!is_release(&release("v1.2")));
    }

    #[test]
    fn parses_stable_versions_only() {
        assert_eq!(parse_stable("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_stable("1.2.3-beta.1"), None);
    }

    #[test]
    fn converts_prerelease_labels_for_python() {
        assert_eq!(python_version("0.1.8-beta.2"), "0.1.8b2");
        assert_eq!(python_version("0.1.8-rc.1"), "0.1.8rc1");
        assert_eq!(python_version("0.1.8"), "0.1.8");
    }

    #[test]
    fn compacts_consecutive_bullets() {
        assert_eq!(compact_lists("- one\n\n- two\n"), "- one\n- two\n");
    }
}
