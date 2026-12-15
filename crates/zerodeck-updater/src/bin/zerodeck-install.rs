//! Bounded install-manifest verification for the Steam Deck installer.
//!
//! This binary is shipped as an immutable release asset and verified by `install.sh` before it is
//! executed. It owns the verified plan through host activation.

#![forbid(unsafe_code)]
#![cfg(unix)]

use std::fs;
use std::io::IsTerminal as _;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zerodeck_updater::install_log::{InstallResult, ReportDetails};
use zerodeck_updater::{
    GenerationId, GenerationStore, IntegrityState, ReleaseIdentity, Selection, TrustStateStore,
};

use clap::{Parser, Subcommand};
use semver::Version;
use serde::{Deserialize, Serialize};
use zerodeck_updater::{
    Channel, HostInstallOptions, InstallManifest, InstallPlan, UpdateError, install_host,
    plan_exact_install, plan_install, verify_exact_descriptor_files, verify_install_manifest_files,
};

#[derive(Debug, Parser)]
#[command(
    name = "zerodeck-install",
    about = "Verify and plan a signed ZeroDeck install"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Verify the detached signature and print the normalized manifest.
    Verify {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        #[arg(long)]
        keys: PathBuf,
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long)]
        min_sequence: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Verify and plan downloads/disk use without changing anything.
    Plan {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        #[arg(long)]
        keys: PathBuf,
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long)]
        installed_version: Option<String>,
        #[arg(long)]
        free_bytes: u64,
        #[arg(long)]
        min_sequence: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Download, verify and install a signed release as the invoking user.
    Install {
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(
            long,
            default_value = "https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels"
        )]
        metadata_url: String,
        #[arg(
            long,
            default_value = "https://github.com/ygorsimoes/zerodeck/releases/download"
        )]
        targets_url: String,
        #[arg(long)]
        keys: PathBuf,
        /// Exact signed release tag (`vX.Y.Z`) from `channels/releases/<tag>/`.
        #[arg(long)]
        version: Option<String>,
        /// Install the official baseline, then switch to this approved PR preview.
        #[arg(long)]
        pr: Option<u64>,
        /// Require the PR preview to be full scope.
        #[arg(long)]
        full: bool,
        #[arg(long, alias = "dry-run")]
        check: bool,
        #[arg(long, requires = "check", conflicts_with = "pr")]
        json: bool,
        #[arg(long, conflicts_with = "channel")]
        beta: bool,
        #[arg(long,requires="yes",conflicts_with_all=["verbose","check"])]
        quiet: bool,
        #[arg(long)]
        verbose: bool,
        /// Output is plain text by default.
        #[arg(long)]
        no_color: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        force_reinstall: bool,
        #[arg(long, default_value = "/home/.zerodeck")]
        root: PathBuf,
        #[arg(long, default_value = "/home/.zerodeck")]
        controller_root: PathBuf,
        #[arg(long, default_value = "/etc/systemd/system")]
        systemd_dir: PathBuf,
        #[arg(long, default_value = "/etc/zerodeck")]
        config_dir: PathBuf,
        #[arg(long, default_value = "/etc/atomic-update.conf.d")]
        keep_list_dir: PathBuf,
        #[arg(long, default_value = "/home/deck/homebrew")]
        data_dir: PathBuf,
        #[arg(long, default_value = "http://127.0.0.1:1337")]
        ready_url: String,
        #[arg(long, default_value = "systemctl")]
        systemctl: PathBuf,
        #[arg(long)]
        allow_http: bool,
        #[arg(long, hide = true)]
        no_sudo: bool,
        #[arg(long, hide = true)]
        report_to_stderr: bool,
    },
    /// Install the host transaction (controller, units, recovery binary and one generation).
    Host {
        #[arg(long)]
        package: PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long)]
        generation: PathBuf,
        #[arg(long)]
        generation_sha256: String,
        #[arg(long, default_value = "/home/.zerodeck")]
        root: PathBuf,
        #[arg(long, default_value = "/home/.zerodeck")]
        controller_root: PathBuf,
        #[arg(long, default_value = "/etc/systemd/system")]
        systemd_dir: PathBuf,
        #[arg(long, default_value = "/etc/zerodeck")]
        config_dir: PathBuf,
        #[arg(long, default_value = "/etc/atomic-update.conf.d")]
        keep_list_dir: PathBuf,
        #[arg(long, default_value = "/home/deck/homebrew")]
        data_dir: PathBuf,
        #[arg(long, default_value = "http://127.0.0.1:1337")]
        ready_url: String,
        #[arg(long, default_value = "systemctl")]
        systemctl: PathBuf,
        #[arg(long)]
        start: bool,
        #[arg(long)]
        convert_existing_zerodeck: bool,
        /// Version from the signed installer/descriptor, when known.
        #[arg(long)]
        expected_version: Option<String>,
        /// Build identity from the signed installer/descriptor, when known.
        #[arg(long)]
        expected_build_id: Option<String>,
        #[arg(long)]
        check: bool,
    },
}

fn main() {
    if let Err(failure) = run(Cli::parse()) {
        match failure {
            InstallFailure::Error(error) => {
                let mapped = map_install_error(&error);
                print_mapped_error(&mapped);
            }
            // The child helper prints its mapped error and the parent forwards it.
            InstallFailure::Reported => {}
        }
        std::process::exit(1);
    }
}

fn print_mapped_error(mapped: &MappedInstallError) {
    eprintln!(
        "zerodeck-install: {} ({}, {})",
        mapped.title, mapped.stage, mapped.code
    );
    if !mapped.detail.is_empty() && mapped.detail != mapped.title {
        eprintln!("  detail: {}", mapped.detail);
    }
    eprintln!("  next: {}", mapped.next_step);
}

enum InstallFailure {
    Error(UpdateError),
    Reported,
}

impl From<UpdateError> for InstallFailure {
    fn from(error: UpdateError) -> Self {
        Self::Error(error)
    }
}

const REPORT_SENTINEL: &str = "ZERODECK_INSTALL_REPORT ";
const MAX_REPORT_LINE_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Default)]
struct ReportState {
    version: Option<String>,
    build_id: Option<String>,
    generation: Option<String>,
    recovery_result: Option<String>,
    previous_service_ready: Option<bool>,
    warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChildReport {
    result: InstallResult,
    #[serde(default)]
    stage: Option<String>,
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    build_id: Option<String>,
    #[serde(default)]
    generation: Option<String>,
    #[serde(default)]
    recovery_result: Option<String>,
    #[serde(default)]
    previous_service_ready: Option<bool>,
    #[serde(default)]
    warnings: Vec<String>,
}

impl ChildReport {
    fn with_state(
        result: InstallResult,
        stage: &str,
        error_code: Option<&str>,
        details: &ReportState,
    ) -> Self {
        Self {
            result,
            stage: Some(stage.to_owned()),
            error_code: error_code.map(str::to_owned),
            version: details.version.clone(),
            build_id: details.build_id.clone(),
            generation: details.generation.clone(),
            recovery_result: details.recovery_result.clone(),
            previous_service_ready: details.previous_service_ready,
            warnings: details.warnings.clone(),
        }
    }
}

struct MappedInstallError {
    stage: &'static str,
    code: String,
    title: String,
    detail: String,
    next_step: &'static str,
}

#[allow(clippy::too_many_lines)]
fn map_install_error(error: &UpdateError) -> MappedInstallError {
    let detail = error.to_string();
    let lower = detail.to_ascii_lowercase();
    if matches!(error, UpdateError::DownloadStatus { .. }) {
        let UpdateError::DownloadStatus { status, .. } = error else {
            unreachable!()
        };
        let next = match status {
            404 => {
                "The release asset is missing; check the selected version/channel or retry after publishing."
            }
            429 => "The server is rate-limiting requests; wait and retry.",
            500..=599 => "The server is temporarily unavailable; retry shortly.",
            _ => "Check the repository URLs and network access, then retry.",
        };
        return MappedInstallError {
            stage: "download",
            code: format!("DOWNLOAD_HTTP_{status}"),
            title: format!("Download failed with HTTP {status}."),
            detail,
            next_step: next,
        };
    }
    if matches!(
        error,
        UpdateError::Download { .. } | UpdateError::DownloadIdle { .. }
    ) {
        return MappedInstallError {
            stage: "download",
            code: "DOWNLOAD_NETWORK".into(),
            title: "Could not download a signed file.".into(),
            detail,
            next_step: "Check network/proxy connectivity, then rerun the installer.",
        };
    }
    if matches!(error, UpdateError::DownloadTooLarge { .. }) {
        return MappedInstallError {
            stage: "download",
            code: "DOWNLOAD_TOO_LARGE".into(),
            title: "A downloaded file exceeded its signed size limit.".into(),
            detail,
            next_step: "Check that the repository endpoint is serving the expected release.",
        };
    }
    if matches!(
        error,
        UpdateError::SizeMismatch { .. }
            | UpdateError::DigestMismatch { .. }
            | UpdateError::IntegrityMismatch { .. }
            | UpdateError::IntegrityUnverified(_)
            | UpdateError::CorruptGeneration(_)
    ) {
        return MappedInstallError {
            stage: "integrity",
            code: "INTEGRITY_MISMATCH".into(),
            title: "Downloaded or installed content failed integrity verification.".into(),
            detail,
            next_step: "Do not use the modified files; rerun install or run `zerodeck repair --check`.",
        };
    }
    if lower.contains("cancelled") {
        return MappedInstallError {
            stage: "confirmation",
            code: "CANCELLED".into(),
            title: "Installation cancelled.".into(),
            detail,
            next_step: "No managed changes were made; rerun the command when ready.",
        };
    }
    if lower.contains("not enough free space") || lower.contains("insufficient temporary space") {
        return MappedInstallError {
            stage: "space",
            code: "INSUFFICIENT_SPACE".into(),
            title: "Not enough free disk space to install safely.".into(),
            detail,
            next_step: "Free space on the target and temporary filesystems, then retry. Managed files were not changed.",
        };
    }
    if matches!(
        error,
        UpdateError::PreviewRejected(_) | UpdateError::PreviewActive
    ) || lower.contains("preview")
    {
        return MappedInstallError {
            stage: "preview",
            code: "PREVIEW_REJECTED".into(),
            title: "The PR preview could not be authorized or activated.".into(),
            detail,
            next_step: "Ensure the official baseline is installed with a provisioned preview keyring, then rerun with a current authorized preview.",
        };
    }
    if matches!(
        error,
        UpdateError::ServiceNotRunning(_)
            | UpdateError::ServiceNotRestarted(_)
            | UpdateError::ActivationFailed(_)
    ) || lower.contains("readiness")
        || lower.contains("daemon did not become ready")
    {
        return MappedInstallError {
            stage: "daemon_readiness",
            code: "DAEMON_READINESS_FAILED".into(),
            title: "The daemon did not become ready with the expected build.".into(),
            detail,
            next_step: "Inspect `zerodeck logs` or `zerodeck doctor`, then retry or run `zerodeck repair`.",
        };
    }
    if matches!(error, UpdateError::StaleRequest { .. })
        || lower.contains("signature")
        || lower.contains("metadata")
        || lower.contains("trust")
        || lower.contains("plan expired")
        || lower.contains("state changed")
        || lower.contains("sequence")
        || lower.contains("clock")
        || lower.contains("invalid repository")
        || lower.contains("https")
    {
        return MappedInstallError {
            stage: "plan",
            code: "PLAN_REJECTED".into(),
            title: "The signed installation plan was rejected or changed.".into(),
            detail,
            next_step: "Review the reported reason, verify network/clock/trust state, and rerun the installer.",
        };
    }
    if lower.contains("authorized installation") || lower.contains("sudo") {
        return MappedInstallError {
            stage: "authorization",
            code: "AUTHORIZATION_FAILED".into(),
            title: "Elevated installation did not complete.".into(),
            detail,
            next_step: "Approve the sudo prompt; if it was approved, read the error above and rerun.",
        };
    }
    if matches!(error, UpdateError::Io { .. }) {
        let UpdateError::Io { path, source } = error else {
            unreachable!()
        };
        return MappedInstallError {
            stage: "filesystem",
            code: "FILESYSTEM_IO".into(),
            title: format!("Filesystem operation failed at {}.", path.display()),
            detail: source.to_string(),
            next_step: "Check ownership, permissions and free space for that path, then retry.",
        };
    }
    MappedInstallError {
        stage: "install",
        code: "INSTALL_FAILED".into(),
        title: "Installation failed.".into(),
        detail,
        next_step: "Review the detail above, run `zerodeck doctor`, and retry or run `zerodeck repair`.",
    }
}

fn progress(options: &InstallOptions, message: &str) {
    if !options.quiet {
        eprintln!("==> {message}");
    }
}

fn mib(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / (1024 * 1024);
    format!("{}.{}", tenths / 10, tenths % 10)
}

#[allow(clippy::too_many_lines)]
fn run(cli: Cli) -> Result<(), InstallFailure> {
    match cli.command {
        Command::Verify {
            manifest,
            signature,
            keys,
            channel,
            min_sequence,
            json,
        } => {
            let channel = parse_channel(&channel)?;
            let manifest = verify(&manifest, &signature, &keys, channel, min_sequence)?;
            print_manifest(&manifest, json)?;
            Ok(())
        }
        Command::Plan {
            manifest,
            signature,
            keys,
            channel,
            installed_version,
            free_bytes,
            min_sequence,
            json,
        } => {
            let channel = parse_channel(&channel)?;
            let manifest = verify(&manifest, &signature, &keys, channel, min_sequence)?;
            let installed = installed_version
                .as_deref()
                .map(Version::parse)
                .transpose()
                .map_err(|error| {
                    UpdateError::InstallRejected(format!("installed version: {error}"))
                })?;
            let plan = plan_install(
                &manifest,
                installed.as_ref(),
                free_bytes,
                min_sequence,
                now(),
            )?;
            print_plan(&plan, json)?;
            Ok(())
        }
        Command::Install {
            channel,
            beta,
            quiet,
            verbose,
            no_color: _,
            metadata_url,
            targets_url,
            keys,
            version,
            pr,
            full,
            check,
            json,
            yes,
            force_reinstall,
            root,
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            allow_http,
            no_sudo,
            report_to_stderr,
        } => install(&InstallOptions {
            quiet,
            verbose,
            channel: if beta { "beta".into() } else { channel },
            metadata_url,
            targets_url,
            keys,
            version,
            pr,
            full,
            check,
            json,
            yes,
            force_reinstall,
            root,
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            allow_http,
            no_sudo,
            report_to_stderr,
        }),
        Command::Host {
            package,
            sha256,
            generation,
            generation_sha256,
            root,
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            start,
            convert_existing_zerodeck,
            expected_version,
            expected_build_id,
            check,
        } => {
            let outcome = install_host(&HostInstallOptions {
                package,
                package_sha256: sha256,
                generation,
                generation_sha256,
                root,
                controller_root,
                systemd_dir,
                config_dir,
                keep_list_dir,
                data_dir,
                ready_url,
                systemctl,
                start,
                convert: convert_existing_zerodeck,
                check,
                expected_version,
                expected_build_id,
                expected_generation: None,
            })?;
            println!(
                "installed host transaction for {} (changed={})",
                outcome.generation, outcome.changed
            );
            Ok(())
        }
    }
}

#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)]
struct InstallOptions {
    channel: String,
    quiet: bool,
    verbose: bool,
    metadata_url: String,
    targets_url: String,
    keys: PathBuf,
    version: Option<String>,
    pr: Option<u64>,
    full: bool,
    check: bool,
    json: bool,
    yes: bool,
    force_reinstall: bool,
    root: PathBuf,
    controller_root: PathBuf,
    systemd_dir: PathBuf,
    config_dir: PathBuf,
    keep_list_dir: PathBuf,
    data_dir: PathBuf,
    ready_url: String,
    systemctl: PathBuf,
    allow_http: bool,
    no_sudo: bool,
    report_to_stderr: bool,
}

#[allow(clippy::too_many_lines)]
fn install(options: &InstallOptions) -> Result<(), InstallFailure> {
    if options.version.is_some() && options.pr.is_some() {
        return Err(
            UpdateError::InstallRejected("choose --version or --pr, not both".to_owned()).into(),
        );
    }
    if options.full && options.pr.is_none() {
        return Err(UpdateError::InstallRejected("--full requires --pr".to_owned()).into());
    }
    let channel = parse_channel(&options.channel)?;
    let metadata = options.metadata_url.trim_end_matches('/');
    if !metadata.starts_with("https://") && !metadata.starts_with("http://") {
        return Err(UpdateError::InstallRejected("metadata URL must be http(s)".to_owned()).into());
    }
    if !options.allow_http && !metadata.starts_with("https://") {
        return Err(UpdateError::InstallRejected(
            "HTTPS is required unless --allow-http is passed for a local test".to_owned(),
        )
        .into());
    }
    for endpoint in [metadata, &options.targets_url] {
        let parsed = url::Url::parse(endpoint).map_err(|_| reject("invalid repository URL"))?;
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || endpoint.chars().any(char::is_whitespace)
            || !matches!(parsed.scheme(), "http" | "https")
        {
            return Err(reject("invalid repository URL").into());
        }
    }
    if !options.allow_http && !options.targets_url.starts_with("https://") {
        return Err(reject("HTTPS required for assets").into());
    }
    if options.pr == Some(0) || (options.pr.is_some() && options.force_reinstall) {
        return Err(reject("invalid preview request").into());
    }
    if !options.no_sudo
        && zerodeck_platform::current_process_identity().euid != 0
        && (!options.check || options.root.try_exists().unwrap_or(true))
    {
        let start = std::time::Instant::now();
        if !options.check {
            progress(
                options,
                "Requesting elevation and continuing as administrator...",
            );
        }
        let outcome = authorize(options);
        let report = outcome
            .report
            .clone()
            .unwrap_or_else(|| fallback_child_report(outcome.failed));
        if !options.check {
            record_child_report(options, &report, start.elapsed());
            if !outcome.failed {
                desktop_path_hint(options);
            }
        }
        if outcome.failed {
            if outcome.sentinel {
                return Err(InstallFailure::Reported);
            }
            return Err(InstallFailure::Error(outcome.error.unwrap_or_else(|| {
                reject("authorized installation did not complete")
            })));
        }
        return Ok(());
    }
    let work = std::env::temp_dir().join(format!("zerodeck-install-{}", uuid::Uuid::new_v4()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&work)
        .map_err(|source| UpdateError::Io {
            path: work.clone(),
            source,
        })?;
    let source_keys = std::env::var_os("ZERODECK_PROTECTED_INSTALL_KEYS")
        .map_or_else(|| options.keys.clone(), PathBuf::from);
    if !options.check {
        progress(options, "Verifying signed release metadata and trust...");
    }
    if options.verbose {
        eprintln!(
            "Verifying {} metadata for {} on {}",
            channel.as_str(),
            options.root.display(),
            std::env::consts::ARCH
        );
    }
    let mut pinned = options.clone();
    pinned.keys = work.join("keys.json");
    let started = std::time::Instant::now();
    let mut details = ReportState::default();
    let result = fs::copy(&source_keys, &pinned.keys)
        .map(|_| ())
        .map_err(|source| UpdateError::Io {
            path: options.keys.clone(),
            source,
        })
        .and_then(|()| install_inner(&pinned, channel, metadata, &work, &mut details));
    if let Err(cause) = fs::remove_dir_all(&work) {
        let warning = format!("installer temporary cleanup failed: {cause}");
        eprintln!("{warning}");
        details.warnings.push(warning);
    }
    if let Err(error) = &result
        && error.to_string().contains("recovery required")
    {
        details.recovery_result = Some("required".to_owned());
    }
    let (result_kind, failure_stage, failure_code) = classify_result(&result);
    let report = ChildReport::with_state(
        result_kind,
        failure_stage,
        failure_code.as_deref(),
        &details,
    );
    if options.report_to_stderr {
        emit_child_report(&report);
    } else if !options.check && zerodeck_platform::current_process_identity().euid != 0 {
        record_child_report(options, &report, started.elapsed());
    }
    match result {
        Ok(_) => Ok(()),
        Err(error) => Err(InstallFailure::Error(error)),
    }
}

fn classify_result(
    result: &Result<bool, UpdateError>,
) -> (InstallResult, &'static str, Option<String>) {
    match result {
        Ok(true) => (InstallResult::Noop, "complete", None),
        Ok(false) => (InstallResult::Success, "complete", None),
        Err(error) => {
            let mapped = map_install_error(error);
            let kind = if mapped.code == "CANCELLED" {
                InstallResult::Cancelled
            } else {
                InstallResult::Failure
            };
            (kind, mapped.stage, Some(mapped.code))
        }
    }
}

fn truncate_report_field(value: Option<&str>) -> Option<String> {
    value.map(|value| value.chars().take(400).collect::<String>())
}

fn emit_child_report(report: &ChildReport) {
    let bounded = ChildReport {
        result: report.result,
        stage: truncate_report_field(report.stage.as_deref()),
        error_code: truncate_report_field(report.error_code.as_deref()),
        version: truncate_report_field(report.version.as_deref()),
        build_id: truncate_report_field(report.build_id.as_deref()),
        generation: truncate_report_field(report.generation.as_deref()),
        recovery_result: truncate_report_field(report.recovery_result.as_deref()),
        previous_service_ready: report.previous_service_ready,
        warnings: report
            .warnings
            .iter()
            .take(10)
            .map(|warning| warning.chars().take(400).collect())
            .collect(),
    };
    if let Ok(json) = serde_json::to_string(&bounded)
        && json.len() <= MAX_REPORT_LINE_BYTES
    {
        eprintln!("{REPORT_SENTINEL}{json}");
    }
}

fn record_child_report(options: &InstallOptions, report: &ChildReport, elapsed: Duration) {
    let details = ReportDetails {
        stage: report.stage.as_deref(),
        error_code: report.error_code.as_deref(),
        version: report.version.as_deref().or(options.version.as_deref()),
        build_id: report.build_id.as_deref(),
        generation: report.generation.as_deref(),
        recovery_result: report.recovery_result.as_deref(),
        previous_service_ready: report.previous_service_ready,
        warnings: report.warnings.clone(),
    };
    match zerodeck_updater::install_log::record(
        install_operation(options),
        report.result,
        elapsed,
        &details,
    ) {
        Ok(_) if options.quiet => (),
        Ok(path) => eprintln!("Installation report: {}", path.display()),
        Err(error) => eprintln!("Could not save installation report: {error}"),
    }
}

fn install_operation(options: &InstallOptions) -> &'static str {
    if options.pr.is_some() {
        "preview"
    } else if options.force_reinstall {
        "repair"
    } else if options.version.is_some() {
        "pin"
    } else {
        "install"
    }
}

#[allow(clippy::too_many_lines)]
fn install_inner(
    options: &InstallOptions,
    channel: Channel,
    metadata: &str,
    work: &Path,
    report: &mut ReportState,
) -> Result<bool, UpdateError> {
    if let Some(version) = &options.version {
        return install_exact(options, channel, metadata, work, version, report);
    }
    if options.force_reinstall
        && let Some(installed) = installed_version(&options.root)?
    {
        // Repair is same-build: reinstall the exact signed descriptor for the installed version
        // instead of silently following the channel to a newer release.
        let mut exact = options.clone();
        exact.version = Some(format!("v{installed}"));
        return install_exact(
            &exact,
            channel,
            metadata,
            work,
            &format!("v{installed}"),
            report,
        );
    }
    if let Some(pr) = options.pr {
        let mut baseline = options.clone();
        baseline.version = None;
        baseline.pr = None;
        baseline.full = false;
        eprintln!("Requested PR #{pr}: the official baseline is a separate transaction");
        let _ = install_channel(&baseline, channel, metadata, work, report)?;
        if options.check {
            let preview = preview_plan(options, pr, work)?;
            record_preview_target(report, &preview);
            println!(
                "plan: after the official baseline ({}), switch to the approved preview for PR #{pr}{} ({})",
                preview.version,
                if options.full {
                    " (full scope required)"
                } else {
                    ""
                },
                preview.descriptor_digest
            );
            return Ok(false);
        }
        let baseline_generation = installed(&options.root, false)?
            .map(|(id, _)| id)
            .ok_or_else(|| reject("official baseline did not leave an installed generation"))?;
        let preview = preview_plan(options, pr, work)?;
        record_preview_target(report, &preview);
        confirm_preview(options, pr, &baseline_generation, &preview)?;
        switch_preview(
            options,
            pr,
            &preview.descriptor_digest,
            &baseline_generation,
        )?;
        return Ok(false);
    }
    install_channel(options, channel, metadata, work, report)
}

fn record_preview_target(report: &mut ReportState, preview: &PreviewPlan) {
    report.version = Some(preview.version.clone());
    report.build_id = Some(preview.build_id.clone());
    report.generation = Some(preview.managed_digest.clone());
}

// Publication can advance between requests. Retry the complete pair once and
// require the same signature and policy checks for both attempts.
fn fetch_signed_pair<T>(
    url: &str,
    document: &Path,
    signature: &Path,
    verify: impl Fn() -> Result<T, UpdateError>,
) -> Result<T, UpdateError> {
    let fetch = || {
        download(url, document, 1024 * 1024)?;
        download(&format!("{url}.sig"), signature, 1024)?;
        verify()
    };
    match fetch() {
        Err(UpdateError::InstallRejected(message))
            if message.ends_with("signature is not trusted") =>
        {
            fetch()
        }
        result => result,
    }
}

fn install_channel(
    options: &InstallOptions,
    channel: Channel,
    metadata: &str,
    work: &Path,
    report: &mut ReportState,
) -> Result<bool, UpdateError> {
    let manifest_name = format!("{}-install.json", channel.as_str());
    let manifest_path = work.join(&manifest_name);
    let signature_path = work.join(format!("{manifest_name}.sig"));
    let sequence_floor = read_sequence_floor(&options.root.join("state/trust.json"), channel)?;
    let manifest = fetch_signed_pair(
        &format!("{metadata}/{manifest_name}"),
        &manifest_path,
        &signature_path,
        || {
            verify_install_manifest_files(
                &manifest_path,
                &signature_path,
                &options.keys,
                channel,
                now(),
                sequence_floor,
            )
        },
    )?;
    let observed = installed(&options.root, options.force_reinstall)?;
    let installed = observed.as_ref().map(|(_, i)| &i.version);
    // Space is checked after the no-op decision in `apply_plan`, so a healthy installation is
    // never rejected for space needed by downloads that will not happen.
    let plan = plan_install(&manifest, installed, u64::MAX, sequence_floor, now())?;
    apply_plan(
        options,
        &plan,
        work,
        manifest.sequence,
        manifest.expires,
        observed.as_ref(),
        report,
    )
}

fn reject(message: &str) -> UpdateError {
    UpdateError::InstallRejected(message.to_owned())
}

#[allow(clippy::too_many_lines)]
fn apply_plan(
    options: &InstallOptions,
    plan: &InstallPlan,
    work: &Path,
    sequence: u64,
    expires: u64,
    observed: Option<&(GenerationId, ReleaseIdentity)>,
    report: &mut ReportState,
) -> Result<bool, UpdateError> {
    report.version = Some(plan.version.to_string());
    report.build_id = Some(plan.build_id.clone());
    report.generation = Some(plan.managed.digest.clone());
    let trust_store = TrustStateStore::new(options.root.join("state/trust.json"));
    let mut trust = installer_trust(trust_store.path())?;
    if (if options.version.is_some() {
        trust.descriptor_sequences.get(&plan.tag)
    } else {
        trust.channel_sequences.get(plan.channel.as_str())
    })
    .is_some_and(|floor| sequence < *floor)
    {
        return Err(reject("metadata sequence regressed"));
    }
    let time = now();
    if trust.trusted_time.is_some_and(|floor| time < floor) {
        return Err(reject("clock precedes trusted time"));
    }
    let keys = read_json(&options.keys)?;
    if let Some(digest) = &trust.trusted_root {
        let pinned = options.config_dir.join("trusted-root.json");
        // First-install recovery can remove config while the monotonic trust record survives.
        let pinned = match pinned.try_exists() {
            Ok(false) if observed.is_none() => options.keys.clone(),
            Ok(_) => pinned,
            Err(source) => {
                return Err(UpdateError::Io {
                    path: pinned,
                    source,
                });
            }
        };
        if &sha256_file(&pinned)? != digest || read_json(&pinned)? != keys {
            return Err(reject("pinned root changed"));
        }
    }
    let same = observed.is_some_and(|(id, identity)| {
        id.as_str() == plan.managed.digest
            && identity.version == plan.version
            && identity.build_id == plan.build_id
    });
    if options.force_reinstall && !same {
        return Err(reject(
            "repair requires the exact installed build and digest",
        ));
    }
    if !options.check {
        progress(
            options,
            "Checking installed generation, integrity and required space...",
        );
    }
    if !options.check
        && same
        && !options.force_reinstall
        && options.version.is_none()
        && trust.trusted_root.is_some()
        && let Some((id, identity)) = observed
        && matches!(
            GenerationStore::open_existing(&options.root)?.verify_integrity(id)?,
            (_, IntegrityState::Verified)
        )
        && already_running(options, plan, id, identity)?
    {
        let store = GenerationStore::open_existing(&options.root)?;
        let _lock = zerodeck_updater::acquire_maintenance_exclusive(&store)?;
        let accepted = now();
        let (_, integrity) = store.verify_integrity(id)?;
        if integrity != IntegrityState::Verified
            || installed(&options.root, false)?.as_ref() != observed
            || installer_trust(trust_store.path())? != trust
            || accepted < time
            || accepted >= expires
        {
            return Err(reject("state changed; review the plan again"));
        }
        trust
            .channel_sequences
            .insert(plan.channel.as_str().to_owned(), sequence);
        trust.trusted_time = Some(accepted);
        trust_store.write(&trust)?;
        if !options.quiet {
            println!("Already installed and ready: {}", plan.version);
        }
        return Ok(true);
    }
    let root_filesystem = options.root.parent().unwrap_or_else(|| Path::new("/"));
    let free = free_bytes(root_filesystem)?;
    if free < plan.required_disk_bytes {
        return Err(UpdateError::InstallRejected(format!(
            "not enough free space: need {} bytes, have {free}",
            plan.required_disk_bytes
        )));
    }
    if free_bytes(work)? < plan.download_bytes {
        return Err(reject(
            "insufficient temporary space for downloads and protected copies",
        ));
    }
    if options.json {
        println!(
            "{}",
            serde_json::json!({"plan":plan,"sequence":sequence,"expires":expires,"current":observed.map(|v|v.0.as_str())})
        );
        return Ok(false);
    }
    if !options.quiet {
        if let Some((id, identity)) = observed {
            println!("current: {} {} ({id})", identity.version, identity.build_id);
        }
        print_install_plan(plan);
        println!(
            "build {} sequence {sequence} expires {expires}",
            plan.build_id
        );
    }
    if options.check {
        return Ok(false);
    }
    if !options.yes {
        if !std::io::stdin().is_terminal() {
            return Err(reject("rerun with --yes in a noninteractive environment"));
        }
        eprintln!("Install this verified plan? [y/N]");
        let mut answer = String::new();
        std::io::stdin()
            .read_line(&mut answer)
            .map_err(|_| reject("confirmation unavailable"))?;
        if !answer.trim().eq_ignore_ascii_case("y") {
            return Err(reject("cancelled"));
        }
    }
    progress(options, "Downloading signed release assets...");
    let manual_path = work.join(&plan.manual.name);
    let managed_path = work.join(&plan.managed.name);
    progress(
        options,
        &format!(
            "Downloading {} ({} MiB)...",
            plan.manual.name,
            mib(plan.manual.size)
        ),
    );
    download_asset(
        &format!("{}/{}", options.targets_url.trim_end_matches('/'), plan.tag),
        &plan.manual.name,
        &manual_path,
        &plan.manual.digest,
        plan.manual.size,
    )?;
    progress(
        options,
        &format!(
            "Downloading {} ({} MiB)...",
            plan.managed.name,
            mib(plan.managed.size)
        ),
    );
    download_asset(
        &format!("{}/{}", options.targets_url.trim_end_matches('/'), plan.tag),
        &plan.managed.name,
        &managed_path,
        &plan.managed.digest,
        plan.managed.size,
    )?;
    progress(
        options,
        "Verifying downloaded SHA-256 digests and package layout...",
    );
    let host = HostInstallOptions {
        package: manual_path,
        package_sha256: plan.manual.digest.clone(),
        generation: managed_path,
        generation_sha256: plan.managed.digest.clone(),
        root: options.root.clone(),
        controller_root: options.controller_root.clone(),
        systemd_dir: options.systemd_dir.clone(),
        config_dir: options.config_dir.clone(),
        keep_list_dir: options.keep_list_dir.clone(),
        data_dir: options.data_dir.clone(),
        ready_url: options.ready_url.clone(),
        systemctl: options.systemctl.clone(),
        start: true,
        convert: observed.is_some(),
        check: false,
        expected_version: Some(plan.version.to_string()),
        expected_build_id: Some(plan.build_id.clone()),
        expected_generation: observed.map(|v| v.0.clone()),
    };
    progress(
        options,
        "Installing managed files and waiting for the daemon to become ready...",
    );
    let outcome = zerodeck_updater::install_host_checked(
        &host,
        options.force_reinstall,
        |store, root| {
            let accepted = now();
            if accepted >= expires
                || accepted < time
                || installed(store.root(), options.force_reinstall)?.as_ref() != observed
                || installer_trust(trust_store.path())? != trust
            {
                return Err(reject("plan expired or state changed; review a new plan"));
            }
            if read_json(root)? != keys {
                return Err(reject("package keyring differs from the verified root"));
            }
            if options.version.is_some() {
                trust
                    .descriptor_sequences
                    .insert(plan.tag.clone(), sequence);
            } else {
                trust
                    .channel_sequences
                    .insert(plan.channel.as_str().to_owned(), sequence);
            }
            trust.trusted_time = Some(accepted);
            trust.trusted_root = Some(sha256_file(root)?);
            trust_store.write(&trust)
        },
        |state| {
            let selection = if options.force_reinstall {
                state
                    .confirmed
                    .as_ref()
                    .map_or_default(|c| c.selection.clone())
            } else if options.version.is_some() {
                Selection::Pinned(ReleaseIdentity::new(
                    plan.version.clone(),
                    plan.build_id.clone(),
                ))
            } else {
                Selection::Follow(plan.channel)
            };
            if let Some(pending) = state.pending.as_mut() {
                pending.selection = selection;
            } else if let Some(confirmed) = state.confirmed.as_mut() {
                confirmed.selection = selection;
            }
            Ok(())
        },
    )?;
    report.generation = Some(outcome.generation.to_string());
    report.warnings.extend(outcome.warnings);
    if !options.quiet {
        println!(
            "Installed {} (daemon confirmed; Steam integration pending validation)",
            plan.version
        );
    }
    Ok(false)
}

fn already_running(
    options: &InstallOptions,
    plan: &InstallPlan,
    id: &GenerationId,
    identity: &ReleaseIdentity,
) -> Result<bool, UpdateError> {
    let state = zerodeck_updater::StateStore::new(options.root.join("state/update.json"))
        .inspect()?
        .unwrap_or_default();
    if state.preview.is_some()
        || !state
            .confirmed
            .is_some_and(|c| c.generation == *id && c.selection == Selection::Follow(plan.channel))
        || !options.controller_root.join("bin/zerodeckctl").is_file()
        || !zerodeck_updater::EXPECTED_UNITS
            .iter()
            .all(|unit| options.systemd_dir.join(unit).is_file())
    {
        return Ok(false);
    }
    let endpoint =
        url::Url::parse(&options.ready_url).map_err(|_| reject("invalid readiness URL"))?;
    let service = zerodeck_updater::SystemdService::with_systemctl(
        "zerodeck.service",
        endpoint,
        std::sync::Arc::new(zerodeck_updater::TokioSystemctl::with_binary(
            options.systemctl.clone(),
        )),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| reject("cannot start readiness probe"))?;
    Ok(runtime.block_on(async {
        matches!(
            tokio::time::timeout(Duration::from_secs(5), service.check_running(identity)).await,
            Ok(Ok(()))
        )
    }))
}

fn read_json(path: &Path) -> Result<serde_json::Value, UpdateError> {
    let bytes = fs::read(path).map_err(|source| UpdateError::Io {
        path: path.to_owned(),
        source,
    })?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[allow(clippy::too_many_lines)]
fn install_exact(
    options: &InstallOptions,
    _channel: Channel,
    metadata: &str,
    work: &Path,
    version: &str,
    report: &mut ReportState,
) -> Result<bool, UpdateError> {
    let tag = if version.starts_with('v') {
        version.to_owned()
    } else {
        format!("v{version}")
    };
    Version::parse(&tag[1..]).map_err(|_| reject("invalid exact release tag"))?;
    let base = format!("{metadata}/releases/{tag}");
    let descriptor_path = work.join("install-release.json");
    let signature_path = work.join("install-release.json.sig");
    let sequence_floor = installer_trust(&options.root.join("state/trust.json"))?
        .descriptor_sequences
        .get(&tag)
        .copied();
    let descriptor = fetch_signed_pair(
        &format!("{base}/install-release.json"),
        &descriptor_path,
        &signature_path,
        || {
            verify_exact_descriptor_files(
                &descriptor_path,
                &signature_path,
                &options.keys,
                &tag,
                now(),
                sequence_floor,
            )
        },
    )?;
    let observed = installed(&options.root, options.force_reinstall)?;
    let installed = observed.as_ref().map(|(_, i)| &i.version);
    let plan = plan_exact_install(
        &descriptor,
        installed,
        u64::MAX,
        now(),
        sequence_floor,
        false,
    )?;
    apply_plan(
        options,
        &plan,
        work,
        descriptor.sequence,
        descriptor.expires,
        observed.as_ref(),
        report,
    )
}

struct PreviewPlan {
    descriptor_digest: String,
    version: String,
    build_id: String,
    tested_sha: String,
    managed_digest: String,
    scope: zerodeck_protocol::PreviewScope,
    expires: u64,
}

fn preview_plan(
    options: &InstallOptions,
    pr: u64,
    work: &Path,
) -> Result<PreviewPlan, UpdateError> {
    use zerodeck_updater::{
        PreviewEnvironment, select_preview, verify_preview_files, verify_preview_index,
    };
    let keys = std::env::var_os(PreviewEnvironment::ROOT).map_or_else(
        || options.config_dir.join("preview-root.json"),
        PathBuf::from,
    );
    let keyring = fs::read(&keys).map_err(|_| {
        reject(
            "PR preview requires a verified baseline with preview-root.json provisioned; no preview was installed",
        )
    })?;
    let trust = TrustStateStore::new(options.root.join("state/trust.json")).read()?;
    let key_digest = sha256_file(&keys)?;
    if trust
        .preview_root
        .as_ref()
        .is_some_and(|root| root != &key_digest)
    {
        return Err(reject("preview root changed"));
    }
    let url = PreviewEnvironment::index_url();
    let doc = work.join("preview-index");
    let sig = work.join("preview-index.sig");
    download(&url, &doc, 1024 * 1024)?;
    download(&format!("{url}.sig"), &sig, 64 * 1024)?;
    let read = |path: &Path| {
        fs::read(path).map_err(|source| UpdateError::Io {
            path: path.to_owned(),
            source,
        })
    };
    let index = verify_preview_index(
        &read(&doc)?,
        &read(&sig)?,
        &keyring,
        trust.preview_sequence,
        now(),
    )?;
    if !trust
        .preview_revocations
        .iter()
        .all(|rev| index.revocations.contains(rev))
    {
        return Err(reject("preview revocation history regressed"));
    }
    let entry = select_preview(&index, pr, now())
        .ok_or_else(|| reject("no authorized, unexpired preview"))?;
    let base = format!(
        "{}/{}",
        PreviewEnvironment::targets_url().trim_end_matches('/'),
        entry.tag
    );
    let digest = download(&format!("{base}/{}", entry.descriptor), &doc, 1024 * 1024)?;
    download(
        &format!("{base}/{}", entry.descriptor_signature),
        &sig,
        64 * 1024,
    )?;
    let descriptor = verify_preview_files(&doc, &sig, &keys, now())?;
    if descriptor.pr != pr
        || descriptor.tested_sha != entry.tested_sha
        || descriptor.digest != entry.digest
        || descriptor.size != entry.size
        || descriptor.scope != entry.scope
        || (options.full && entry.scope != zerodeck_protocol::PreviewScope::Full)
    {
        return Err(reject("preview identity or scope mismatch"));
    }
    let expires = descriptor.expires.min(entry.expires);
    println!(
        "PR #{pr} {} commit {} build {} expires {expires} managed {} descriptor {digest}",
        entry.scope.as_str(),
        entry.tested_sha,
        descriptor.build_id,
        entry.digest,
    );
    if let Some(assets) = &descriptor.assets {
        println!(
            "manual {} installer {} recovery {}",
            assets.manual.digest, assets.installer.digest, assets.recover.digest
        );
    }
    Ok(PreviewPlan {
        descriptor_digest: digest,
        version: descriptor.version,
        build_id: descriptor.build_id,
        tested_sha: entry.tested_sha.clone(),
        managed_digest: entry.digest.clone(),
        scope: entry.scope,
        expires,
    })
}

fn confirm_preview(
    options: &InstallOptions,
    pr: u64,
    baseline_generation: &GenerationId,
    preview: &PreviewPlan,
) -> Result<(), UpdateError> {
    if options.yes {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        return Err(reject("rerun with --yes in a noninteractive environment"));
    }
    eprintln!(
        "PR preview: baseline {baseline_generation}; PR #{pr} {} commit {} build {} expires {} managed {} descriptor {}",
        preview.scope.as_str(),
        preview.tested_sha,
        preview.build_id,
        preview.expires,
        preview.managed_digest,
        preview.descriptor_digest
    );
    eprintln!("Install this verified preview? [y/N]");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|_| reject("confirmation unavailable"))?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        return Err(reject("cancelled"));
    }
    Ok(())
}

fn switch_preview(
    options: &InstallOptions,
    pr: u64,
    descriptor_digest: &str,
    baseline_generation: &GenerationId,
) -> Result<(), UpdateError> {
    let controller = options.controller_root.join("bin/zerodeckctl");
    if !controller.is_file() {
        return Err(UpdateError::InstallRejected(
            "the baseline install did not provide the controller".to_owned(),
        ));
    }
    let mut command = if options.no_sudo || zerodeck_platform::current_process_identity().euid == 0
    {
        ProcessCommand::new(&controller)
    } else {
        let mut command = ProcessCommand::new("sudo");

        command.arg(&controller);
        command
    };
    command
        .env(
            zerodeck_updater::PreviewEnvironment::ROOT,
            std::env::var_os(zerodeck_updater::PreviewEnvironment::ROOT).map_or_else(
                || options.config_dir.join("preview-root.json"),
                PathBuf::from,
            ),
        )
        .arg("--root")
        .arg(&options.root)
        .args(["switch", "pr", &pr.to_string(), "--start"])
        .arg("--expected-preview-descriptor")
        .arg(descriptor_digest)
        .arg("--expected-baseline-generation")
        .arg(baseline_generation.as_str());
    if options.full {
        command.arg("--full");
    }
    let output = command
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: controller.display().to_string(),
            status: source.to_string(),
        })?;
    if !output.status.success() {
        return Err(UpdateError::InstallRejected(format!(
            "official baseline installed; preview switch failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

fn desktop_path_hint(options: &InstallOptions) {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let home = PathBuf::from(home);
    let bin = home.join(".local/bin");
    if !fs::read_link(bin.join("zerodeck"))
        .is_ok_and(|target| target == options.controller_root.join("bin/zerodeck"))
    {
        return;
    }
    if !std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|path| path == bin)
    {
        if let Ok(shell) = std::env::var("SHELL")
            && let Some(name) = Path::new(&shell).file_name().and_then(|n| n.to_str())
        {
            match zerodeck_updater::user_integration::integrate_shell(&home, name) {
                Ok(true) => eprintln!("Added ~/.local/bin for new {name} sessions"),
                Ok(false) => eprintln!("Existing shell configuration preserved"),
                Err(error) => eprintln!("Could not configure PATH: {error}"),
            }
        }
        eprintln!(r#"To use zerodeck in this shell, run: export PATH="$HOME/.local/bin:$PATH""#);
    }
}

struct AuthorizationOutcome {
    report: Option<ChildReport>,
    sentinel: bool,
    failed: bool,
    error: Option<UpdateError>,
}

fn capture_child_report(stderr: impl std::io::Read) -> Option<ChildReport> {
    let mut reader = BufReader::new(stderr);
    let mut report = None;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if let Some(payload) = trimmed.strip_prefix(REPORT_SENTINEL) {
                    if let Ok(parsed) = serde_json::from_str::<ChildReport>(payload) {
                        report = Some(parsed);
                    }
                } else {
                    eprintln!("{trimmed}");
                }
            }
        }
    }
    report
}

fn fallback_child_report(failed: bool) -> ChildReport {
    ChildReport {
        result: if failed {
            InstallResult::Failure
        } else {
            InstallResult::Success
        },
        stage: Some(if failed { "authorization" } else { "complete" }.to_owned()),
        error_code: failed.then(|| "AUTHORIZATION_FAILED".to_owned()),
        version: None,
        build_id: None,
        generation: None,
        recovery_result: None,
        previous_service_ready: None,
        warnings: Vec::new(),
    }
}

fn authorize(options: &InstallOptions) -> AuthorizationOutcome {
    let script = r#"
set -eu
dir=$(mktemp -d /run/zerodeck-install.XXXXXX)
trap 'rm -rf "$dir"' EXIT
cp -- "$1" "$dir/helper"
chmod 700 "$dir/helper"
echo "$2  $dir/helper" | sha256sum -c - >/dev/null
export ZERODECK_UPDATE_METADATA_URL="$3" ZERODECK_UPDATE_TARGETS_URL="$4"
cp -- "$5" "$dir/keys"
echo "$6  $dir/keys" | sha256sum -c - >/dev/null
export ZERODECK_PROTECTED_INSTALL_KEYS="$dir/keys"
shift 6
"$dir/helper" "$@"
"#;
    let helper_digest = match sha256_file(Path::new("/proc/self/exe")) {
        Ok(digest) => digest,
        Err(error) => {
            return AuthorizationOutcome {
                report: Some(fallback_child_report(true)),
                sentinel: false,
                failed: true,
                error: Some(error),
            };
        }
    };
    let keys_digest = match sha256_file(&options.keys) {
        Ok(digest) => digest,
        Err(error) => {
            return AuthorizationOutcome {
                report: Some(fallback_child_report(true)),
                sentinel: false,
                failed: true,
                error: Some(error),
            };
        }
    };
    let mut command = ProcessCommand::new("sudo");
    command
        .args(["--", "/bin/sh", "-c", script, "zerodeck"])
        .arg(format!("/proc/{}/exe", std::process::id()))
        .arg(helper_digest)
        .arg(&options.metadata_url)
        .arg(&options.targets_url)
        .arg(&options.keys)
        .arg(keys_digest)
        .args(std::env::args_os().skip(1))
        .arg("--report-to-stderr")
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(source) => {
            return AuthorizationOutcome {
                report: Some(fallback_child_report(true)),
                sentinel: false,
                failed: true,
                error: Some(UpdateError::ExternalCommand {
                    program: "sudo".into(),
                    status: source.to_string(),
                }),
            };
        }
    };
    let report = child.stderr.take().and_then(capture_child_report);
    let status = match child.wait() {
        Ok(status) => status,
        Err(source) => {
            let sentinel = report.is_some();
            return AuthorizationOutcome {
                report: report.or_else(|| Some(fallback_child_report(true))),
                sentinel,
                failed: true,
                error: Some(UpdateError::ExternalCommand {
                    program: "zerodeck-install".into(),
                    status: source.to_string(),
                }),
            };
        }
    };
    let failed = !status.success();
    let sentinel = report.is_some();
    if failed && !sentinel {
        return AuthorizationOutcome {
            report: Some(fallback_child_report(true)),
            sentinel: false,
            failed: true,
            error: Some(reject(&format!(
                "authorized installation did not complete (exit {})",
                status.code().unwrap_or(-1)
            ))),
        };
    }
    let report = report.or_else(|| Some(fallback_child_report(false)));
    AuthorizationOutcome {
        report,
        sentinel,
        failed,
        error: None,
    }
}

fn print_install_plan(plan: &InstallPlan) {
    println!(
        "plan: {} {} -> {} ({} bytes download, {} bytes free required)",
        plan.channel.as_str(),
        plan.version,
        plan.tag,
        plan.download_bytes,
        plan.required_disk_bytes
    );
    println!("manual:  {} ({})", plan.manual.name, plan.manual.digest);
    println!("managed: {} ({})", plan.managed.name, plan.managed.digest);
}

fn http_client(url: &str) -> Result<&'static reqwest::blocking::Client, UpdateError> {
    static CLIENT: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    if CLIENT.get().is_none() {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10
                    || (attempt.url().scheme() != "https"
                        && attempt.previous().iter().any(|u| u.scheme() == "https"))
                {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .map_err(|source| UpdateError::Download {
                url: url.into(),
                source: Box::new(source.without_url()),
            })?;
        let _ = CLIENT.set(client);
    }
    CLIENT
        .get()
        .ok_or_else(|| reject("HTTP client unavailable"))
}

fn download(url: &str, destination: &Path, limit: u64) -> Result<String, UpdateError> {
    let client = http_client(url)?;
    let label = url.split(['?', '#']).next().unwrap_or_default();
    for attempt in 0..3 {
        let mut delay = 1u64 << attempt;
        let result = client
            .get(url)
            .timeout(Duration::from_secs(60 + limit / 65536))
            .send();
        let error = match result {
            Ok(response) if response.status().is_success() => {
                match stream(response, destination, limit) {
                    Err(UpdateError::Io { source, .. })
                        if matches!(
                            source.kind(),
                            std::io::ErrorKind::TimedOut
                                | std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::UnexpectedEof
                        ) =>
                    {
                        UpdateError::Io {
                            path: destination.to_owned(),
                            source,
                        }
                    }
                    other => return other,
                }
            }
            Ok(response) => {
                let status = response.status().as_u16();
                let error = UpdateError::DownloadStatus {
                    url: label.into(),
                    status,
                };
                if !matches!(status, 429 | 502..=504) {
                    return Err(error);
                }
                if let Some(seconds) = response
                    .headers()
                    .get("retry-after")
                    .and_then(|h| h.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    if seconds > 8 {
                        return Err(error);
                    }
                    delay = seconds;
                }
                error
            }
            Err(source) => {
                let transient = source.is_timeout() || source.is_connect() || source.is_request();
                let error = UpdateError::Download {
                    url: label.into(),
                    source: Box::new(source.without_url()),
                };
                if !transient {
                    return Err(error);
                }
                error
            }
        };
        if attempt == 2 {
            return Err(error);
        }
        eprintln!("Transient download failure; retrying in {delay}s");
        std::thread::sleep(Duration::from_secs(delay));
    }
    Err(reject("download retry budget exhausted"))
}

fn stream(
    mut response: reqwest::blocking::Response,
    destination: &Path,
    limit: u64,
) -> Result<String, UpdateError> {
    use sha2::Digest as _;
    let mut hash = sha2::Sha256::new();
    let mut file = fs::File::create(destination).map_err(|source| UpdateError::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    let mut total = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|source| UpdateError::Io {
                path: destination.to_path_buf(),
                source,
            })?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > limit {
            return Err(UpdateError::DownloadTooLarge { limit });
        }
        hash.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|source| UpdateError::Io {
                path: destination.to_path_buf(),
                source,
            })?;
    }
    Ok(hex::encode(hash.finalize()))
}

fn download_asset(
    base: &str,
    name: &str,
    destination: &Path,
    expected_digest: &str,
    expected_size: u64,
) -> Result<(), UpdateError> {
    let url = format!("{base}/{name}");
    let actual = download(&url, destination, expected_size)?;
    let size = fs::metadata(destination)
        .map_err(|source| UpdateError::Io {
            path: destination.to_path_buf(),
            source,
        })?
        .len();
    if size != expected_size {
        return Err(UpdateError::SizeMismatch {
            url,
            expected: expected_size,
            actual: size,
        });
    }

    if actual != expected_digest {
        return Err(UpdateError::DigestMismatch {
            expected: zerodeck_updater::GenerationId::new(expected_digest.to_owned())?,
            actual,
        });
    }
    Ok(())
}

fn installer_trust(path: &Path) -> Result<zerodeck_updater::TrustState, UpdateError> {
    let mut trust = TrustStateStore::new(path).read()?;
    // Merge pre-v2 floors in memory. A dry run must not rewrite the catalog.
    let catalog = path.with_file_name("catalog.json");
    let bytes = match fs::read(&catalog) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(trust),
        Err(source) => {
            return Err(UpdateError::Io {
                path: catalog,
                source,
            });
        }
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    if let Some(legacy) = value.get("channel_sequences") {
        let floors: std::collections::BTreeMap<String, u64> =
            serde_json::from_value(legacy.clone())?;
        for (channel, sequence) in floors {
            let floor = trust.channel_sequences.entry(channel).or_default();
            *floor = (*floor).max(sequence);
        }
    }
    if let Some(time) = value["last_verified_at"].as_u64() {
        trust.trusted_time = Some(trust.trusted_time.unwrap_or_default().max(time));
    }
    Ok(trust)
}

fn read_sequence_floor(path: &Path, channel: Channel) -> Result<Option<u64>, UpdateError> {
    Ok(installer_trust(path)?
        .channel_sequences
        .get(channel.as_str())
        .copied())
}

fn installed(
    root: &Path,
    repair: bool,
) -> Result<Option<(GenerationId, ReleaseIdentity)>, UpdateError> {
    if !root.try_exists().map_err(|source| UpdateError::Io {
        path: root.to_owned(),
        source,
    })? {
        return Ok(None);
    }
    let store = GenerationStore::open_existing(root)?;
    let state = zerodeck_updater::StateStore::new(root.join("state/update.json"))
        .inspect()?
        .unwrap_or_default();
    if let Some(journal) = zerodeck_updater::RecoveryJournal::read(root)?
        && !journal.is_committed(root)
    {
        return Err(reject("unfinished journal; run zerodeck-recover first"));
    }
    let current = store.current_reference()?;
    if state.pending.is_some()
        || state
            .confirmed
            .as_ref()
            .is_some_and(|c| Some(&c.generation) != current.as_ref())
    {
        return Err(reject(
            "inconsistent or pending installation; run recovery first",
        ));
    }
    current
        .map(|id| {
            let identity = match store.verify_generation(&id) {
                Ok(layout) => layout.identity(),
                Err(error) if repair && state.is_confirmed(&id) => {
                    // A missing binary or asset directory must not prevent same-digest repair.
                    let directory = store.generation_dir(&id);
                    let manifest = directory.join("release.json");
                    if !directory.symlink_metadata().is_ok_and(|m| m.is_dir())
                        || !manifest
                            .symlink_metadata()
                            .is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024)
                    {
                        return Err(error);
                    }
                    serde_json::from_value(read_json(&manifest)?)?
                }
                Err(error) => return Err(error),
            };
            Ok((id, identity))
        })
        .transpose()
}

fn installed_version(root: &Path) -> Result<Option<Version>, UpdateError> {
    Ok(installed(root, true)?.map(|(_, identity)| identity.version))
}

fn free_bytes(path: &Path) -> Result<u64, UpdateError> {
    let stat = rustix::fs::statvfs(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::from(source),
    })?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    use sha2::Digest as _;
    let mut file = fs::File::open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = sha2::Sha256::new();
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
    Ok(hex::encode(hasher.finalize()))
}

fn verify(
    manifest: &std::path::Path,
    signature: &std::path::Path,
    keys: &std::path::Path,
    channel: Channel,
    min_sequence: Option<u64>,
) -> Result<InstallManifest, UpdateError> {
    verify_install_manifest_files(manifest, signature, keys, channel, now(), min_sequence)
}

fn parse_channel(value: &str) -> Result<Channel, UpdateError> {
    Channel::parse(value).ok_or_else(|| UpdateError::InvalidChannel(value.to_owned()))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn print_manifest(manifest: &InstallManifest, json: bool) -> Result<(), UpdateError> {
    if json {
        println!("{}", serde_json::to_string_pretty(manifest)?);
        return Ok(());
    }
    println!(
        "verified {} {} ({}), sequence {}",
        manifest.channel, manifest.version, manifest.build_id, manifest.sequence
    );
    println!(
        "manual:  {} ({} bytes)",
        manifest.manual.name, manifest.manual.size
    );
    println!(
        "managed: {} ({} bytes)",
        manifest.managed.name, manifest.managed.size
    );
    Ok(())
}

fn print_plan(plan: &InstallPlan, json: bool) -> Result<(), UpdateError> {
    if json {
        println!("{}", serde_json::to_string_pretty(plan)?);
        return Ok(());
    }
    println!(
        "plan: {} {} -> {} ({} bytes, {} bytes free required)",
        plan.channel.as_str(),
        plan.version,
        plan.tag,
        plan.download_bytes,
        plan.required_disk_bytes
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{map_install_error, read_sequence_floor};
    use zerodeck_updater::{Channel, UpdateError};

    #[test]
    fn user_facing_errors_map_to_distinct_stages_and_codes() {
        let cases: Vec<(UpdateError, &str, &str)> = vec![
            (
                UpdateError::InstallRejected("cancelled".into()),
                "confirmation",
                "CANCELLED",
            ),
            (
                UpdateError::InstallRejected("not enough free space: need 1, have 0".into()),
                "space",
                "INSUFFICIENT_SPACE",
            ),
            (
                UpdateError::InstallRejected("install manifest signature is not trusted".into()),
                "plan",
                "PLAN_REJECTED",
            ),
            (
                UpdateError::DownloadStatus {
                    url: "https://example.test/file".into(),
                    status: 503,
                },
                "download",
                "DOWNLOAD_HTTP_503",
            ),
            (
                UpdateError::IntegrityMismatch {
                    generation: zerodeck_updater::GenerationId::new("a".repeat(64))
                        .expect("generation"),
                    reason: "changed".into(),
                },
                "integrity",
                "INTEGRITY_MISMATCH",
            ),
            (
                UpdateError::InstallRejected(
                    "authorized installation did not complete (exit 1)".into(),
                ),
                "authorization",
                "AUTHORIZATION_FAILED",
            ),
        ];
        for (error, stage, code) in cases {
            let mapped = map_install_error(&error);
            assert_eq!(mapped.stage, stage, "{error}");
            assert_eq!(mapped.code, code, "{error}");
            assert_ne!(mapped.next_step, "");
        }
    }

    #[test]
    fn legacy_floor_is_observed_without_writing_trust() {
        let directory = std::env::temp_dir().join(format!("legacy-trust-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).expect("directory");
        let catalog = directory.join("catalog.json");
        std::fs::write(&catalog, br#"{"channel_sequences":{"stable":42}}"#).expect("catalog");
        let path = directory.join("trust.json");
        assert_eq!(
            read_sequence_floor(&path, Channel::Stable).expect("floor"),
            Some(42)
        );
        assert!(!path.exists());
        std::fs::remove_file(catalog).expect("cleanup");
        std::fs::remove_dir(directory).expect("cleanup");
    }

    #[test]
    fn malformed_sequence_state_is_not_treated_as_absent() {
        let path =
            std::env::temp_dir().join(format!("zerodeck-install-floor-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"not json").expect("state");
        assert!(read_sequence_floor(&path, Channel::Stable).is_err());
        let _ = std::fs::remove_file(path);
    }
}
