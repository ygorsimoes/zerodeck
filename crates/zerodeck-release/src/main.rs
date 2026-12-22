//! `zerodeck-release` entry point. Development and CI only.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use semver::Version;
use zerodeck_release::archive::{self, ArchiveError, ArchiveMode};
use zerodeck_release::{
    CandidateOptions, CutOptions, Gh, PackageMode, PackageOptions, PublishOptions, SignOptions,
    UpdateChannelsOptions, asset_table, compute_plan, cut, package, render_body, sign_release,
    update_channels, verify_candidate, verify_postconditions, write_candidate_manifest,
};

#[derive(Debug, Parser)]
#[command(
    name = "zerodeck-release",
    version,
    about = "ZeroDeck release, channel, qualification and preview tooling"
)]
struct Cli {
    /// GitHub repository (`owner/repo`).
    #[arg(long, global = true, default_value = "ygorsimoes/zerodeck")]
    repo: String,
    /// Repository root.
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,
    /// `gh` executable.
    #[arg(long, global = true, env = "GH_BIN", default_value = "gh")]
    gh: String,
    /// `git-cliff` executable.
    #[arg(
        long,
        global = true,
        env = "GIT_CLIFF_BIN",
        default_value = "git-cliff"
    )]
    cliff: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Build the signed-predicate input for one exact release.
    Qualify {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long, value_parser = ["pr", "full"])]
        profile: String,
        #[arg(long)]
        source_sha: String,
        #[arg(long)]
        source_ref: String,
        #[arg(long, default_value = "")]
        release_id: String,
        #[arg(long)]
        run_id: u64,
        #[arg(long, default_value_t = 1)]
        run_attempt: u32,
        /// Commit of the protected qualification harness.
        #[arg(long)]
        harness_sha: String,
        /// Expected manual archive digest from the signed release evidence.
        #[arg(long)]
        expected_manual_sha256: String,
        /// Expected managed archive digest from the signed release evidence.
        #[arg(long)]
        expected_managed_sha256: String,
        /// Machine-readable lifecycle result (preferred over --scenario).
        #[arg(long)]
        scenarios_file: Option<PathBuf>,
        /// Scenario that passed; repeat for each scenario.
        #[arg(long)]
        scenario: Vec<String>,
        #[arg(long)]
        completed_at: Option<u64>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Verify a predicate read from disk.
    VerifyPredicate {
        #[arg(long)]
        input: PathBuf,
    },
    /// Derive the version floor, bump and changelog ranges.
    Plan {
        #[arg(long, value_parser = ["beta", "stable"])]
        channel: String,
        #[arg(long)]
        sha: Option<String>,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Select the single active draft candidate.
    Candidate {
        #[arg(long, value_parser = ["beta", "stable"])]
        channel: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        release_id: Option<u64>,
        #[arg(long, value_parser = ["release", "prepare", "publish"])]
        operation: Option<String>,
        #[arg(long)]
        source_sha: Option<String>,
        #[arg(long, default_value = "/tmp/zerodeck-candidate")]
        work_dir: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        verify: bool,
    },
    /// Create the tag-only release commit, draft and dispatch.
    Cut {
        #[arg(long, value_parser = ["beta", "stable"])]
        channel: String,
        #[arg(long, value_parser = ["release", "prepare", "publish"])]
        operation: String,
        #[arg(long)]
        sha: Option<String>,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        offline: bool,
    },
    /// Hash the exact release assets into an asset table.
    Assets {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Generate candidate.json for an exact dist directory.
    Manifest {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        version: String,
        #[arg(long)]
        channel: String,
        #[arg(long)]
        release_id: u64,
        #[arg(long)]
        source_sha: String,
        #[arg(long)]
        release_sha: String,
        #[arg(long)]
        build_id: String,
        #[arg(long)]
        image_digest: String,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Render the asset table into the release body.
    Body {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        assets: Option<PathBuf>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Verify the requested operation's postconditions.
    Verify {
        #[arg(long)]
        channel: String,
        #[arg(long)]
        operation: String,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        release_id: u64,
    },
    /// Verify the signed channel and install-manifest pair from a channels checkout.
    VerifyChannel {
        #[arg(long)]
        channel: String,
        #[arg(long)]
        directory: PathBuf,
        #[arg(long, default_value = "deploy/update/trusted-root.json")]
        trusted_root: PathBuf,
        #[arg(long)]
        expected_tag: Option<String>,
        /// Verify the published `channels` branch instead of the local checkout.
        #[arg(long)]
        remote: bool,
    },
    /// Upload, verify and optionally publish one draft release.
    Publish {
        #[arg(long)]
        release_id: u64,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        publish: bool,
        #[arg(long)]
        prerelease: bool,
        #[arg(long)]
        from_draft: bool,
        #[arg(long)]
        body: Option<PathBuf>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        source_sha: Option<String>,
    },
    /// Verify build or qualification attestations.
    Provenance {
        #[command(subcommand)]
        command: ProvenanceCommand,
    },
    /// Sign one release into a channel document and install manifest.
    SignChannel {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        manual: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long, value_parser = ["stable", "beta", "testing"])]
        channel: String,
        #[arg(long)]
        repository: String,
        #[arg(long)]
        source_sha: String,
        #[arg(long)]
        sequence: u64,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "0.1.0")]
        min_updater: String,
        #[arg(long, default_value_t = 90)]
        expires_days: u64,
    },
    /// Reconcile Stable and Beta/Testing from immutable release history.
    UpdateChannels {
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long, default_value = "deploy/update/qualification-allowlist.json")]
        allowlist: PathBuf,
        #[arg(long, default_value = "deploy/update/trusted-root.json")]
        trusted_root: PathBuf,
    },
    /// Build the two release archives from one runtime image.
    Package {
        #[arg(long, value_parser = ["manual", "managed", "all"])]
        mode: String,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        image: String,
        #[arg(long, default_value = "dist")]
        outdir: PathBuf,
    },
    /// Set one release version across every marker and synchronize both lockfiles.
    BumpVersion {
        #[arg(long)]
        version: String,
    },
    /// Check or synchronize release version markers and local lock entries.
    Versions {
        #[command(subcommand)]
        command: VersionsCommand,
    },
    /// Build and sign a schema 2 preview descriptor from a JSON input.
    PreviewPrepare {
        #[arg(long)]
        pr: u64,
        #[arg(long)]
        head_sha: String,
        #[arg(long)]
        tested_sha: String,
        #[arg(long)]
        base_sha: String,
        #[arg(long)]
        run_id: u64,
        #[arg(long)]
        run_attempt: u32,
        #[arg(long)]
        artifact_id: u64,
        #[arg(long, value_parser = ["managed", "full"])]
        scope: String,
        #[arg(long)]
        version: String,
        #[arg(long)]
        build_id: String,
        #[arg(long)]
        managed: PathBuf,
        #[arg(long)]
        manual: Option<PathBuf>,
        #[arg(long)]
        installer: Option<PathBuf>,
        #[arg(long)]
        recover: Option<PathBuf>,
        /// Qualification evidence bound into an importable bundle.
        #[arg(long)]
        qualification: Option<PathBuf>,
        #[arg(long, default_value_t = 14)]
        expires_days: u64,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Publish an immutable preview release, upload assets and update the signed index last.
    PreviewPublish {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        release_id: Option<u64>,
        #[arg(long)]
        descriptor: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        #[arg(long = "asset", required = true)]
        assets: Vec<PathBuf>,
        #[arg(long)]
        index: Option<PathBuf>,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        output_index: PathBuf,
        #[arg(long)]
        sequence: u64,
        #[arg(long)]
        expires: u64,
    },
    /// Revoke one preview entry and write the signed index.
    PreviewRevoke {
        #[arg(long)]
        pr: u64,
        #[arg(long)]
        digest: String,
        #[arg(long)]
        index: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        output_index: PathBuf,
        #[arg(long)]
        sequence: u64,
    },
    /// Sign a preview index with the dedicated preview key.
    SignPreviewIndex {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Verify a signed preview index.
    VerifyPreviewIndex {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        #[arg(long)]
        keys: PathBuf,
        #[arg(long, default_value_t = 0)]
        sequence_floor: u64,
    },
    /// Move the published image aliases after a release.
    PromoteImageAliases {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        digest: String,
        #[arg(long)]
        image_version: String,
    },
    /// Validate, inspect or deliberately mutate release archives.
    Archive {
        #[command(subcommand)]
        command: ArchiveCommand,
    },
    /// Check relative Markdown links and local anchors against a tree.
    DocsLinks {
        #[command(subcommand)]
        command: DocsLinksCommand,
    },
}

#[derive(Debug, Subcommand)]
enum ArchiveCommand {
    /// Validate one release archive.
    Validate {
        archive: PathBuf,
        mode: ArchiveMode,
        /// Require the current user guide and documentation map in a manual archive.
        #[arg(long)]
        current: bool,
    },
    /// Print the version and build id of one release archive.
    Identity { archive: PathBuf, mode: ArchiveMode },
    /// Write a deliberately broken copy of an archive for negative tests.
    Mutate {
        source: PathBuf,
        destination: PathBuf,
        kind: String,
        mode: ArchiveMode,
    },
}

#[derive(Debug, Subcommand)]
enum DocsLinksCommand {
    /// Check relative paths, local anchors and required pages.
    Check {
        root: PathBuf,
        /// Required repository-relative path; repeat for each required file.
        #[arg(long = "require", value_name = "PATH")]
        required: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
enum VersionsCommand {
    /// Fail on any marker or local lock entry drift.
    Check,
    /// Rewrite local crate versions inside both lockfiles.
    Sync,
}

#[derive(Debug, Subcommand)]
enum ProvenanceCommand {
    /// Verify the dispatch-pipeline build attestation.
    VerifyBuild {
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        source_sha: String,
        #[arg(long)]
        source_ref: String,
    },
    /// Verify release-qualification/v2 evidence.
    VerifyQualification {
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        source_sha: String,
        #[arg(long)]
        source_ref: String,
        #[arg(long)]
        profile: String,
    },
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        if let Some(archive_error) = error.downcast_ref::<ArchiveError>() {
            eprintln!("release archive invalid: {archive_error}");
            std::process::exit(1);
        }
        eprintln!("zerodeck-release: {error}");
        let code = if error
            .downcast_ref::<zerodeck_release::Error>()
            .is_some_and(|error| matches!(error, zerodeck_release::Error::QualificationMissing(_)))
        {
            33
        } else {
            1
        };
        std::process::exit(code);
    }
}

#[allow(clippy::too_many_lines)]
fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let gh = Gh::new(cli.gh, cli.repo);
    let root = cli.root.clone();
    match cli.command {
        Command::Qualify {
            dist,
            tag,
            profile,
            source_sha,
            source_ref,
            release_id,
            run_id,
            run_attempt,
            harness_sha,
            expected_manual_sha256,
            expected_managed_sha256,
            scenarios_file,
            scenario,
            completed_at,
            output,
        } => {
            let profile = zerodeck_release::Profile::parse(&profile)
                .ok_or_else(|| zerodeck_release::Error::InvalidProfile(profile.clone()))?;
            let scenarios = if let Some(path) = scenarios_file {
                {
                    let result: zerodeck_release::LifecycleResult =
                        serde_json::from_slice(&std::fs::read(&path)?)?;
                    if result.suite != zerodeck_release::QUALIFICATION_SUITE {
                        return Err(zerodeck_release::Error::UnsupportedSuite(result.suite).into());
                    }
                    if result.profile.as_str() != profile.as_str() {
                        return Err(zerodeck_release::Error::Provenance(format!(
                            "lifecycle result profile {} does not match --profile {}",
                            result.profile.as_str(),
                            profile.as_str()
                        ))
                        .into());
                    }
                    result.scenarios
                }
            } else {
                if scenario.is_empty() {
                    return Err(zerodeck_release::Error::EmptyScenarios.into());
                }
                scenario
            };
            let predicate = zerodeck_release::Predicate::build(zerodeck_release::PredicateInput {
                dist,
                tag,
                profile,
                source_sha,
                source_ref,
                release_id,
                run_id,
                run_attempt,
                harness_sha,
                scenarios,
                completed_at: completed_at.unwrap_or_else(now),
                expected_manual_sha256,
                expected_managed_sha256,
            })?;
            predicate.write(&output)?;
            println!("wrote {}", output.display());
        }
        Command::VerifyPredicate { input } => {
            let bytes = std::fs::read(&input)?;
            let predicate: zerodeck_release::Predicate = serde_json::from_slice(&bytes)?;
            predicate.verify()?;
            println!("predicate {} is valid", input.display());
        }
        Command::Plan {
            channel,
            sha,
            version,
            output,
        } => {
            let source = match sha {
                Some(sha) => sha,
                None => git(&cli.root, &["rev-parse", "origin/main"])?
                    .trim()
                    .to_owned(),
            };
            let plan = compute_plan(
                &gh,
                &cli.root,
                &channel,
                &source,
                &cli.cliff,
                version.as_deref(),
            )?;
            write_output(output.as_deref(), &plan)?;
        }
        Command::Candidate {
            channel,
            tag,
            release_id,
            operation,
            source_sha,
            work_dir,
            output,
            verify,
        } => {
            if !verify {
                return Err(zerodeck_release::Error::Release(
                    "candidate currently requires --verify".to_owned(),
                )
                .into());
            }
            let channel = channel.ok_or_else(|| {
                zerodeck_release::Error::Release("candidate requires --channel".to_owned())
            })?;
            let tag = tag.ok_or_else(|| {
                zerodeck_release::Error::Release("candidate requires --tag".to_owned())
            })?;
            let source_sha = source_sha.ok_or_else(|| {
                zerodeck_release::Error::Release("candidate requires --source-sha".to_owned())
            })?;
            let operation = operation.ok_or_else(|| {
                zerodeck_release::Error::Release("candidate requires --operation".to_owned())
            })?;
            let outcome = verify_candidate(
                &gh,
                &CandidateOptions {
                    root: cli.root,
                    tag,
                    release_id,
                    source_sha,
                    channel,
                    operation,
                    work_dir,
                },
            )?;
            write_output(output.as_deref(), &outcome)?;
        }
        Command::Cut {
            channel,
            operation,
            sha,
            version,
            tag,
            offline,
        } => {
            let outcome = cut(
                &gh,
                &CutOptions {
                    root: cli.root,
                    channel,
                    operation,
                    sha,
                    version,
                    tag,
                    offline,
                    cliff: cli.cliff,
                },
            )?;
            println!("{}", serde_json::to_string(&outcome)?);
        }
        Command::Assets { dist, tag, output } => {
            let table = asset_table(&dist, &tag)?;
            zerodeck_release::util::write_json(&output, &table)?;
        }
        Command::Manifest {
            tag,
            version,
            channel,
            release_id,
            source_sha,
            release_sha,
            build_id,
            image_digest,
            profile,
            dist,
            output,
        } => {
            write_candidate_manifest(
                &dist,
                &output,
                &tag,
                &version,
                &channel,
                release_id,
                &source_sha,
                &release_sha,
                &build_id,
                &image_digest,
                &profile,
            )?;
        }
        Command::Body {
            input,
            assets,
            output,
        } => render_body(&input, assets.as_deref(), &output)?,
        Command::Verify {
            channel,
            operation,
            tag,
            release_id,
        } => verify_postconditions(&gh, &operation, &tag, release_id, &channel, &root)?,
        Command::VerifyChannel {
            channel,
            directory,
            trusted_root,
            expected_tag,
            remote,
        } => {
            let document = if remote {
                zerodeck_release::verify_channel_remote(
                    &gh,
                    &channel,
                    &trusted_root,
                    expected_tag.as_deref(),
                )?
                .ok_or_else(|| {
                    zerodeck_release::Error::Channel(format!("{channel} channel is missing"))
                })?
            } else {
                zerodeck_release::verify_channel_directory(
                    &directory,
                    &channel,
                    &trusted_root,
                    expected_tag.as_deref(),
                )?
            };
            println!(
                "zerodeck-release: verified {channel} channel {} (sequence {}, expires {})",
                document.version, document.sequence, document.expires
            );
        }
        Command::Publish {
            release_id,
            tag,
            dist,
            publish,
            prerelease,
            from_draft,
            body,
            profile,
            source_sha,
        } => {
            let outcome = zerodeck_release::publish(
                &gh,
                &PublishOptions {
                    repository: gh.repo().to_owned(),
                    release_id,
                    tag,
                    dist,
                    publish,
                    prerelease,
                    from_draft,
                    body,
                    profile,
                    source_sha,
                },
            )?;
            println!(
                "publish: published={} changed={}",
                outcome.published, outcome.changed
            );
        }
        Command::Provenance { command } => match command {
            ProvenanceCommand::VerifyBuild {
                file,
                tag,
                source_sha,
                source_ref,
            } => zerodeck_release::provenance::verify_build(
                &gh,
                &file,
                &tag,
                &source_sha,
                &source_ref,
            )?,
            ProvenanceCommand::VerifyQualification {
                file,
                tag,
                source_sha,
                source_ref,
                profile,
            } => zerodeck_release::provenance::verify_qualification(
                &gh,
                &file,
                &tag,
                &profile,
                &zerodeck_release::provenance::QualificationExpectation {
                    source_sha: &source_sha,
                    source_ref: &source_ref,
                    release_id: None,
                    release: None,
                },
            )?,
        },
        Command::SignChannel {
            archive,
            manual,
            tag,
            channel,
            repository,
            source_sha,
            sequence,
            key,
            out,
            min_updater,
            expires_days,
        } => {
            let outcome = sign_release(
                &gh,
                &SignOptions {
                    archive,
                    manual,
                    tag,
                    channel,
                    repository,
                    source_sha,
                    sequence,
                    key,
                    out,
                    min_updater: Version::parse(&min_updater)?,
                    expires_days,
                    allow_historical: false,
                },
                None,
            )?;
            println!(
                "zerodeck-release: signed {} and {}",
                outcome.document.display(),
                outcome.install.display()
            );
        }
        Command::UpdateChannels {
            directory,
            key,
            allowlist,
            trusted_root,
        } => {
            let outcome = update_channels(
                &gh,
                &UpdateChannelsOptions {
                    repository: gh.repo().to_owned(),
                    directory,
                    key,
                    allowlist,
                    trusted_root,
                },
            )?;
            println!(
                "update-channels: stable={:?} beta={:?} testing={:?} changed={}",
                outcome.stable, outcome.beta, outcome.testing, outcome.changed
            );
        }
        Command::Package {
            mode,
            tag,
            image,
            outdir,
        } => {
            let mode = PackageMode::parse(&mode).ok_or_else(|| {
                zerodeck_release::Error::Package("unknown packaging mode".to_owned())
            })?;
            let outcome = package(&PackageOptions {
                mode,
                tag,
                image,
                outdir,
                root: cli.root,
            })?;
            for asset in outcome.assets {
                println!("{}", asset.display());
            }
        }
        Command::BumpVersion { version } => {
            zerodeck_release::bump_version(&cli.root, &version)?;
            println!(
                "bump-version: {} now declares {version}",
                cli.root.display()
            );
        }
        Command::Versions { command } => match command {
            VersionsCommand::Check => {
                let version = zerodeck_release::check_versions(&cli.root)?;
                println!("release versions consistent: {version}");
            }
            VersionsCommand::Sync => {
                let version = zerodeck_release::sync_versions(&cli.root)?;
                println!("release versions synchronized: {version}");
            }
        },
        Command::PreviewPrepare {
            pr,
            head_sha,
            tested_sha,
            base_sha,
            run_id,
            run_attempt,
            artifact_id,
            scope,
            version,
            build_id,
            managed,
            manual,
            installer,
            recover,
            qualification,
            expires_days,
            key,
            output,
        } => {
            let scope = match scope.as_str() {
                "managed" => zerodeck_protocol::PreviewScope::Managed,
                "full" => zerodeck_protocol::PreviewScope::Full,
                _ => {
                    return Err(zerodeck_release::Error::Preview(
                        "scope must be managed or full".to_owned(),
                    )
                    .into());
                }
            };
            let now = now();
            let input = zerodeck_release::DescriptorInput {
                pr,
                head_sha,
                tested_sha,
                base_sha,
                run_id,
                run_attempt,
                artifact_id,
                scope,
                version,
                build_id,
                managed: zerodeck_release::preview_asset(&managed)?,
                manual: manual
                    .as_deref()
                    .map(zerodeck_release::preview_asset)
                    .transpose()?,
                installer: installer
                    .as_deref()
                    .map(zerodeck_release::preview_asset)
                    .transpose()?,
                recover: recover
                    .as_deref()
                    .map(zerodeck_release::preview_asset)
                    .transpose()?,
                qualification: qualification
                    .as_deref()
                    .map(zerodeck_release::preview_asset)
                    .transpose()?,
                units: manual
                    .as_deref()
                    .map(zerodeck_release::preview_units_digest)
                    .transpose()?,
                expires: now + expires_days * 86_400,
            };
            let input_path = output.with_extension("input.json");
            zerodeck_release::util::write_json(&input_path, &input)?;
            let outcome =
                zerodeck_release::prepare_preview(&zerodeck_release::PreviewPrepareOptions {
                    input: input_path,
                    key,
                    output,
                })?;
            println!(
                "zerodeck-release: prepared {} and {} for {}",
                outcome.descriptor.display(),
                outcome.signature.display(),
                outcome.tag
            );
        }
        Command::PreviewPublish {
            tag,
            release_id,
            descriptor,
            signature,
            assets,
            index,
            key,
            output_index,
            sequence,
            expires,
        } => {
            let outcome = zerodeck_release::publish_preview(
                &gh,
                &zerodeck_release::PreviewPublishOptions {
                    tag,
                    release_id,
                    descriptor,
                    signature,
                    assets,
                    index,
                    key,
                    output_index,
                    sequence,
                    expires,
                },
            )?;
            println!(
                "zerodeck-release: published {} (release {}, index changed {})",
                outcome.tag, outcome.release_id, outcome.index_changed
            );
        }
        Command::PreviewRevoke {
            pr,
            digest,
            index,
            key,
            output_index,
            sequence,
        } => {
            let changed = zerodeck_release::revoke_preview(
                &index,
                pr,
                &digest,
                &key,
                &output_index,
                sequence,
            )?;
            println!("zerodeck-release: preview revocation changed={changed}");
        }
        Command::SignPreviewIndex { input, key, output } => {
            let index: zerodeck_release::PreviewIndex =
                serde_json::from_slice(&std::fs::read(&input)?)?;
            zerodeck_release::write_signed_index(&index, &key, &output)?;
            println!(
                "zerodeck-release: signed preview index {}",
                output.display()
            );
        }
        Command::VerifyPreviewIndex {
            input,
            signature,
            keys,
            sequence_floor,
        } => {
            let document = std::fs::read(&input)?;
            let signature = std::fs::read(&signature)?;
            let keys = std::fs::read(&keys)?;
            zerodeck_release::verify_signed_index(
                &document,
                &signature,
                &keys,
                sequence_floor,
                now(),
            )?;
            println!("zerodeck-release: preview index is valid");
        }
        Command::PromoteImageAliases {
            tag,
            digest,
            image_version,
        } => promote_aliases(&gh, &tag, &digest, &image_version)?,
        Command::Archive { command } => match command {
            ArchiveCommand::Validate {
                archive,
                mode,
                current,
            } => {
                let archive = archive::resolve_path(&archive);
                if !archive.is_file() {
                    return Err(ArchiveError::new(format!(
                        "archive does not exist: {}",
                        archive.display()
                    ))
                    .into());
                }
                let (version, build_id) = archive::validate(&archive, mode, current)?;
                let name = archive.file_name().map_or_else(
                    || archive.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                println!("release archive valid: {name} version={version} build_id={build_id}");
            }
            ArchiveCommand::Identity { archive, mode } => {
                let archive = archive::resolve_path(&archive);
                let (version, build_id) = archive::identity(&archive, mode)?;
                println!("{version}");
                println!("{build_id}");
            }
            ArchiveCommand::Mutate {
                source,
                destination,
                kind,
                mode,
            } => {
                let source = archive::resolve_path(&source);
                let destination = archive::resolve_path(&destination);
                archive::mutate(&source, &destination, &kind, mode)?;
            }
        },
        Command::DocsLinks { command } => match command {
            DocsLinksCommand::Check { root, required } => {
                let root = archive::resolve_path(&root);
                if !root.is_dir() {
                    eprintln!("root is not a directory: {}", root.display());
                    std::process::exit(2);
                }
                let report = zerodeck_release::docs_links::check(&root, &required)?;
                if report.failures.is_empty() {
                    println!("documentation links ok: {}", root.display());
                } else {
                    for failure in &report.failures {
                        eprintln!("{failure}");
                    }
                    eprintln!(
                        "documentation check failed: {} problem(s)",
                        report.failures.len()
                    );
                    std::process::exit(1);
                }
            }
        },
    }
    Ok(())
}

fn promote_aliases(
    gh: &Gh,
    tag: &str,
    digest: &str,
    image_version: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if !digest.starts_with("sha256:")
        || digest.len() != 71
        || !digest[7..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(
            zerodeck_release::Error::Release(format!("invalid image digest: {digest}")).into(),
        );
    }
    let image = format!("ghcr.io/{}", gh.repo().to_ascii_lowercase());
    let releases = gh.releases()?;
    let version_without_metadata = tag.split('+').next().unwrap_or(tag);
    let mut tags = vec![format!("{image}:{image_version}")];
    if version_without_metadata.contains('-') {
        let latest = releases
            .iter()
            .filter(|release| !release.draft && release.prerelease)
            .filter_map(|release| {
                zerodeck_release::ReleaseTag::parse(&release.tag_name)
                    .ok()
                    .map(|tag| (tag, release))
            })
            .max_by(|(left, _), (right, _)| left.version.cmp(&right.version));
        if latest.is_some_and(|(_, release)| release.tag_name == tag) {
            tags.push(format!("{image}:beta"));
        }
    } else {
        let latest = releases
            .iter()
            .filter(|release| !release.draft && !release.prerelease)
            .filter_map(|release| zerodeck_release::ReleaseTag::parse(&release.tag_name).ok())
            .max_by(|left, right| left.version.cmp(&right.version));
        if latest.is_some_and(|release| release.text == tag) {
            let series = version_without_metadata.trim_start_matches('v');
            let minor = series.rsplit_once('.').map_or(series, |(prefix, _)| prefix);
            tags.push(format!("{image}:{minor}"));
            tags.push(format!("{image}:latest"));
        }
    }
    let mut args = vec![
        "buildx".to_owned(),
        "imagetools".to_owned(),
        "create".to_owned(),
        "--prefer-index=false".to_owned(),
    ];
    for tag in &tags {
        args.push("--tag".to_owned());
        args.push(tag.clone());
    }
    args.push(format!("{image}@{digest}"));
    let output = ProcessCommand::new("docker")
        .args(&args)
        .output()
        .map_err(|source| zerodeck_release::Error::Command {
            program: "docker".to_owned(),
            source,
        })?;
    if !output.status.success() {
        return Err(zerodeck_release::Error::Release(format!(
            "docker imagetools failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
        .into());
    }
    Ok(())
}

fn write_output<T: serde::Serialize>(
    path: Option<&std::path::Path>,
    value: &T,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    if let Some(path) = path {
        std::fs::write(path, bytes)?;
    } else {
        use std::io::Write as _;
        std::io::stdout().write_all(&bytes)?;
    }
    Ok(())
}

fn git(root: &std::path::Path, args: &[&str]) -> Result<String, zerodeck_release::Error> {
    let mut full = vec!["-C".to_owned(), root.display().to_string()];
    full.extend(args.iter().map(|arg| (*arg).to_owned()));
    zerodeck_release::util::run("git", &full, None)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
