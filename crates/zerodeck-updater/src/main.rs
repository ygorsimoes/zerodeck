//! `zerodeckctl` command-line entry point.

#![forbid(unsafe_code)]
#![cfg(unix)]
#![allow(clippy::large_futures)]

use std::fs;
use std::io::{IsTerminal as _, Write as _};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use semver::Version;
use serde::Serialize;
use url::Url;
use uuid::Uuid;
use zerodeck_protocol::{AdminAction, AdminAuthorization, AdminPhase, ReleaseTarget};
use zerodeck_updater::{
    ACTIVATION_DEADLINE, APPLY_UNIT, AdminOperationStore, AdminPlanStore, AdoptPluginRequest,
    ApplyRequest, ApplyRequestStore, AuthorizedRelease, BootRecoveryMarker, Catalog, Channel,
    DAEMON_UNIT, DoctorOptions, GenerationId, GenerationStore, HostInstallOptions,
    PreviewDescriptor, PreviewDescriptorExt, PreviewScope, QamMode, QamModeStore, RecoveryJournal,
    RecoveryMode, ReleaseIdentity, SelectionPolicy, StateStore, SystemCommandRunner,
    SystemdService, TokioSystemctl, TrustStateStore, UninstallOptions, UninstallOutcome,
    UpdateError, UpgradeOutcome, acquire_maintenance_exclusive, adopt_plugin, apply_pending,
    bootstrap_generation, check_updates, confirm_bootstrap, create_backup, disable_marker,
    enable_marker, enqueue_rollback_operation, enqueue_upgrade, enqueue_upgrade_with_channel,
    enqueue_upgrade_with_channel_policy, execute_uninstall, execute_user_integration,
    inspect_steam_prerequisite, install_host_with, lock_for_uninstall, mark_authorized,
    operation_for, plan_exact_install, plan_uninstall, plan_user_integration, prepare_apply,
    prepare_bootstrap, record_failure_best_effort, record_selection_best_effort, recover,
    recover_before_boot, resolve_admin_plan, resolve_explicit_plan, restore_backup, run_doctor,
    select_preview, stage_local_archive, stage_release, terminal_operation_path,
    verify_exact_descriptor_files, verify_preview_archive, verify_preview_files,
    verify_preview_index, verify_ready,
};

/// Root-owned update root. `/home` persists across `SteamOS` updates; `/usr` and most of `/var` do not.
const DEFAULT_ROOT: &str = "/home/.zerodeck";
/// Settings file written by the installer; `sudo` strips the environment, so it backs the variables.
const UPDATE_ENV_FILE: &str = "/etc/zerodeck/update.env";
const DEFAULT_READY_URL: &str = "http://127.0.0.1:1337";
const APPLY_LOCK_WAIT: Duration = Duration::from_secs(30);
const APPLY_LOCK_POLL: Duration = Duration::from_millis(200);
/// Distinct exit status for a staged candidate that needs an explicit `--start`.
const EXIT_REQUIRES_START: i32 = 75;

#[derive(Debug, Parser)]
#[command(
    name = "zerodeckctl",
    version,
    about = "ZeroDeck managed loader controller",
    after_help = "Exit codes: 0 success; 75 candidate staged but the managed service is stopped \
                  (rerun `upgrade --start`); 1 error."
)]
struct Cli {
    /// Root-owned update root (`current`, `generations/`, `state/`).
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        env = "ZERODECK_UPDATE_ROOT",
        default_value = DEFAULT_ROOT
    )]
    root: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Verify the trusted catalog and stage the newest eligible release.
    Update {
        /// Signed loader channel; defaults to the persisted selection.
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["stable", "beta", "testing"]))]
        channel: Option<String>,
        /// Report the selected release without downloading or staging it.
        #[arg(long)]
        check_only: bool,
        /// With --check-only, do not write the public status sidecar (public `zerodeck update`).
        #[arg(long, requires = "check_only")]
        read_only: bool,
        /// Use the persisted authorization without any network access (requires --check-only).
        #[arg(long, requires = "check_only")]
        offline: bool,
        /// Print one JSON object instead of human text.
        #[arg(long)]
        json: bool,
        /// Suppress human-oriented text; `--json` output is still emitted.
        #[arg(long)]
        quiet: bool,
        /// Stage and activate the selected release in one command (no-op when already current).
        #[arg(long, conflicts_with = "check_only")]
        apply: bool,
        /// With --apply, start a stopped managed service.
        #[arg(long, requires = "apply")]
        start: bool,
    },
    /// Request privileged activation of the staged candidate.
    Upgrade {
        /// Explicitly start a stopped managed service (required for a first install).
        #[arg(long)]
        start: bool,
        /// Channel the operator selected for the staged candidate; defaults to the persisted
        /// selection (Stable when unknown).
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["stable", "beta", "testing"]))]
        channel: Option<String>,
    },
    /// Select Stable, Beta, an exact version, or return to the rollback generation.
    Switch {
        /// `stable`, `beta`, `back`, `v<X.Y.Z>`, or `pr <N>`.
        #[arg(required = true, num_args = 1..=2)]
        target: Vec<String>,
        /// Start a stopped managed service as part of the switch.
        #[arg(long)]
        start: bool,
        /// Require the PR preview to have full scope.
        #[arg(long)]
        full: bool,
        /// Digest of the preview descriptor approved by the caller.
        #[arg(long, hide = true)]
        expected_preview_descriptor: Option<String>,
        /// Generation that must still be the official baseline before activating the preview.
        #[arg(long, hide = true)]
        expected_baseline_generation: Option<String>,
    },
    /// Typed QAM administration commands.
    Admin {
        #[command(subcommand)]
        command: AdminCommand,
    },
    /// Inspect or change the native QAM mode.
    Qam {
        /// `status`, `off`, `auto` or `on`.
        #[arg(value_enum)]
        action: QamAction,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the redacted installed, staged, pending, and last-result summary.
    Status {
        /// Print machine-readable JSON instead of the line-oriented summary.
        #[arg(long)]
        json: bool,
    },
    /// Inspect or explicitly provision Steam's CEF remote-debugging marker (run as the desktop user).
    SteamPreflight {
        /// Steam user home (default: the invoking user's `$HOME`).
        #[arg(long, env = "DECKY_USER_HOME")]
        home: Option<PathBuf>,
        /// Create the marker after an explicit user decision.
        #[arg(long, conflicts_with = "disable_marker")]
        enable_marker: bool,
        /// Remove a marker that this tool created and still owns.
        #[arg(long, conflicts_with = "enable_marker")]
        disable_marker: bool,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Read-only diagnostics for the installation, the daemon and the plugin store.
    Doctor {
        /// Base URL of the running daemon.
        #[arg(long, env = "ZERODECK_READY_URL", default_value = DEFAULT_READY_URL)]
        ready_url: String,
        /// Directory containing the packaged systemd units.
        #[arg(long, default_value = "/etc/systemd/system")]
        systemd_dir: PathBuf,
        /// Plugin store that contains `plugins/`.
        #[arg(long, env = "PRIVILEGED_PATH", default_value = "/home/deck/homebrew")]
        plugin_root: PathBuf,
        /// Host user home used to read the Steam client channel and PID.
        #[arg(long, env = "DECKY_USER_HOME", default_value = "/home/deck")]
        steam_home: PathBuf,
        /// Print the report as JSON instead of one line per check.
        #[arg(long)]
        json: bool,
    },
    /// Inspect an opt-in development preview descriptor (read-only).
    Preview {
        #[command(subcommand)]
        command: PreviewCommand,
    },
    /// Show bounded, redacted service log entries (read-only).
    Logs {
        /// Keep printing new entries until interrupted.
        #[arg(long)]
        follow: bool,
        /// Number of recent entries to show per unit.
        #[arg(
            long,
            default_value_t = 100,
            value_parser = clap::value_parser!(u16).range(1..=1000)
        )]
        lines: u16,
    },
    /// Print a shell completion script for the public `zerodeck` command.
    Completions {
        /// Shell to generate completions for.
        #[arg(value_enum, default_value_t = clap_complete::Shell::Bash)]
        shell: clap_complete::Shell,
    },
    /// Export plugin settings and data to a new verified archive (mode 0600).
    Backup {
        /// Daemon home containing `settings/` and `data/`.
        #[arg(long, env = "UNPRIVILEGED_PATH", default_value = "/home/deck/homebrew")]
        homebrew: PathBuf,
        /// Output archive path; must not already exist (existing files, symlinks and directories
        /// are refused).
        #[arg(long)]
        output: PathBuf,
    },
    /// Restore plugin settings and data from a verified archive (the service must be stopped).
    Restore {
        /// Daemon home containing `settings/` and `data/`.
        #[arg(long, env = "UNPRIVILEGED_PATH", default_value = "/home/deck/homebrew")]
        homebrew: PathBuf,
        /// Verified backup archive.
        #[arg(long)]
        archive: PathBuf,
        /// Required SHA-256 of the archive.
        #[arg(long)]
        sha256: String,
    },
    /// Request offline restoration of the retained rollback target.
    Rollback,
    /// Remove the managed installation; plugins, settings and data stay in the plugin home.
    Uninstall {
        /// Skip the confirmation prompt (for automation that already reviewed the plan).
        #[arg(long)]
        yes: bool,
        /// Directory that receives the retained generations (default: `<root>.removed-<time>`).
        #[arg(long)]
        retain: Option<PathBuf>,
        /// Directory containing the packaged systemd units.
        #[arg(long, default_value = "/etc/systemd/system")]
        systemd_dir: PathBuf,
        /// Directory containing the trusted root and update endpoints.
        #[arg(long, default_value = "/etc/zerodeck")]
        config_dir: PathBuf,
        /// `SteamOS` atomic-update keep-list entry created by the installer.
        #[arg(long, default_value = "/etc/atomic-update.conf.d/zerodeck.conf")]
        keep_list: PathBuf,
        /// Plugin home that is preserved (`~/homebrew`).
        #[arg(long, env = "UNPRIVILEGED_PATH", default_value = "/home/deck/homebrew")]
        homebrew: PathBuf,
        /// Host user home whose user-level link, PATH blocks and Desktop entries belong to.
        #[arg(long, env = "DECKY_USER_HOME", default_value = "/home/deck")]
        user_home: PathBuf,
        /// Remove only the user-level link, PATH blocks and Desktop entries. Run as the desktop
        /// user, never through sudo; the privileged removal never touches these paths.
        #[arg(long)]
        user_integration: bool,
        /// systemctl executable (tests use a fake).
        #[arg(long, default_value = "systemctl")]
        systemctl: PathBuf,
    },
    /// Administrative first install or conversion to an already extracted verified generation.
    Bootstrap {
        /// Generation digest extracted under the update root's `generations/` directory.
        #[arg(long, default_value = "")]
        generation: String,
        /// Retain an existing active generation as the rollback target.
        #[arg(long)]
        convert_existing_zerodeck: bool,
        /// Validate refusal conditions and print the plan without changing state.
        #[arg(long)]
        check: bool,
        /// Switch to the generation and record a pending transaction without confirming it.
        #[arg(long, conflicts_with_all = ["check", "confirm"])]
        prepare: bool,
        /// Promote a previously prepared generation to `last_confirmed` after readiness.
        #[arg(long, conflicts_with_all = ["check", "prepare"])]
        confirm: bool,
    },
    /// Remove a digest from the failed-trial quarantine after it was reviewed.
    Unquarantine {
        /// Quarantined generation digest.
        digest: String,
    },
    /// Root-only: verify a local plugin ZIP and publish it into a root-controlled plugin store.
    ///
    /// The authenticated UI cannot install, replace or remove privileged plugin code.
    AdoptPlugin {
        /// Root-controlled plugin store (the directory that contains `plugins/`).
        #[arg(long)]
        plugin_root: PathBuf,
        /// Absolute path to the plugin ZIP.
        #[arg(long)]
        archive: PathBuf,
        /// Required SHA-256 of the archive.
        #[arg(long)]
        sha256: String,
        /// Directory name inside the plugin store.
        #[arg(long)]
        directory: String,
        /// Manifest `name` the archive must contain.
        #[arg(long)]
        expected_name: String,
    },
    /// Internal: consume the single apply request (runs in `zerodeck-apply.service`).
    #[command(hide = true)]
    Apply,
    /// Reconcile an interrupted activation, or discard a stale unconsumed apply request.
    Recover {
        /// Remove the apply request when no activation transaction is pending.
        #[arg(long)]
        discard_request: bool,
    },
    /// Internal: reconcile disk state after the apply unit exits.
    #[command(hide = true)]
    RecoverAfterApply,
    /// Internal: reconcile disk state once before the daemon starts on boot.
    #[command(hide = true)]
    RecoverBoot,
    /// Internal: exec the selected generation's daemon as systemd's main process.
    #[command(hide = true)]
    ExecCurrent,
}

/// Typed QAM administration subcommands.
#[derive(Debug, Subcommand)]
enum AdminCommand {
    /// Read the last signed update check.
    Check {
        #[arg(long)]
        json: bool,
    },
    /// Resolve an action into a single-use plan.
    Plan {
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(["upgrade", "switch", "rollback", "uninstall"]))]
        action: String,
        #[arg(num_args = 0..)]
        target: Vec<String>,
        #[arg(long)]
        full: bool,
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["polkit", "cli-only", "unavailable"]))]
        authorization: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Apply one authorized plan.
    Apply {
        #[arg(long)]
        plan: Uuid,
        #[arg(long)]
        json: bool,
    },
    /// Apply the exact plan named by `ZERODECK_ADMIN_PLAN` (root oneshot service).
    ApplyEnv {
        #[arg(long)]
        json: bool,
    },
    /// Validate one plan without consuming it (the daemon checks before starting the service).
    Verify {
        #[arg(long)]
        plan: Uuid,
        #[arg(long)]
        require_authorization: bool,
        #[arg(long)]
        json: bool,
    },
    /// Read one persisted operation by id.
    Operation {
        id: Uuid,
        #[arg(long)]
        json: bool,
    },
    /// Cancel one unconsumed plan so a fresh one can be created.
    Cancel {
        #[arg(long)]
        plan: Uuid,
        #[arg(long)]
        json: bool,
    },
    /// Advertise the administrative contract implemented by this controller.
    Capabilities {
        #[arg(long)]
        json: bool,
    },
    /// Mark one plan authorized after the OS-mediated prompt.
    Authorize {
        #[arg(long)]
        plan: Uuid,
        /// Confirm after reviewing the printed plan; required when stdin is not a terminal.
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Read the persisted plan and operation state.
    Status {
        #[arg(long)]
        json: bool,
    },
}

/// Closed native QAM actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum QamAction {
    Status,
    Off,
    Auto,
    On,
}

#[derive(Debug, Subcommand)]
enum PreviewCommand {
    /// Verify a signed preview descriptor and, optionally, the exact candidate archive.
    Show {
        /// Signed JSON descriptor.
        #[arg(long)]
        descriptor: PathBuf,
        /// Detached ed25519 signature, hex over the exact descriptor bytes.
        #[arg(long)]
        signature: PathBuf,
        /// Pinned preview keyring (opt-in; absent unless previews were enabled).
        #[arg(
            long,
            env = "ZERODECK_PREVIEW_ROOT",
            default_value = "/etc/zerodeck/preview-root.json"
        )]
        keys: PathBuf,
        /// Candidate archive whose size and digest must match the descriptor.
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Print the verified descriptor as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Verify and extract an authorized managed preview into the generation store.
    ///
    /// This never switches the active generation or starts the service.
    Stage {
        /// Signed JSON descriptor.
        #[arg(long)]
        descriptor: PathBuf,
        /// Detached ed25519 signature, hex over the exact descriptor bytes.
        #[arg(long)]
        signature: PathBuf,
        /// Pinned preview keyring (opt-in; absent unless previews were enabled).
        #[arg(
            long,
            env = "ZERODECK_PREVIEW_ROOT",
            default_value = "/etc/zerodeck/preview-root.json"
        )]
        keys: PathBuf,
        /// Exact candidate archive named by the descriptor.
        #[arg(long)]
        archive: PathBuf,
        /// Verify and print the plan without writing anything.
        #[arg(long)]
        check: bool,
        /// Confirm staging this signed candidate (required outside `--check`).
        #[arg(long)]
        yes: bool,
    },
    /// Verify, stage and activate an authorized managed preview.
    Install {
        /// Signed JSON descriptor (or use --pr/--run/--attempt/--sha for an imported bundle).
        #[arg(long)]
        descriptor: Option<PathBuf>,
        /// Detached ed25519 signature, hex over the exact descriptor bytes.
        #[arg(long)]
        signature: Option<PathBuf>,
        /// Pinned preview keyring (opt-in; absent unless previews were enabled).
        #[arg(
            long,
            env = "ZERODECK_PREVIEW_ROOT",
            default_value = "/etc/zerodeck/preview-root.json"
        )]
        keys: PathBuf,
        /// Exact candidate archive named by the descriptor.
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Imported PR number.
        #[arg(long)]
        pr: Option<u64>,
        /// Imported workflow run id.
        #[arg(long)]
        run: Option<u64>,
        /// Imported workflow run attempt.
        #[arg(long)]
        attempt: Option<u32>,
        /// Imported tested commit.
        #[arg(long)]
        sha: Option<String>,
        /// Verify and print the plan without staging or activating.
        #[arg(long)]
        check: bool,
        /// Confirm entering the preview (required outside `--check`).
        #[arg(long)]
        yes: bool,
        /// Replace the active preview while keeping the original pre-preview anchor.
        #[arg(long)]
        replace: bool,
        /// Start a stopped managed service as part of activation.
        #[arg(long)]
        start: bool,
    },
    /// Verify and import an approved preview bundle without staging or activating it.
    Import {
        /// Directory containing descriptor.json, its signature, payload/ and qualification.json.
        #[arg(long)]
        bundle: PathBuf,
        /// Pinned preview keyring (opt-in; absent unless previews were enabled).
        #[arg(
            long,
            env = "ZERODECK_PREVIEW_ROOT",
            default_value = "/etc/zerodeck/preview-root.json"
        )]
        keys: PathBuf,
        /// Verify and print the plan without copying.
        #[arg(long)]
        check: bool,
        /// Confirm importing the verified bundle.
        #[arg(long)]
        yes: bool,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// List imported preview bundles (read-only).
    List {
        /// Only show this pull request.
        #[arg(long)]
        pr: Option<u64>,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove an inactive imported preview bundle.
    Remove {
        /// Pull request number.
        #[arg(long)]
        pr: u64,
        /// Tested archive digest.
        #[arg(long)]
        digest: String,
        /// Confirm removal.
        #[arg(long)]
        yes: bool,
    },
    /// Leave an active preview: restore the anchor offline or select a fresh channel release.
    Leave {
        /// Restore the retained pre-preview generation without network access.
        #[arg(long)]
        offline: bool,
        /// Select and activate the freshest signed release of this channel (may be older).
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["stable", "testing"]))]
        channel: Option<String>,
        /// Confirm leaving the preview (required).
        #[arg(long)]
        yes: bool,
        /// Start a stopped managed service as part of the activation.
        #[arg(long)]
        start: bool,
    },
}

#[tokio::main]
async fn main() {
    // `~/.local/bin/zerodeck` is a link to this binary. Help and usage should show the name the
    // user invoked, while `zerodeckctl` stays the administrative contract used by systemd and docs.
    let invoked = std::env::args_os()
        .next()
        .and_then(|path| {
            std::path::Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "zerodeckctl".to_owned());
    let name = if invoked == "zerodeck" {
        "zerodeck"
    } else {
        "zerodeckctl"
    };
    let matches = Cli::command().name(name).get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    if let Err(error) = run(cli).await {
        eprintln!("zerodeckctl: {error}");
        std::process::exit(exit_code(&error));
    }
}

fn exit_code(error: &UpdateError) -> i32 {
    match error {
        UpdateError::StartRequired => EXIT_REQUIRES_START,
        UpdateError::UninstallRequiresConfirmation => 2,
        _ => 1,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "the subcommand dispatch is intentionally one match"
)]
async fn run(cli: Cli) -> Result<(), UpdateError> {
    match cli.command {
        Command::Update {
            channel,
            check_only,
            read_only,
            offline,
            json,
            quiet,
            apply,
            start,
        } => {
            let result = run_update(
                &cli.root,
                channel.as_deref(),
                check_only,
                read_only,
                offline,
                json,
                apply,
                start,
                quiet,
                false,
            )
            .await;
            if check_only
                && json
                && let Err(failure) = &result
                && !failure.json_reported
            {
                println!(
                    "{}",
                    serde_json::json!({
                        "kind": "error",
                        "channel": channel.as_deref(),
                        "available": serde_json::Value::Null,
                        "error": failure.error.to_string(),
                    })
                );
            }
            // The panel reads the last check; keep the command result authoritative and only record
            // a coarse catalog failure. An invalid channel name or a local problem such as a held
            // maintenance lock leaves the previous snapshot untouched.
            if check_only
                && !read_only
                && let Err(failure) = &result
                && let Some(channel) = Channel::parse(channel.as_deref().unwrap_or("stable"))
            {
                record_failure_best_effort(&cli.root, channel, &failure.error);
                zerodeck_updater::public_status::refresh_from_root(&cli.root);
            }
            result.map(|_| ()).map_err(UpdateError::from)
        }
        Command::Upgrade { start, channel } => {
            run_upgrade(&cli.root, start, channel.as_deref()).await
        }
        Command::Switch {
            target,
            start,
            full,
            expected_preview_descriptor,
            expected_baseline_generation,
        } => {
            run_switch(
                &cli.root,
                &target.join(" "),
                start,
                full,
                expected_preview_descriptor.as_deref(),
                expected_baseline_generation.as_deref(),
            )
            .await
        }
        Command::Admin { command } => run_admin(&cli.root, command).await,
        Command::Qam { action, json } => run_qam(&cli.root, action, json),
        Command::Status { json } => run_status(&cli.root, json),
        Command::SteamPreflight {
            home,
            enable_marker,
            disable_marker,
            json,
        } => run_steam_preflight(home, enable_marker, disable_marker, json),
        Command::Doctor {
            ready_url,
            systemd_dir,
            plugin_root,
            steam_home,
            json,
        } => {
            run_doctor_command(
                &cli.root,
                &ready_url,
                &systemd_dir,
                &plugin_root,
                &steam_home,
                json,
            )
            .await
        }
        Command::Preview { command } => match command {
            PreviewCommand::Show {
                descriptor,
                signature,
                keys,
                archive,
                json,
            } => run_preview_show(&descriptor, &signature, &keys, archive.as_deref(), json),
            PreviewCommand::Stage {
                descriptor,
                signature,
                keys,
                archive,
                check,
                yes,
            } => run_preview_stage(
                &cli.root,
                &descriptor,
                &signature,
                &keys,
                &archive,
                check,
                yes,
            ),
            PreviewCommand::Install {
                descriptor,
                signature,
                keys,
                archive,
                pr,
                run,
                attempt,
                sha,
                check,
                yes,
                replace,
                start,
            } => {
                if let Some(pr) = pr {
                    if descriptor.is_some() || signature.is_some() || archive.is_some() {
                        return Err(UpdateError::PreviewRejected(
                            "--pr cannot be combined with --descriptor, --signature or --archive"
                                .to_owned(),
                        ));
                    }
                    let run = run.ok_or_else(|| {
                        UpdateError::PreviewRejected("--run is required with --pr".to_owned())
                    })?;
                    let attempt = attempt.ok_or_else(|| {
                        UpdateError::PreviewRejected("--attempt is required with --pr".to_owned())
                    })?;
                    let sha = sha.ok_or_else(|| {
                        UpdateError::PreviewRejected("--sha is required with --pr".to_owned())
                    })?;
                    let (record, directory) =
                        zerodeck_updater::resolve_record(&cli.root, pr, run, attempt, &sha)?;
                    run_preview_install(
                        &cli.root,
                        &directory.join(&record.descriptor),
                        &directory.join(&record.signature),
                        &keys,
                        &directory.join(&record.archive),
                        check,
                        yes,
                        replace,
                        start,
                        None,
                        None,
                        None,
                    )
                    .await
                } else {
                    let descriptor = descriptor.ok_or_else(|| {
                        UpdateError::PreviewRejected("--descriptor or --pr is required".to_owned())
                    })?;
                    let signature = signature.ok_or_else(|| {
                        UpdateError::PreviewRejected("--signature or --pr is required".to_owned())
                    })?;
                    let archive = archive.ok_or_else(|| {
                        UpdateError::PreviewRejected("--archive or --pr is required".to_owned())
                    })?;
                    run_preview_install(
                        &cli.root,
                        &descriptor,
                        &signature,
                        &keys,
                        &archive,
                        check,
                        yes,
                        replace,
                        start,
                        None,
                        None,
                        None,
                    )
                    .await
                }
            }
            PreviewCommand::Import {
                bundle,
                keys,
                check,
                yes,
                json,
            } => run_preview_import(&cli.root, &bundle, &keys, check, yes, json),
            PreviewCommand::List { pr, json } => run_preview_list(&cli.root, pr, json),
            PreviewCommand::Remove { pr, digest, yes } => {
                run_preview_remove(&cli.root, pr, &digest, yes)
            }
            PreviewCommand::Leave {
                offline,
                channel,
                yes,
                start,
            } => run_preview_leave(&cli.root, offline, channel.as_deref(), yes, start).await,
        },
        Command::Logs { follow, lines } => run_logs(follow, lines),
        Command::Completions { shell } => {
            let mut command = Cli::command().name("zerodeck");
            clap_complete::generate(shell, &mut command, "zerodeck", &mut std::io::stdout());
            Ok(())
        }
        Command::Backup { homebrew, output } => run_backup_command(&homebrew, &output),
        Command::Restore {
            homebrew,
            archive,
            sha256,
        } => run_restore_command(&cli.root, &homebrew, &archive, &sha256).await,
        Command::Rollback => run_rollback(&cli.root).await,
        Command::Uninstall {
            yes,
            retain,
            systemd_dir,
            config_dir,
            keep_list,
            homebrew,
            user_home,
            user_integration,
            systemctl,
        } => {
            if user_integration {
                run_user_integration(&user_home, yes)
            } else {
                run_uninstall(
                    &cli.root,
                    &user_home,
                    &UninstallOptions {
                        root: cli.root.clone(),
                        retain,
                        systemd_dir,
                        config_dir,
                        keep_list,
                        homebrew,
                        systemctl,
                    },
                    yes,
                )
            }
        }
        Command::Bootstrap {
            generation,
            convert_existing_zerodeck,
            check,
            prepare,
            confirm,
        } => run_bootstrap(
            &cli.root,
            &generation,
            convert_existing_zerodeck,
            check,
            prepare,
            confirm,
        ),
        Command::Recover { discard_request } => run_recover(&cli.root, discard_request).await,
        Command::Unquarantine { digest } => run_unquarantine(&cli.root, &digest),
        Command::AdoptPlugin {
            plugin_root,
            archive,
            sha256,
            directory,
            expected_name,
        } => {
            run_adopt_plugin(
                &cli.root,
                AdoptPluginRequest {
                    plugin_root,
                    archive,
                    sha256,
                    directory,
                    expected_name,
                },
            )
            .await
        }
        Command::Apply => run_apply(&cli.root).await,
        Command::RecoverAfterApply => {
            let (store, state, service) = open_runtime(&cli.root)?;
            recover(&store, &state, &service, RecoveryMode::AfterApply).await?;
            print!("{}", summary_line(&state.read()?));
            Ok(())
        }
        Command::RecoverBoot => {
            // Boot recovery is disk-only: do not parse a readiness URL or construct an HTTP
            // client that the ordered daemon start does not need.
            let store = GenerationStore::new(&cli.root)?;
            let state = state_store(&cli.root);
            recover_before_boot(&store, &state).await?;
            print!("{}", summary_line(&state.read()?));
            Ok(())
        }
        Command::ExecCurrent => exec_current(&cli.root),
    }
}

#[derive(Debug)]
struct UpdateRunFailure {
    error: UpdateError,
    json_reported: bool,
}

impl From<UpdateError> for UpdateRunFailure {
    fn from(error: UpdateError) -> Self {
        Self {
            error,
            json_reported: false,
        }
    }
}

impl From<UpdateRunFailure> for UpdateError {
    fn from(failure: UpdateRunFailure) -> Self {
        failure.error
    }
}

#[allow(
    clippy::too_many_lines,
    clippy::fn_params_excessive_bools,
    clippy::too_many_arguments
)]
async fn run_update(
    root: &Path,
    channel: Option<&str>,
    check_only: bool,
    read_only: bool,
    offline: bool,
    json: bool,
    apply: bool,
    start: bool,
    quiet: bool,
    allow_downgrade: bool,
) -> Result<Option<GenerationId>, UpdateRunFailure> {
    if !read_only {
        fs::create_dir_all(root).map_err(|source| UpdateError::Io {
            path: root.to_path_buf(),
            source,
        })?;
    }
    let store = if read_only {
        GenerationStore::open_existing(root)?
    } else {
        GenerationStore::new(root)?
    };
    let state = state_store(root);
    // Take the exclusive maintenance guard before reading the preview flag. A concurrent
    // `preview install`/`leave` commits under this lock; reading first could let a timer check load
    // and persist a channel floor while a preview is active.
    let guard = if read_only {
        None
    } else {
        Some(acquire_maintenance_exclusive(&store)?)
    };
    let persisted = state.read()?;
    enforce_min_controller(&persisted)?;
    if channel.is_none()
        && let Some(confirmed) = &persisted.confirmed
        && let zerodeck_updater::Selection::Pinned(identity) = &confirmed.selection
    {
        if check_only {
            if json {
                print_update_check_report(&UpdateCheckReport::Pinned {
                    pinned: identity.version.to_string(),
                    build_id: identity.build_id.clone(),
                    available: None,
                })?;
            } else if !quiet {
                println!(
                    "zerodeckctl: pinned to {} ({}); upgrades do not move a pinned selection",
                    identity.version, identity.build_id
                );
            }
            return Ok(None);
        }
        return Err(UpdateError::PinnedSelection.into());
    }
    let channel = resolve_channel(channel, &persisted)?;
    if let Some(preview) = &persisted.preview {
        if check_only {
            // A timer check may report the last verified channel candidate, but it must not fetch
            // metadata, move a sequence floor or supersede the preview authorization.
            let candidate =
                Catalog::open_offline(root).and_then(|catalog| catalog.persisted_authorization());
            match candidate {
                Ok(Some(release)) => {
                    if json {
                        print_update_check_report(&UpdateCheckReport::Preview {
                            preview: preview_json(preview),
                            available: Some(ReleaseSummaryJson::from_release(&release)),
                        })?;
                    } else if !quiet {
                        print_release("available (preview active)", &release);
                    }
                }
                Ok(None) => {
                    if json {
                        print_update_check_report(&UpdateCheckReport::Preview {
                            preview: preview_json(preview),
                            available: None,
                        })?;
                    } else if !quiet {
                        println!(
                            "zerodeckctl: a development preview is active; no channel candidate"
                        );
                    }
                }
                Err(error) => {
                    if json {
                        print_update_check_report(&UpdateCheckReport::error(
                            None,
                            Some(preview_json(preview)),
                            error.to_string(),
                        ))?;
                    }
                    // Surface the failure in both text and JSON modes with the same non-zero exit.
                    return Err(UpdateRunFailure {
                        error,
                        json_reported: json,
                    });
                }
            }
            return Ok(None);
        }
        return Err(UpdateError::PreviewActive.into());
    }
    if offline {
        if !check_only {
            return Err(
                UpdateError::InstallRejected("--offline requires --check-only".to_owned()).into(),
            );
        }
        match Catalog::open_offline(root).and_then(|catalog| catalog.persisted_authorization()) {
            Ok(Some(release)) => {
                if json {
                    print_update_check_report(&UpdateCheckReport::Available {
                        channel: channel.as_str(),
                        available: ReleaseSummaryJson::from_release(&release),
                    })?;
                } else if !quiet {
                    print_release("available (offline)", &release);
                }
            }
            Ok(None) => {
                if json {
                    print_update_check_report(&UpdateCheckReport::Unavailable {
                        channel: channel.as_str(),
                        available: None,
                    })?;
                } else if !quiet {
                    println!(
                        "zerodeckctl: no persisted channel authorization; run an online check"
                    );
                }
            }
            Err(error) => {
                if json {
                    print_update_check_report(&UpdateCheckReport::error(
                        Some(channel.as_str()),
                        None,
                        error.to_string(),
                    ))?;
                }
                // Surface the failure in both text and JSON modes with the same non-zero exit.
                return Err(UpdateRunFailure {
                    error,
                    json_reported: json,
                });
            }
        }
        return Ok(None);
    }
    // A previous run killed mid-download (SIGINT, OOM, power loss) leaves its staging tree behind;
    // every update holds this lock, so nothing else can be staging right now.
    if !read_only {
        store.sweep()?;
    }

    let installed = installed_release(&store);
    let metadata_url = environment_url("ZERODECK_UPDATE_METADATA_URL")?;
    let targets_url = environment_url("ZERODECK_UPDATE_TARGETS_URL")?;
    let trusted_root_path = update_setting("ZERODECK_UPDATE_TRUSTED_ROOT")?;
    let trusted_root = fs::read(&trusted_root_path).map_err(|source| UpdateError::Io {
        path: PathBuf::from(&trusted_root_path),
        source,
    })?;

    let catalog = if read_only {
        Catalog::load_read_only(root, metadata_url, targets_url, &trusted_root, channel).await?
    } else {
        Catalog::load(root, metadata_url, targets_url, &trusted_root, channel).await?
    };
    let mut policy = SelectionPolicy::new(crate_version())
        .with_channel(channel)
        .with_prereleases(matches!(channel, Channel::Beta | Channel::Testing))
        .with_downgrade(allow_downgrade);
    if let Some((version, generation)) = installed {
        policy = policy.with_installed(version, generation);
    }
    policy = policy.with_quarantined(persisted.quarantined.clone());

    // `--check-only` must not supersede the authorization of the release already staged.
    if check_only {
        let candidate = catalog.preview_candidate(&policy)?;
        // Persist the public outcome so the panel can report the last check without the network.
        // A local write problem must not turn a successful verification into a failed command.
        if !read_only {
            record_selection_best_effort(
                root,
                channel,
                candidate.as_ref(),
                catalog.verified_at(),
                catalog.expires_at(),
            );
            // A check-only run does not write durable state, so refresh the public sidecar here.
            zerodeck_updater::public_status::write_best_effort(state.path(), &persisted);
        }
        if json {
            match &candidate {
                Some(release) => print_update_check_report(&UpdateCheckReport::Available {
                    channel: channel.as_str(),
                    available: ReleaseSummaryJson::from_release(release),
                })?,
                None => print_update_check_report(&UpdateCheckReport::Unavailable {
                    channel: channel.as_str(),
                    available: None,
                })?,
            }
        } else if !quiet {
            match candidate {
                Some(release) => print_release("available", &release),
                None => print_no_update_message(&catalog, &policy, channel),
            }
        }
        return Ok(None);
    }

    let Some(release) = catalog.candidate(&policy)? else {
        if !quiet {
            print_no_update_message(&catalog, &policy, channel);
        }
        return Ok(None);
    };

    let digest = stage_release(&release, &store).await?;
    store.verify_generation(&digest)?;
    if !quiet {
        println!(
            "zerodeckctl: staged {digest} ({} {})",
            release.version,
            channel_name(release.channel)
        );
    }
    drop(guard);
    if apply {
        activate_staged_release(root, channel, &digest, start, false, None, None).await?;
    }
    Ok(Some(digest))
}

/// Activates the generation this command just staged.
///
/// The apply request is validated again under the maintenance lock by the updater. This check makes
/// the composition safe against a concurrent update that staged a different candidate between the
/// staging step and the request: the command refuses instead of activating an unexpected generation.
async fn activate_staged_release(
    root: &Path,
    channel: Channel,
    expected: &GenerationId,
    start: bool,
    allow_downgrade: bool,
    expected_source: Option<&GenerationId>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let (store, state, service) = open_runtime(root)?;
    // Every explicit activation carries the plan's source binding and operation id into the
    // transaction, including a Stable upgrade. The automatic `upgrade` entry point keeps its own
    // non-downgrading path.
    let outcome = enqueue_upgrade_with_channel_policy(
        &store,
        &state,
        &service,
        start,
        channel,
        allow_downgrade,
        expected_source.cloned(),
        operation_id,
    )
    .await?;
    match outcome {
        UpgradeOutcome::RequiresStart { candidate } => {
            println!(
                "zerodeckctl: candidate {candidate} is staged but the managed service is stopped; \
                 start it and rerun `update --apply` (or use `upgrade --start`)"
            );
            Err(UpdateError::StartRequired)
        }
        UpgradeOutcome::Requested { request } => {
            ensure_request_matches_or_discard(&state, &request, expected)?;
            start_apply_and_report(&state, expected).await
        }
    }
}

fn ensure_request_matches_or_discard(
    state: &StateStore,
    request: &zerodeck_updater::ApplyRequest,
    expected: &GenerationId,
) -> Result<(), UpdateError> {
    if let Err(error) = ensure_request_matches(request, expected) {
        // The request was written by this call; do not leave another candidate in the slot for the
        // next apply to consume.
        ApplyRequestStore::for_state(state).remove()?;
        return Err(error);
    }
    Ok(())
}

fn ensure_request_matches(
    request: &zerodeck_updater::ApplyRequest,
    expected: &GenerationId,
) -> Result<(), UpdateError> {
    if &request.generation == expected {
        Ok(())
    } else {
        Err(UpdateError::ActivationFailed(format!(
            "another update staged {} while this command staged {expected}; rerun `update --apply`",
            request.generation
        )))
    }
}

fn resolve_channel(
    requested: Option<&str>,
    state: &zerodeck_updater::UpdateState,
) -> Result<Channel, UpdateError> {
    if let Some(value) = requested {
        return Channel::parse(value).ok_or_else(|| UpdateError::InvalidChannel(value.to_owned()));
    }
    Ok(state
        .confirmed
        .as_ref()
        .and_then(|confirmed| match confirmed.selection {
            zerodeck_updater::Selection::Follow(channel) => Some(channel),
            _ => None,
        })
        .unwrap_or(Channel::Stable))
}

async fn run_upgrade(root: &Path, start: bool, channel: Option<&str>) -> Result<(), UpdateError> {
    let (store, state, service) = open_runtime(root)?;
    let persisted = state.read()?;
    if channel.is_none()
        && persisted.confirmed.as_ref().is_some_and(|confirmed| {
            matches!(confirmed.selection, zerodeck_updater::Selection::Pinned(_))
        })
    {
        return Err(UpdateError::PinnedSelection);
    }
    let channel = resolve_channel(channel, &persisted)?;
    let outcome = if channel == Channel::Stable {
        enqueue_upgrade(&store, &state, &service, start).await?
    } else {
        enqueue_upgrade_with_channel(&store, &state, &service, start, channel).await?
    };
    match outcome {
        UpgradeOutcome::RequiresStart { candidate } => {
            println!(
                "zerodeckctl: candidate {candidate} is staged but the managed service is stopped; \
                 rerun with `--start` to activate it"
            );
            Err(UpdateError::StartRequired)
        }
        UpgradeOutcome::Requested { request } => {
            start_apply_and_report(&state, &request.generation).await
        }
    }
}

async fn run_switch(
    root: &Path,
    target: &str,
    start: bool,
    full: bool,
    expected_preview_descriptor: Option<&str>,
    expected_baseline_generation: Option<&str>,
) -> Result<(), UpdateError> {
    match target {
        "back" => return run_switch_back(root, start).await,
        "stable" | "beta" => {
            let channel = Channel::parse(target)
                .ok_or_else(|| UpdateError::InvalidChannel(target.to_owned()))?;
            run_switch_channel_expected(root, channel, None, true, None, None, true).await
        }
        _ if target.starts_with('v') => run_switch_exact(root, target).await,
        _ if target.starts_with("pr ") => {
            let pr = target
                .trim_start_matches("pr ")
                .trim()
                .parse::<u64>()
                .map_err(|_| {
                    UpdateError::PreviewRejected("pr target must be a number".to_owned())
                })?;
            let baseline = expected_baseline_generation
                .map(GenerationId::new)
                .transpose()?;
            run_switch_preview_expected(
                root,
                pr,
                start,
                full,
                None,
                None,
                None,
                expected_preview_descriptor,
                baseline.as_ref(),
            )
            .await
        }
        _ => Err(UpdateError::InvalidChannel(target.to_owned())),
    }
}

async fn run_switch_exact(root: &Path, tag: &str) -> Result<(), UpdateError> {
    run_switch_exact_expected(root, tag, None, None, None).await
}

async fn run_switch_exact_expected(
    root: &Path,
    tag: &str,
    expected: Option<&zerodeck_protocol::PlannedTarget>,
    expected_source: Option<&GenerationId>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    if let Some(expected) = expected_source {
        let current = GenerationStore::open_existing(root)?.current_reference()?;
        if current.as_ref() != Some(expected) {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
    }
    if state_store(root)
        .read_optional()?
        .is_some_and(|state| state.preview.is_some())
    {
        return Err(UpdateError::PreviewActive);
    }
    let target = if tag.starts_with('v') {
        tag.to_owned()
    } else {
        format!("v{tag}")
    };
    let metadata = environment_url("ZERODECK_UPDATE_METADATA_URL")?;
    let targets = environment_url("ZERODECK_UPDATE_TARGETS_URL")?;
    let trusted_root_path = update_setting("ZERODECK_UPDATE_TRUSTED_ROOT")?;
    let keys = PathBuf::from(trusted_root_path);
    let work = std::env::temp_dir().join(format!("zerodeck-exact-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&work).map_err(|source| UpdateError::Io {
        path: work.clone(),
        source,
    })?;
    let result = run_switch_exact_inner(
        root,
        &target,
        metadata,
        targets,
        &keys,
        &work,
        expected,
        expected_source,
        operation_id,
    )
    .await;
    let _ = fs::remove_dir_all(&work);
    result
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
async fn run_switch_exact_inner(
    root: &Path,
    tag: &str,
    metadata: Url,
    targets: Url,
    keys: &Path,
    work: &Path,
    expected: Option<&zerodeck_protocol::PlannedTarget>,
    expected_source: Option<&GenerationId>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let metadata = ensure_directory_url(metadata);
    let targets = ensure_directory_url(targets);
    let base = metadata
        .join("releases/")
        .map_err(|error| UpdateError::InvalidBaseUrl {
            url: metadata.to_string(),
            reason: error.to_string(),
        })?;
    let release_base =
        base.join(&format!("{tag}/"))
            .map_err(|error| UpdateError::InvalidBaseUrl {
                url: base.to_string(),
                reason: error.to_string(),
            })?;
    let descriptor_path = work.join("install-release.json");
    let signature_path = work.join("install-release.json.sig");
    download_file(
        release_base
            .join("install-release.json")
            .map_err(|error| UpdateError::InvalidBaseUrl {
                url: release_base.to_string(),
                reason: error.to_string(),
            })?
            .as_str(),
        &descriptor_path,
        1024 * 1024,
    )
    .await?;
    download_file(
        release_base
            .join("install-release.json.sig")
            .map_err(|error| UpdateError::InvalidBaseUrl {
                url: release_base.to_string(),
                reason: error.to_string(),
            })?
            .as_str(),
        &signature_path,
        64 * 1024,
    )
    .await?;
    let descriptor = verify_exact_descriptor_files(
        &descriptor_path,
        &signature_path,
        keys,
        tag,
        unix_now(),
        None,
    )?;
    let installed = installed_release(&GenerationStore::new(root)?).map(|(version, _)| version);
    let free = free_disk_bytes(root)?;
    let plan = plan_exact_install(
        &descriptor,
        installed.as_ref(),
        free,
        unix_now(),
        None,
        true,
    )?;
    if let Some(expected) = expected
        && (expected.version.trim_start_matches('v') != plan.version.to_string()
            || expected.digest.as_deref() != Some(plan.managed.digest.as_str())
            || expected
                .host_digest
                .as_deref()
                .is_some_and(|digest| digest != plan.manual.digest))
    {
        return Err(UpdateError::InvalidApplyRequest(
            "the signed exact release changed after the plan was created".to_owned(),
        ));
    }
    let manual = work.join(&plan.manual.name);
    let managed = work.join(&plan.managed.name);
    let asset_base =
        targets
            .join(&format!("{tag}/"))
            .map_err(|error| UpdateError::InvalidBaseUrl {
                url: targets.to_string(),
                reason: error.to_string(),
            })?;
    download_file(
        asset_base
            .join(&plan.manual.name)
            .map_err(|error| UpdateError::InvalidBaseUrl {
                url: asset_base.to_string(),
                reason: error.to_string(),
            })?
            .as_str(),
        &manual,
        plan.manual.size,
    )
    .await?;
    download_file(
        asset_base
            .join(&plan.managed.name)
            .map_err(|error| UpdateError::InvalidBaseUrl {
                url: asset_base.to_string(),
                reason: error.to_string(),
            })?
            .as_str(),
        &managed,
        plan.managed.size,
    )
    .await?;
    if let Some(expected) = expected_source {
        let current = GenerationStore::open_existing(root)?.current_reference()?;
        if current.as_ref() != Some(expected) {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
    }
    let identity =
        zerodeck_updater::ReleaseIdentity::new(plan.version.clone(), plan.build_id.clone());
    let tag = plan.tag.clone();
    let _outcome = install_host_with(
        &HostInstallOptions {
            package: manual,
            package_sha256: plan.manual.digest.clone(),
            generation: managed,
            generation_sha256: plan.managed.digest.clone(),
            root: root.to_path_buf(),
            controller_root: std::env::var("ZERODECK_CONTROLLER_ROOT")
                .map_or_else(|_| root.to_path_buf(), PathBuf::from),
            systemd_dir: std::env::var("ZERODECK_SYSTEMD_DIR")
                .map_or_else(|_| PathBuf::from("/etc/systemd/system"), PathBuf::from),
            config_dir: std::env::var("ZERODECK_CONFIG_DIR")
                .map_or_else(|_| PathBuf::from("/etc/zerodeck"), PathBuf::from),
            keep_list_dir: std::env::var("ZERODECK_KEEP_LIST_DIR").map_or_else(
                |_| PathBuf::from("/etc/atomic-update.conf.d"),
                PathBuf::from,
            ),
            data_dir: std::env::var("ZERODECK_DATA_DIR")
                .map_or_else(|_| PathBuf::from("/home/deck/homebrew"), PathBuf::from),
            ready_url: std::env::var("ZERODECK_READY_URL")
                .unwrap_or_else(|_| DEFAULT_READY_URL.to_owned()),
            systemctl: std::env::var("ZERODECK_SYSTEMCTL")
                .map_or_else(|_| PathBuf::from("systemctl"), PathBuf::from),
            start: true,
            convert: true,
            check: false,
            expected_version: Some(plan.version.to_string()),
            expected_build_id: Some(plan.build_id.clone()),
            expected_generation: expected_source.cloned(),
        },
        move |state| {
            let pending = state.pending.as_mut().ok_or_else(|| {
                UpdateError::InstallRejected(
                    "the exact install did not leave a pending transaction".to_owned(),
                )
            })?;
            if let Some(operation_id) = operation_id {
                pending.id = operation_id;
            }
            pending.selection = zerodeck_updater::Selection::Pinned(identity);
            pending.data_schema = zerodeck_updater::CURRENT_DATA_SCHEMA;
            state.last_result = Some(format!("pinned exact release {tag}"));
            state.last_error = None;
            Ok(())
        },
    )?;
    println!(
        "zerodeckctl: installed and pinned exact release {} ({})",
        plan.tag, plan.version
    );
    Ok(())
}

fn ensure_directory_url(mut url: Url) -> Url {
    if !url.path().ends_with('/') {
        let mut path = url.path().to_owned();
        path.push('/');
        url.set_path(&path);
    }
    url
}

fn free_disk_bytes(path: &Path) -> Result<u64, UpdateError> {
    let stat = rustix::fs::statvfs(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::from(source),
    })?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

async fn fetch_preview_entry(
    root: &Path,
    pr: u64,
    now: u64,
) -> Result<zerodeck_protocol::PreviewIndexEntry, UpdateError> {
    let keys = preview_keys_path();
    let index_url = zerodeck_updater::PreviewEnvironment::index_url();
    let document = download_url(&index_url, 1024 * 1024).await?;
    let signature = download_url(&format!("{index_url}.sig"), 64 * 1024).await?;
    let keys_document = fs::read(&keys).map_err(|source| UpdateError::Io {
        path: keys.clone(),
        source,
    })?;
    let trust_store = TrustStateStore::new(root.join("state/trust.json"));
    let mut trust = trust_store.read()?;
    let preview_root = digest_bytes(&keys_document);
    if let Some(accepted) = &trust.preview_root
        && accepted != &preview_root
    {
        return Err(UpdateError::PreviewRejected(
            "the pinned preview keyring changed; rotate it explicitly before switching previews"
                .to_owned(),
        ));
    }
    let index = verify_preview_index(
        &document,
        &signature,
        &keys_document,
        trust.preview_sequence,
        now,
    )?;
    // The local trust state is authoritative for revocations: a freshly signed index may be
    // older than a revocation this host already observed.
    for revocation in &trust.preview_revocations {
        if !index.revocations.contains(revocation) {
            return Err(UpdateError::PreviewRejected(format!(
                "the signed preview index dropped the known revocation {revocation}"
            )));
        }
    }
    for revocation in &index.revocations {
        if !trust.preview_revocations.contains(revocation) {
            trust.preview_revocations.push(revocation.clone());
        }
    }
    trust.preview_sequence = trust.preview_sequence.max(index.sequence);
    trust.preview_root = Some(preview_root);
    trust.trusted_time = Some(trust.trusted_time.map_or(now, |floor| floor.max(now)));
    trust_store.write(&trust)?;
    let entry = select_preview(&index, pr, now).cloned().ok_or_else(|| {
        UpdateError::PreviewRejected(format!("PR #{pr} has no published preview"))
    })?;
    if trust
        .preview_revocations
        .iter()
        .any(|revocation| revocation == &format!("{}/{}", entry.pr, entry.digest))
    {
        return Err(UpdateError::PreviewRejected(format!(
            "preview PR #{} ({}) is revoked",
            entry.pr, entry.digest
        )));
    }
    Ok(entry)
}

async fn fetch_preview_target(
    root: &Path,
    pr: u64,
    full: bool,
    now: u64,
) -> Result<zerodeck_protocol::PlannedTarget, UpdateError> {
    let entry = fetch_preview_entry(root, pr, now).await?;
    let mut host_digest = None;
    if full || entry.scope == zerodeck_protocol::PreviewScope::Full {
        let keys = preview_keys_path();
        let target_base = zerodeck_updater::PreviewEnvironment::targets_url();
        let base = format!("{}/{}/", target_base.trim_end_matches('/'), entry.tag);
        let work = std::env::temp_dir().join(format!("zerodeck-preview-plan-{}", Uuid::new_v4()));
        fs::create_dir_all(&work).map_err(|source| UpdateError::Io {
            path: work.clone(),
            source,
        })?;
        let descriptor_path = work.join(&entry.descriptor);
        let signature_path = work.join(&entry.descriptor_signature);
        let result: Result<(), UpdateError> = async {
            download_file(
                &format!("{base}{}", entry.descriptor),
                &descriptor_path,
                1024 * 1024,
            )
            .await?;
            download_file(
                &format!("{base}{}", entry.descriptor_signature),
                &signature_path,
                64 * 1024,
            )
            .await?;
            let descriptor = verify_preview_files(&descriptor_path, &signature_path, &keys, now)?;
            if descriptor.pr != entry.pr
                || descriptor.tested_sha != entry.tested_sha
                || descriptor.digest != entry.digest
                || descriptor.size != entry.size
                || descriptor.scope != entry.scope
            {
                return Err(UpdateError::PreviewRejected(
                    "signed index entry disagrees with the descriptor".to_owned(),
                ));
            }
            let assets = descriptor.assets.as_ref().ok_or_else(|| {
                UpdateError::PreviewRejected("full preview has no host asset set".to_owned())
            })?;
            host_digest = Some(assets.manual.digest.clone());
            Ok(())
        }
        .await;
        let _ = fs::remove_dir_all(&work);
        result?;
    }
    Ok(zerodeck_protocol::PlannedTarget {
        version: entry.tag,
        channel: None,
        digest: Some(entry.digest),
        host_digest,
        preview: Some(zerodeck_protocol::PreviewIdentity {
            pr: entry.pr,
            commit: entry.tested_sha,
            scope: entry.scope,
        }),
    })
}

fn check_preview_digest(descriptor_path: &Path, expected: Option<&str>) -> Result<(), UpdateError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let bytes = fs::read(descriptor_path).map_err(|source| UpdateError::Io {
        path: descriptor_path.to_owned(),
        source,
    })?;
    if digest_bytes(&bytes) != expected {
        return Err(UpdateError::PreviewRejected(
            "preview descriptor changed after confirmation".into(),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_switch_preview_expected(
    root: &Path,
    pr: u64,
    start: bool,
    full: bool,
    expected: Option<&zerodeck_protocol::PlannedTarget>,
    expected_source: Option<&GenerationId>,
    operation_id: Option<Uuid>,
    expected_descriptor: Option<&str>,
    expected_baseline: Option<&GenerationId>,
) -> Result<(), UpdateError> {
    let now = unix_now();
    let keys = preview_keys_path();
    let entry = fetch_preview_entry(root, pr, now).await?;
    if let Some(expected) = expected {
        let identity = expected.preview.as_ref().ok_or_else(|| {
            UpdateError::InvalidApplyRequest("the plan has no preview identity".to_owned())
        })?;
        if identity.pr != entry.pr
            || identity.commit != entry.tested_sha
            || expected.digest.as_deref() != Some(entry.digest.as_str())
            || (full && entry.scope != zerodeck_protocol::PreviewScope::Full)
        {
            return Err(UpdateError::InvalidApplyRequest(
                "the signed preview changed after the plan was created".to_owned(),
            ));
        }
    }
    let work = std::env::temp_dir().join(format!("zerodeck-preview-{pr}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&work).map_err(|source| UpdateError::Io {
        path: work.clone(),
        source,
    })?;
    let result = switch_preview_inner(
        root,
        &entry,
        &keys,
        &work,
        start,
        full,
        now,
        expected,
        expected_source,
        operation_id,
        expected_descriptor,
        expected_baseline,
    )
    .await;
    let _ = fs::remove_dir_all(&work);
    result
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one preview transaction needs the signed entry, keys, work dir, scope and expected target"
)]
async fn switch_preview_inner(
    root: &Path,
    entry: &zerodeck_protocol::PreviewIndexEntry,
    keys: &Path,
    work: &Path,
    start: bool,
    full: bool,
    now: u64,
    expected: Option<&zerodeck_protocol::PlannedTarget>,
    expected_source: Option<&GenerationId>,
    operation_id: Option<Uuid>,
    expected_descriptor: Option<&str>,
    expected_baseline: Option<&GenerationId>,
) -> Result<(), UpdateError> {
    if let Some(expected) = expected_source {
        let current = GenerationStore::open_existing(root)?.current_reference()?;
        if current.as_ref() != Some(expected) {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
    }
    if let Some(expected) = expected_baseline {
        let current = GenerationStore::open_existing(root)?.current_reference()?;
        if current.as_ref() != Some(expected) {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
    }
    let target_base = zerodeck_updater::PreviewEnvironment::targets_url();
    let base = format!("{}/{}/", target_base.trim_end_matches('/'), entry.tag);
    let descriptor_path = work.join(&entry.descriptor);
    let signature_path = work.join(&entry.descriptor_signature);
    download_file(
        &format!("{base}{}", entry.descriptor),
        &descriptor_path,
        1024 * 1024,
    )
    .await?;
    download_file(
        &format!("{base}{}", entry.descriptor_signature),
        &signature_path,
        64 * 1024,
    )
    .await?;
    let descriptor = verify_preview_files(&descriptor_path, &signature_path, keys, now)?;
    check_preview_digest(&descriptor_path, expected_descriptor)?;
    if descriptor.pr != entry.pr
        || descriptor.tested_sha != entry.tested_sha
        || descriptor.digest != entry.digest
        || descriptor.size != entry.size
        || descriptor.scope != entry.scope
    {
        return Err(UpdateError::PreviewRejected(
            "signed index entry disagrees with the descriptor".to_owned(),
        ));
    }
    if let Some(expected) = expected
        && expected.host_digest.as_deref().is_some_and(|digest| {
            descriptor
                .assets
                .as_ref()
                .is_none_or(|assets| assets.manual.digest != digest)
        })
    {
        return Err(UpdateError::InvalidApplyRequest(
            "the preview host archive changed after the plan was created".to_owned(),
        ));
    }
    let managed = work.join(&entry.managed);
    download_file(
        &format!("{base}{}", entry.managed),
        &managed,
        descriptor.size,
    )
    .await?;
    let _ = verify_preview_archive(&managed, &descriptor)?;
    let require_full = full || zerodeck_updater::PreviewEnvironment::require_full();
    if require_full && descriptor.scope != PreviewScope::Full {
        return Err(UpdateError::PreviewRejected(
            "this preview is managed-only but --full was requested".to_owned(),
        ));
    }
    // Identity binding above proves this is the descriptor the caller approved. Re-read the
    // signed index and revalidate expiry/revocations immediately before mutating so approval and
    // current authorization remain separate, necessary guarantees.
    let revalidated_at = unix_now();
    let latest = fetch_preview_entry(root, entry.pr, revalidated_at).await?;
    if latest.pr != entry.pr
        || latest.tag != entry.tag
        || latest.tested_sha != entry.tested_sha
        || latest.digest != entry.digest
        || latest.size != entry.size
        || latest.scope != entry.scope
        || latest.release_id != entry.release_id
    {
        return Err(UpdateError::PreviewRejected(
            "preview authorization changed before activation".to_owned(),
        ));
    }
    descriptor.validate(revalidated_at)?;
    if descriptor.scope == PreviewScope::Managed {
        run_preview_install(
            root,
            &descriptor_path,
            &signature_path,
            keys,
            &managed,
            false,
            true,
            true,
            start,
            expected_source,
            expected_baseline,
            operation_id,
        )
        .await?;
        mark_preview_selection(root, &descriptor)?;
        return Ok(());
    }
    full_preview_install(
        root,
        entry,
        &descriptor,
        keys,
        work,
        &base,
        &managed,
        start,
        now,
        expected_source,
        expected_baseline,
        operation_id,
    )
    .await
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
async fn full_preview_install(
    root: &Path,
    entry: &zerodeck_protocol::PreviewIndexEntry,
    descriptor: &PreviewDescriptor,
    keys: &Path,
    work: &Path,
    base: &str,
    managed: &Path,
    start: bool,
    now: u64,
    expected_source: Option<&GenerationId>,
    expected_baseline: Option<&GenerationId>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let assets = descriptor
        .assets
        .as_ref()
        .ok_or_else(|| UpdateError::PreviewRejected("full preview has no assets".to_owned()))?;
    let manual = work.join(&assets.manual.name);
    let installer = work.join(&assets.installer.name);
    let recover = work.join(&assets.recover.name);
    download_file(
        &format!("{base}{}", assets.manual.name),
        &manual,
        assets.manual.size,
    )
    .await?;
    download_file(
        &format!("{base}{}", assets.installer.name),
        &installer,
        assets.installer.size,
    )
    .await?;
    download_file(
        &format!("{base}{}", assets.recover.name),
        &recover,
        assets.recover.size,
    )
    .await?;
    for (path, asset) in [
        (&manual, &assets.manual),
        (&installer, &assets.installer),
        (&recover, &assets.recover),
    ] {
        verify_asset(path, asset)?;
    }
    let _ = keys;
    let expected_generation = expected_baseline.or(expected_source);
    if let Some(expected) = expected_generation {
        let store = GenerationStore::new(root)?;
        let _guard = acquire_maintenance_exclusive(&store)?;
        let current = store.current_reference()?;
        if current.as_ref() != Some(expected) {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
    }
    let state = state_store(root);
    let persisted = state.read()?;
    if persisted.pending.is_some() {
        return Err(UpdateError::DuplicateTransaction);
    }
    if persisted.preview.is_some() && !zerodeck_updater::PreviewEnvironment::replace() {
        return Err(UpdateError::PreviewRejected(
            "a preview is already active; rerun with --replace".to_owned(),
        ));
    }
    let current = GenerationStore::new(root)?.current_reference()?;
    let existing_preview = persisted.preview.as_ref();
    let anchor = existing_preview
        .and_then(|session| session.anchor.clone())
        .or_else(|| {
            let current = current.clone()?;
            let confirmed = persisted
                .confirmed
                .as_ref()
                .filter(|confirmed| confirmed.generation == current);
            Some(zerodeck_updater::ConfirmedGeneration {
                generation: current,
                selection: confirmed.map_or(zerodeck_updater::Selection::Unknown, |confirmed| {
                    confirmed.selection.clone()
                }),
                data_schema: confirmed.map_or(zerodeck_updater::CURRENT_DATA_SCHEMA, |confirmed| {
                    confirmed.data_schema
                }),
            })
        })
        .or_else(|| persisted.confirmed.clone());
    let anchor_schema = anchor
        .as_ref()
        .map_or(zerodeck_updater::CURRENT_DATA_SCHEMA, |anchor| {
            anchor.data_schema
        });
    let anchor_host = existing_preview
        .and_then(|session| session.anchor_host.clone())
        .or_else(|| persisted.host.clone());
    let anchor_host_backup = persisted
        .preview
        .as_ref()
        .and_then(|session| session.anchor_host_backup.clone());
    let previous_preview = persisted
        .preview
        .as_ref()
        .map(|session| session.digest.clone());
    let backup = match anchor_host_backup {
        Some(path) => path,
        None => backup_preview_host(root)?,
    };
    let controller_root = std::env::var("ZERODECK_CONTROLLER_ROOT")
        .map_or_else(|_| root.to_path_buf(), PathBuf::from);
    let systemd_dir = std::env::var("ZERODECK_SYSTEMD_DIR")
        .map_or_else(|_| PathBuf::from("/etc/systemd/system"), PathBuf::from);
    let config_dir = std::env::var("ZERODECK_CONFIG_DIR")
        .map_or_else(|_| PathBuf::from("/etc/zerodeck"), PathBuf::from);
    let keep_list_dir = std::env::var("ZERODECK_KEEP_LIST_DIR").map_or_else(
        |_| PathBuf::from("/etc/atomic-update.conf.d"),
        PathBuf::from,
    );
    let data_dir = std::env::var("ZERODECK_DATA_DIR")
        .map_or_else(|_| PathBuf::from("/home/deck/homebrew"), PathBuf::from);
    let ready_url =
        std::env::var("ZERODECK_READY_URL").unwrap_or_else(|_| "http://127.0.0.1:1337".to_owned());
    let systemctl = std::env::var("ZERODECK_SYSTEMCTL")
        .map_or_else(|_| PathBuf::from("systemctl"), PathBuf::from);
    let identity = zerodeck_updater::ReleaseIdentity::new(
        Version::parse(&descriptor.version)
            .map_err(|error| UpdateError::PreviewRejected(format!("preview version: {error}")))?,
        descriptor.build_id.clone(),
    );
    let mut session = descriptor.session(anchor, anchor_host, previous_preview, now);
    session.anchor_host_backup = Some(backup.clone());
    let pr = entry.pr;
    let tag = entry.tag.clone();
    let version = descriptor.version.clone();
    let build_id = descriptor.build_id.clone();
    let had_backup = persisted
        .preview
        .as_ref()
        .is_some_and(|session| session.anchor_host_backup.is_some());
    let outcome = install_host_with(
        &HostInstallOptions {
            package: manual,
            package_sha256: assets.manual.digest.clone(),
            generation: managed.to_path_buf(),
            generation_sha256: assets.managed.digest.clone(),
            root: root.to_path_buf(),
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            start,
            convert: true,
            check: false,
            expected_version: Some(descriptor.version.clone()),
            expected_build_id: Some(descriptor.build_id.clone()),
            expected_generation: expected_generation.cloned(),
        },
        move |state| {
            let pending = state.pending.as_mut().ok_or_else(|| {
                UpdateError::PreviewRejected(
                    "the host transaction did not leave a pending runtime transaction".to_owned(),
                )
            })?;
            if let Some(operation_id) = operation_id {
                pending.id = operation_id;
            }
            pending.selection = zerodeck_updater::Selection::Pinned(identity);
            pending.data_schema = anchor_schema;
            pending.preview = Some(session);
            state.last_result = Some(format!("entered full preview PR #{pr} ({tag})"));
            state.last_error = None;
            Ok(())
        },
    );
    if outcome.is_err() && !had_backup {
        // A failure after the journal commit can still leave a confirmed preview. Never delete the
        // anchor backup that committed state references.
        let committed = state.read().is_ok_and(|state| {
            state.preview.as_ref().is_some_and(|session| {
                session.digest
                    == GenerationId::new(assets.managed.digest.clone()).expect("valid digest")
            })
        });
        if !committed {
            let _ = fs::remove_dir_all(&backup);
        }
    }
    let outcome = outcome?;
    let _ = current;
    println!(
        "entered full preview PR #{pr} ({version} {build_id}); `zerodeck switch back` restores the anchor host and generation"
    );
    let _ = outcome;
    Ok(())
}

fn mark_preview_selection(root: &Path, descriptor: &PreviewDescriptor) -> Result<(), UpdateError> {
    let state = state_store(root);
    let mut persisted = state.read()?;
    let Some(generation) = persisted.confirmed_generation().cloned() else {
        return Ok(());
    };
    let identity = zerodeck_updater::ReleaseIdentity::new(
        Version::parse(&descriptor.version)
            .map_err(|error| UpdateError::PreviewRejected(format!("preview version: {error}")))?,
        descriptor.build_id.clone(),
    );
    persisted.set_confirmed(generation, zerodeck_updater::Selection::Pinned(identity), 1);
    state.write(&persisted)
}

async fn run_switch_back(root: &Path, start: bool) -> Result<(), UpdateError> {
    run_switch_back_expected(root, start, None, None, None).await
}

async fn run_switch_back_expected(
    root: &Path,
    start: bool,
    expected: Option<&str>,
    expected_anchor: Option<&str>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let (store, state, service) = open_runtime(root)?;
    let persisted = state.read()?;
    if let Some(expected) = expected {
        let actual = persisted
            .preview
            .as_ref()
            .map_or_else(
                || persisted.rollback_target.as_ref(),
                |preview| Some(&preview.digest),
            )
            .map(ToString::to_string);
        if actual.as_deref() != Some(expected) {
            return Err(UpdateError::InvalidApplyRequest(
                "the rollback source changed after the plan was created".to_owned(),
            ));
        }
    }
    if let Some(anchor) = expected_anchor {
        let actual = persisted
            .preview
            .as_ref()
            .and_then(|preview| preview.anchor.as_ref())
            .map(|anchor| anchor.generation.to_string());
        if actual.as_deref() != Some(anchor) {
            return Err(UpdateError::InvalidApplyRequest(
                "the preview return anchor changed after the plan was created".to_owned(),
            ));
        }
    }
    let Some(session) = persisted.preview.clone() else {
        return run_rollback_expected(root, expected, operation_id).await;
    };
    if session.anchor_host_backup.is_some() {
        return restore_full_preview_anchor(root, &session, start, operation_id).await;
    }
    drop((store, state, service));
    restore_preview_runtime(root, &session, start, operation_id).await
}

fn mark_preview_return_committed(
    state: &zerodeck_updater::StateStore,
    operation_id: Uuid,
) -> Result<(), UpdateError> {
    let mut persisted = state.read()?;
    persisted.last_committed_transaction = Some(operation_id);
    state.write(&persisted)
}

/// Restores a managed preview's anchor generation and selection as one locked transaction.
async fn restore_preview_runtime(
    root: &Path,
    session: &zerodeck_updater::PreviewSession,
    start: bool,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let anchor = session.anchor.clone().ok_or_else(|| {
        UpdateError::PreviewRejected("this preview has no offline anchor".to_owned())
    })?;
    let store = GenerationStore::new(root)?;
    let state = state_store(root);
    let service = managed_service()?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let persisted = state.read()?;
    if persisted.pending.is_some() {
        return Err(UpdateError::DuplicateTransaction);
    }
    if ApplyRequestStore::for_state(&state)
        .read_optional()?
        .is_some()
    {
        return Err(UpdateError::RequestPending);
    }
    if persisted
        .preview
        .as_ref()
        .is_none_or(|active| active.digest != session.digest)
    {
        return Err(UpdateError::PreviewRejected(
            "the active preview changed while it was being left".to_owned(),
        ));
    }
    let identity = store.verify_generation(&anchor.generation)?.identity();
    let transaction_id = operation_id.unwrap_or_else(uuid::Uuid::new_v4);
    let journal = RecoveryJournal::begin(
        store.root(),
        transaction_id,
        &[state.path().to_path_buf(), store.root().join("current")],
    )?;
    let was_running = service.is_active().await.unwrap_or(false);
    let should_run = was_running || start;
    let result: Result<(), UpdateError> = async {
        if should_run {
            service.begin_activation().await?;
        }
        if was_running {
            service.stop().await?;
        }
        store.switch_to(&anchor.generation)?;
        if should_run {
            if was_running {
                reload_systemd()?;
            }
            service.start().await?;
            verify_ready(&service, &identity, ACTIVATION_DEADLINE).await?;
        }
        let mut next = state.read()?;
        next.set_confirmed(
            anchor.generation.clone(),
            anchor.selection.clone(),
            anchor.data_schema,
        );
        next.preview = None;
        next.last_result = Some(format!("left preview and restored {}", anchor.generation));
        next.last_error = None;
        state.write(&next)?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => {
            let journal = journal.committing(store.root())?;
            journal.mark_committed(store.root())?;
            // Record the administrative operation only after the durable journal commit. A crash
            // before this write leaves a false-negative lease, never a false success.
            if let Some(operation_id) = operation_id
                && let Err(error) = mark_preview_return_committed(&state, operation_id)
            {
                eprintln!("zerodeckctl: could not record the committed preview return: {error}");
            }
            if let Err(error) = journal.finish(store.root()) {
                eprintln!(
                    "zerodeckctl: preview return committed; recovery cleanup pending: {error}"
                );
            }
            let next = state.read()?;
            store.gc(&next, &[])?;
            println!("left the preview and restored {}", anchor.generation);
            Ok(())
        }
        Err(error) => {
            if should_run {
                let _ = service.stop().await;
            }
            let _ = journal.restore(store.root());
            if was_running {
                let _ = reload_systemd();
                let _ = service.start().await;
            }
            Err(error)
        }
    }
}

/// Restores a full preview's anchor host, generation and selection as one journaled transaction.
#[allow(clippy::too_many_lines)]
async fn restore_full_preview_anchor(
    root: &Path,
    session: &zerodeck_updater::PreviewSession,
    start: bool,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let anchor = session.anchor.clone().ok_or_else(|| {
        UpdateError::PreviewRejected("this preview has no offline anchor".to_owned())
    })?;
    let backup = session.anchor_host_backup.clone().ok_or_else(|| {
        UpdateError::PreviewRejected("this preview has no host backup".to_owned())
    })?;
    let store = GenerationStore::new(root)?;
    let state = state_store(root);
    let service = managed_service()?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let persisted = state.read()?;
    if persisted.pending.is_some() {
        return Err(UpdateError::DuplicateTransaction);
    }
    if ApplyRequestStore::for_state(&state)
        .read_optional()?
        .is_some()
    {
        return Err(UpdateError::RequestPending);
    }
    if persisted
        .preview
        .as_ref()
        .is_none_or(|active| active.digest != session.digest)
    {
        return Err(UpdateError::PreviewRejected(
            "the active preview changed while it was being left".to_owned(),
        ));
    }
    let identity: ReleaseIdentity = store.verify_generation(&anchor.generation)?.identity();
    let paths = preview_host_paths(root);
    let transaction_id = operation_id.unwrap_or_else(uuid::Uuid::new_v4);
    let journal = RecoveryJournal::begin(store.root(), transaction_id, &paths)?;
    let was_running = service.is_active().await.unwrap_or(false);
    let should_run = was_running || start;
    let result: Result<(), UpdateError> = async {
        if should_run {
            service.begin_activation().await?;
        }
        if was_running {
            service.stop().await?;
        }
        restore_preview_host(root, &backup)?;
        store.switch_to(&anchor.generation)?;
        if should_run {
            if was_running {
                reload_systemd()?;
            }
            service.start().await?;
            verify_ready(&service, &identity, ACTIVATION_DEADLINE).await?;
        }
        let mut next = state.read()?;
        next.set_confirmed(
            anchor.generation.clone(),
            anchor.selection.clone(),
            anchor.data_schema,
        );
        if let Some(host) = session.anchor_host.clone() {
            next.host = Some(host);
        }
        next.preview = None;
        next.last_result = Some(format!("left preview and restored {}", anchor.generation));
        next.last_error = None;
        state.write(&next)?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => {
            let journal = journal.committing(store.root())?;
            journal.mark_committed(store.root())?;
            if let Some(operation_id) = operation_id
                && let Err(error) = mark_preview_return_committed(&state, operation_id)
            {
                eprintln!("zerodeckctl: could not record the committed preview return: {error}");
            }
            if let Err(error) = journal.finish(store.root()) {
                eprintln!(
                    "zerodeckctl: preview return committed; recovery cleanup pending: {error}"
                );
            }
            let next = state.read()?;
            store.gc(&next, &[])?;
            let _ = fs::remove_dir_all(&backup);
            println!("left the preview and restored {}", anchor.generation);
            Ok(())
        }
        Err(error) => {
            if should_run {
                let _ = service.stop().await;
            }
            let _ = journal.restore(store.root());
            if was_running {
                let _ = reload_systemd();
                let _ = service.start().await;
            }
            Err(error)
        }
    }
}

fn preview_host_paths(root: &Path) -> Vec<PathBuf> {
    let controller_root = std::env::var("ZERODECK_CONTROLLER_ROOT")
        .map_or_else(|_| root.to_path_buf(), PathBuf::from);
    let systemd_dir = std::env::var("ZERODECK_SYSTEMD_DIR")
        .map_or_else(|_| PathBuf::from("/etc/systemd/system"), PathBuf::from);
    let config_dir = std::env::var("ZERODECK_CONFIG_DIR")
        .map_or_else(|_| PathBuf::from("/etc/zerodeck"), PathBuf::from);
    let mut paths = vec![
        root.join("state/update.json"),
        root.join("current"),
        controller_root.join("bin/zerodeckctl"),
        controller_root.join("bin/zerodeck"),
        controller_root.join("bin/zerodeck-install"),
        controller_root.join("bin/zerodeck-recover"),
        controller_root.join("bin/zerodeck-authorize"),
        config_dir.join("trusted-root.json"),
        config_dir.join("update.env"),
        config_dir.join("preview-root.json"),
        config_dir
            .parent()
            .unwrap_or(&config_dir)
            .join("polkit-1/actions/com.zerodeck.admin.policy"),
    ];
    paths.extend(
        [
            "zerodeck.service",
            "zerodeck-apply.service",
            "zerodeck-admin.service",
            "zerodeck-recovery.service",
            "zerodeck-check.service",
            "zerodeck-check.timer",
        ]
        .iter()
        .map(|unit| systemd_dir.join(unit)),
    );
    paths
}

fn reload_systemd() -> Result<(), UpdateError> {
    let binary = std::env::var("ZERODECK_SYSTEMCTL").unwrap_or_else(|_| "systemctl".to_owned());
    let status = std::process::Command::new(&binary)
        .arg("daemon-reload")
        .status()
        .map_err(|source| UpdateError::ExternalCommand {
            program: binary.clone(),
            status: source.to_string(),
        })?;
    if !status.success() {
        return Err(UpdateError::ExternalCommand {
            program: binary,
            status: status.to_string(),
        });
    }
    Ok(())
}

fn preview_keys_path() -> PathBuf {
    zerodeck_updater::PreviewEnvironment::root()
}

async fn download_url(url: &str, limit: u64) -> Result<Vec<u8>, UpdateError> {
    let response = reqwest::get(url)
        .await
        .map_err(|source| UpdateError::Download {
            url: url.to_owned(),
            source: Box::new(source),
        })?;
    if !response.status().is_success() {
        return Err(UpdateError::DownloadStatus {
            url: url.to_owned(),
            status: response.status().as_u16(),
        });
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|source| UpdateError::Download {
            url: url.to_owned(),
            source: Box::new(source),
        })?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(UpdateError::DownloadTooLarge { limit });
    }
    Ok(bytes.to_vec())
}

async fn download_file(url: &str, path: &Path, limit: u64) -> Result<(), UpdateError> {
    let bytes = download_url(url, limit).await?;
    fs::write(path, bytes).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn verify_asset(path: &Path, asset: &zerodeck_protocol::PreviewAsset) -> Result<(), UpdateError> {
    let metadata = fs::metadata(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() != asset.size {
        return Err(UpdateError::SizeMismatch {
            url: path.display().to_string(),
            expected: asset.size,
            actual: metadata.len(),
        });
    }
    let digest = sha256_file(path)?;
    if digest != asset.digest {
        return Err(UpdateError::DigestMismatch {
            expected: zerodeck_updater::GenerationId::new(asset.digest.clone())?,
            actual: digest,
        });
    }
    Ok(())
}

fn backup_preview_host(root: &Path) -> Result<PathBuf, UpdateError> {
    let backup = root
        .join("previews")
        .join(format!("anchor-host-{}", uuid::Uuid::new_v4()));
    let controller_root = std::env::var("ZERODECK_CONTROLLER_ROOT")
        .map_or_else(|_| root.to_path_buf(), PathBuf::from);
    let systemd_dir = std::env::var("ZERODECK_SYSTEMD_DIR")
        .map_or_else(|_| PathBuf::from("/etc/systemd/system"), PathBuf::from);
    let config_dir = std::env::var("ZERODECK_CONFIG_DIR")
        .map_or_else(|_| PathBuf::from("/etc/zerodeck"), PathBuf::from);
    fs::create_dir_all(&backup).map_err(|source| UpdateError::Io {
        path: backup.clone(),
        source,
    })?;
    for path in [
        controller_root.join("bin/zerodeckctl"),
        controller_root.join("bin/zerodeck"),
        controller_root.join("bin/zerodeck-install"),
        controller_root.join("bin/zerodeck-recover"),
        config_dir.join("trusted-root.json"),
        config_dir.join("update.env"),
    ] {
        if !path.is_file() {
            return Err(UpdateError::PreviewRejected(format!(
                "cannot retain the anchor host: {} is missing",
                path.display()
            )));
        }
        let name = path.file_name().expect("file name");
        fs::copy(&path, backup.join(name)).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?;
    }
    let preview_root = config_dir.join("preview-root.json");
    if preview_root.is_file() {
        fs::copy(&preview_root, backup.join("preview-root.json")).map_err(|source| {
            UpdateError::Io {
                path: preview_root.clone(),
                source,
            }
        })?;
    }
    let units = backup.join("units");
    fs::create_dir_all(&units).map_err(|source| UpdateError::Io {
        path: units.clone(),
        source,
    })?;
    for unit in [
        "zerodeck.service",
        "zerodeck-apply.service",
        "zerodeck-admin.service",
        "zerodeck-recovery.service",
        "zerodeck-check.service",
        "zerodeck-check.timer",
    ] {
        let path = systemd_dir.join(unit);
        if !path.is_file() {
            return Err(UpdateError::PreviewRejected(format!(
                "cannot retain the anchor host: {} is missing",
                path.display()
            )));
        }
        fs::copy(&path, units.join(unit)).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?;
    }
    backup_preview_polkit(&backup, &controller_root, &config_dir)?;
    Ok(backup)
}

/// Retains the anchor's Polkit wrapper/policy and records whether each existed.
///
/// The anchor may predate Polkit; leaving a full preview must remove a wrapper/policy that the
/// preview installed instead of leaving it root-installed.
fn backup_preview_polkit(
    backup: &Path,
    controller_root: &Path,
    config_dir: &Path,
) -> Result<(), UpdateError> {
    let wrapper = controller_root.join("bin/zerodeck-authorize");
    let policy = config_dir
        .parent()
        .unwrap_or(config_dir)
        .join("polkit-1/actions/com.zerodeck.admin.policy");
    let manifest = serde_json::json!({
        "wrapper": wrapper.is_file(),
        "policy": policy.is_file(),
    });
    for (source, name) in [
        (&wrapper, "zerodeck-authorize"),
        (&policy, "com.zerodeck.admin.policy"),
    ] {
        if source.is_file() {
            fs::copy(source, backup.join(name)).map_err(|error| UpdateError::Io {
                path: source.clone(),
                source: error,
            })?;
        }
    }
    let manifest_path = backup.join("polkit.json");
    fs::write(
        &manifest_path,
        serde_json::to_vec(&manifest).map_err(UpdateError::Json)?,
    )
    .map_err(|source| UpdateError::Io {
        path: manifest_path,
        source,
    })?;
    Ok(())
}

fn restore_preview_polkit(
    backup: &Path,
    controller_root: &Path,
    config_dir: &Path,
) -> Result<(), UpdateError> {
    let manifest: serde_json::Value = fs::read(backup.join("polkit.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(serde_json::Value::Null);
    let wrapper = controller_root.join("bin/zerodeck-authorize");
    let policy = config_dir
        .parent()
        .unwrap_or(config_dir)
        .join("polkit-1/actions/com.zerodeck.admin.policy");
    for (present, source, destination) in [
        (
            manifest["wrapper"].as_bool().unwrap_or(false),
            backup.join("zerodeck-authorize"),
            wrapper,
        ),
        (
            manifest["policy"].as_bool().unwrap_or(false),
            backup.join("com.zerodeck.admin.policy"),
            policy,
        ),
    ] {
        if present && source.is_file() {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            fs::copy(&source, &destination).map_err(|source| UpdateError::Io {
                path: destination,
                source,
            })?;
        } else {
            let _ = fs::remove_file(&destination);
        }
    }
    Ok(())
}

fn restore_preview_host(root: &Path, backup: &Path) -> Result<(), UpdateError> {
    let controller_root = std::env::var("ZERODECK_CONTROLLER_ROOT")
        .map_or_else(|_| root.to_path_buf(), PathBuf::from);
    let systemd_dir = std::env::var("ZERODECK_SYSTEMD_DIR")
        .map_or_else(|_| PathBuf::from("/etc/systemd/system"), PathBuf::from);
    let config_dir = std::env::var("ZERODECK_CONFIG_DIR")
        .map_or_else(|_| PathBuf::from("/etc/zerodeck"), PathBuf::from);
    if !backup.is_dir() {
        return Err(UpdateError::PreviewRejected(
            "the full-preview anchor host backup is missing".to_owned(),
        ));
    }
    for name in [
        "zerodeckctl",
        "zerodeck",
        "zerodeck-install",
        "zerodeck-recover",
    ] {
        let source = backup.join(name);
        if source.is_file() {
            let destination = controller_root.join("bin").join(name);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            fs::copy(&source, &destination).map_err(|source| UpdateError::Io {
                path: destination,
                source,
            })?;
        }
    }
    for name in ["trusted-root.json", "update.env", "preview-root.json"] {
        let source = backup.join(name);
        if source.is_file() {
            fs::create_dir_all(&config_dir).map_err(|source| UpdateError::Io {
                path: config_dir.clone(),
                source,
            })?;
            fs::copy(&source, config_dir.join(name)).map_err(|source| UpdateError::Io {
                path: config_dir.join(name),
                source,
            })?;
        }
    }
    if let Ok(entries) = fs::read_dir(backup.join("units")) {
        for entry in entries.flatten() {
            fs::copy(entry.path(), systemd_dir.join(entry.file_name())).map_err(|source| {
                UpdateError::Io {
                    path: entry.path(),
                    source,
                }
            })?;
        }
    }
    restore_preview_polkit(backup, &controller_root, &config_dir)?;
    Ok(())
}

async fn run_rollback(root: &Path) -> Result<(), UpdateError> {
    run_rollback_expected(root, None, None).await
}

async fn run_rollback_expected(
    root: &Path,
    expected: Option<&str>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let (store, state, _service) = open_runtime(root)?;
    let expected = expected
        .map(zerodeck_updater::GenerationId::new)
        .transpose()?;
    let request = enqueue_rollback_operation(&store, &state, expected.as_ref(), operation_id)?;
    start_apply_and_report(&state, &request.generation).await
}

#[allow(
    clippy::too_many_lines,
    reason = "the plan and confirmation are one user-facing flow"
)]
/// Removes only the user-level integration. Must run as the desktop user; the privileged uninstall
/// never reads the user-writable record or removes anything under the home.
fn run_user_integration(user_home: &Path, yes: bool) -> Result<(), UpdateError> {
    if zerodeck_platform::current_process_identity().euid == 0 {
        return Err(UpdateError::UninstallRefused(
            "run `uninstall --user-integration` as the desktop user, not root".to_owned(),
        ));
    }
    let home = fs::canonicalize(user_home).map_err(|source| UpdateError::Io {
        path: user_home.to_path_buf(),
        source,
    })?;
    let paths = zerodeck_platform::PlatformPaths::from_env();
    let current_home = paths.user_home();
    let current_home =
        fs::canonicalize(current_home).unwrap_or_else(|_| current_home.to_path_buf());
    if home != current_home {
        return Err(UpdateError::UninstallRefused(format!(
            "{} is not the home of the current user",
            home.display()
        )));
    }
    let plan = plan_user_integration(&home)?;
    println!("zerodeckctl: user integration plan");
    println!("  home {}", home.display());
    for link in &plan.links {
        println!("  remove link {}", link.path.display());
    }
    for file in &plan.shell_files {
        println!("  remove PATH block from {}", file.path.display());
    }
    for file in &plan.desktop_entries {
        println!("  remove Desktop entry {}", file.path.display());
    }
    for reason in &plan.preserved {
        println!("  preserve: {reason}");
    }
    if !yes {
        if std::io::stdin().is_terminal() {
            print!("Type 'yes' to remove the ZeroDeck user integration: ");
            std::io::stdout().flush().map_err(|error| {
                UpdateError::UninstallRefused(format!("cannot prompt: {error}"))
            })?;
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer).map_err(|error| {
                UpdateError::UninstallRefused(format!("cannot read confirmation: {error}"))
            })?;
            if answer.trim() != "yes" {
                println!("zerodeckctl: user integration cleanup cancelled");
                return Err(UpdateError::UninstallRequiresConfirmation);
            }
        } else {
            println!("zerodeckctl: rerun with `--yes` to continue");
            return Err(UpdateError::UninstallRequiresConfirmation);
        }
    }
    let outcome = execute_user_integration(&plan)?;
    println!(
        "zerodeckctl: removed links={}, PATH blocks={}, Desktop entries={}",
        outcome.removed_links, outcome.removed_shell_files, outcome.removed_desktop_entries
    );
    for reason in &outcome.preserved {
        println!("zerodeckctl: preserved: {reason}");
    }
    if outcome.record_remaining {
        println!(
            "zerodeckctl: unresolved user integration remains recorded in {}",
            plan.record_path.display()
        );
    }
    Ok(())
}

/// Re-executes the user-level cleanup with the invoking user's credentials.
///
/// The privileged process never reads the record or touches the home. `sudo` preserves `SUDO_UID`,
/// `SUDO_GID` and `SUDO_USER`; the child runs the same binary as that user, so every path check and
/// removal happens without root authority.
fn remove_public_command_link(user_home: &Path, root: &Path) -> Result<(), UpdateError> {
    // Older installers wrote `/usr/local/bin/zerodeck`. Remove it only while it still points at
    // the managed controller, never a user-created file.
    let legacy = Path::new("/usr/local/bin/zerodeck");
    if fs::symlink_metadata(legacy).is_ok_and(|metadata| metadata.file_type().is_symlink())
        && fs::read_link(legacy).is_ok_and(|target| target == root.join("bin/zerodeck"))
    {
        let _ = fs::remove_file(legacy);
    }
    remove_desktop_link(user_home, root)
}

fn remove_desktop_link(user_home: &Path, root: &Path) -> Result<(), UpdateError> {
    use std::os::unix::process::CommandExt as _;
    let link = user_home.join(".local/bin/zerodeck");
    match fs::symlink_metadata(&link) {
        Ok(metadata) if metadata.file_type().is_symlink() => {}
        Ok(_) => return Ok(()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(UpdateError::Io { path: link, source });
        }
    }
    let (uid, gid, _) = desktop_identity_for_home(user_home)?;
    if uid == 0 || gid == 0 {
        return Err(UpdateError::UninstallRefused(
            "missing desktop identity".into(),
        ));
    }
    let status = std::process::Command::new("/bin/sh")
        .uid(uid)
        .gid(gid)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-ec",
            r#"if [ "$(readlink -- "$1")" = "$2" ]; then rm -- "$1"; fi"#,
            "zerodeck-unlink",
        ])
        .arg(&link)
        .arg(root.join("bin/zerodeck"))
        .status()
        .map_err(|source| UpdateError::Io { path: link, source })?;
    if !status.success() {
        return Err(UpdateError::UninstallRefused(
            "desktop CLI cleanup failed".into(),
        ));
    }
    Ok(())
}

/// Resolves the desktop owner of `home` from its metadata and `/etc/passwd`.
fn desktop_identity_for_home(home: &Path) -> Result<(u32, u32, String), UpdateError> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = fs::metadata(home).map_err(|source| UpdateError::Io {
        path: home.to_path_buf(),
        source,
    })?;
    let uid = metadata.uid();
    if uid == 0 {
        return Err(UpdateError::UninstallRefused(
            "refusing to run user integration cleanup as root".to_owned(),
        ));
    }
    let passwd = fs::read_to_string("/etc/passwd").map_err(|source| UpdateError::Io {
        path: PathBuf::from("/etc/passwd"),
        source,
    })?;
    let user = passwd
        .lines()
        .find_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let _password = fields.next()?;
            let entry_uid = fields.next()?.parse::<u32>().ok()?;
            let group_id = fields.next()?.parse::<u32>().ok()?;
            (entry_uid == uid).then(|| (name.to_owned(), group_id))
        })
        .ok_or_else(|| {
            UpdateError::UninstallRefused(format!(
                "no passwd entry matches the owner of {}",
                home.display()
            ))
        })?;
    Ok((uid, user.1, user.0))
}

fn cleanup_user_integration_as_sudo_user(user_home: &Path) -> Result<(), UpdateError> {
    use std::os::unix::fs::MetadataExt as _;

    let (uid, gid, user) = match (
        std::env::var("SUDO_UID"),
        std::env::var("SUDO_GID"),
        std::env::var("SUDO_USER"),
    ) {
        (Ok(uid), Ok(gid), Ok(user)) => (
            uid.parse::<u32>().map_err(|_| {
                UpdateError::UninstallRefused("SUDO_UID is not a numeric uid".to_owned())
            })?,
            gid.parse::<u32>().map_err(|_| {
                UpdateError::UninstallRefused("SUDO_GID is not a numeric gid".to_owned())
            })?,
            user,
        ),
        // A root systemd oneshot has no SUDO_* environment. Resolve the owner of the managed
        // desktop home instead of silently leaving the user integration behind.
        _ => match desktop_identity_for_home(user_home) {
            Ok(identity) => identity,
            Err(error) => {
                println!(
                    "zerodeckctl: could not resolve the desktop owner ({error}); run `zerodeckctl uninstall --user-integration` as the desktop user"
                );
                return Ok(());
            }
        },
    };
    if uid == 0 {
        return Err(UpdateError::UninstallRefused(
            "refusing to run user integration cleanup as root".to_owned(),
        ));
    }
    let metadata = fs::metadata(user_home).map_err(|source| UpdateError::Io {
        path: user_home.to_path_buf(),
        source,
    })?;
    if metadata.uid() != uid {
        return Err(UpdateError::UninstallRefused(format!(
            "{} is not owned by the sudo user",
            user_home.display()
        )));
    }
    let exe = std::env::current_exe().map_err(|source| UpdateError::Io {
        path: PathBuf::from("current executable"),
        source,
    })?;
    let mut command = if let Some(runuser) = ["/usr/sbin/runuser", "/usr/bin/runuser"]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
    {
        // `runuser` resets the environment as well as credentials. Rust's `CommandExt::uid`
        // already attempts `setgroups(0, NULL)` and ignores EPERM; runuser keeps this path
        // fail-closed on systems where dropping supplementary groups could be denied.
        let mut command = std::process::Command::new(runuser);
        command.args(["-u", &user, "--"]);
        command
    } else if ["/usr/bin/setpriv", "/bin/setpriv"]
        .iter()
        .map(PathBuf::from)
        .any(|path| path.is_file())
    {
        let setpriv = ["/usr/bin/setpriv", "/bin/setpriv"]
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
            .expect("setpriv path");
        let mut command = std::process::Command::new(setpriv);
        command.args([
            format!("--reuid={uid}"),
            format!("--regid={gid}"),
            "--init-groups".to_owned(),
            "--".to_owned(),
        ]);
        command
    } else {
        return Err(UpdateError::UninstallRefused(
            "neither runuser nor setpriv is available; run `zerodeckctl uninstall --user-integration` as the desktop user"
                .to_owned(),
        ));
    };
    let status = command
        .arg(&exe)
        .args(["uninstall", "--user-integration", "--user-home"])
        .arg(user_home)
        .arg("--yes")
        .env_clear()
        .env("HOME", user_home)
        .env("USER", &user)
        .env("LOGNAME", &user)
        .env("PATH", "/usr/bin:/bin")
        .env("DECKY_USER_HOME", user_home)
        .status()
        .map_err(|source| UpdateError::Io {
            path: PathBuf::from("zerodeckctl"),
            source,
        })?;
    if !status.success() {
        println!(
            "zerodeckctl: warning: the user-level cleanup did not complete; rerun `zerodeckctl uninstall --user-integration` as the desktop user"
        );
    }
    Ok(())
}

fn run_uninstall(
    root: &Path,
    user_home: &Path,
    options: &UninstallOptions,
    yes: bool,
) -> Result<(), UpdateError> {
    run_uninstall_outcome(root, user_home, options, yes).map(|_| ())
}

fn run_uninstall_outcome(
    root: &Path,
    user_home: &Path,
    options: &UninstallOptions,
    yes: bool,
) -> Result<Option<UninstallOutcome>, UpdateError> {
    if zerodeck_platform::current_process_identity().euid != 0 {
        return Err(UpdateError::UninstallRefused(
            "uninstall must run as root (use sudo)".to_owned(),
        ));
    }
    // Serialize with update, rollback and activation. A root that does not exist has nothing to lock.
    let _guard = lock_for_uninstall(root)?;
    let Some(plan) = plan_uninstall(options)? else {
        println!("zerodeckctl: no managed ZeroDeck installation was found");
        return Ok(None);
    };

    println!("zerodeckctl: uninstall plan");
    for unit in &plan.units {
        println!("  remove unit {}", unit.display());
    }
    println!("  remove config {}", plan.config_dir.display());
    println!("  remove keep-list {}", plan.keep_list.display());
    if let Some(retain) = &plan.retain {
        println!("  retain generations at {}", retain.display());
    }
    println!(
        "  preserve plugins, settings and data at {}",
        plan.homebrew.display()
    );
    if !yes {
        if std::io::stdin().is_terminal() {
            print!("Type 'yes' to remove ZeroDeck: ");
            std::io::stdout().flush().map_err(|error| {
                UpdateError::UninstallRefused(format!("cannot prompt: {error}"))
            })?;
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer).map_err(|error| {
                UpdateError::UninstallRefused(format!("cannot read confirmation: {error}"))
            })?;
            if answer.trim() != "yes" {
                println!("zerodeckctl: uninstall cancelled");
                return Err(UpdateError::UninstallRequiresConfirmation);
            }
        } else {
            println!("zerodeckctl: rerun with `--yes` to continue");
            return Err(UpdateError::UninstallRequiresConfirmation);
        }
    }

    cleanup_user_integration_as_sudo_user(user_home)?;
    remove_public_command_link(user_home, root)?;
    let outcome = execute_uninstall(&plan, &SystemCommandRunner)?;
    println!(
        "zerodeckctl: uninstalled (units_removed={}, config_removed={})",
        outcome.removed_units, outcome.config_removed
    );
    println!(
        "zerodeckctl: the managed user-level zerodeck link was removed; manually created links, PATH blocks and Desktop entries are untouched"
    );
    if let Some(retained) = &outcome.retained {
        println!(
            "zerodeckctl: retained generations at {}",
            retained.display()
        );
    }
    println!(
        "zerodeckctl: preserved plugins, settings and data at {}",
        plan.homebrew.display()
    );
    Ok(Some(outcome))
}

#[allow(
    clippy::fn_params_excessive_bools,
    reason = "clap subcommand flags map directly to the operation mode"
)]
fn run_bootstrap(
    root: &Path,
    generation: &str,
    convert: bool,
    check: bool,
    prepare: bool,
    confirm: bool,
) -> Result<(), UpdateError> {
    let outcome = if confirm {
        confirm_bootstrap(root)?
    } else if prepare {
        prepare_bootstrap(root, generation, convert, check)?
    } else {
        bootstrap_generation(root, generation, convert, check)?
    };
    if check {
        println!(
            "zerodeckctl: bootstrap check passed for {} (previous: {}, rollback: {})",
            outcome.generation,
            outcome
                .previous
                .map_or_else(|| "none".to_owned(), |value| value.to_string()),
            outcome
                .rollback_target
                .map_or_else(|| "none".to_owned(), |value| value.to_string())
        );
    } else if prepare && !outcome.confirmed {
        println!(
            "zerodeckctl: prepared {} (pending confirmation; rollback: {})",
            outcome.generation,
            outcome
                .rollback_target
                .map_or_else(|| "none".to_owned(), |value| value.to_string())
        );
    } else if outcome.changed {
        println!(
            "zerodeckctl: bootstrapped {} (rollback: {})",
            outcome.generation,
            outcome
                .rollback_target
                .map_or_else(|| "none".to_owned(), |value| value.to_string())
        );
    } else {
        println!(
            "zerodeckctl: generation {} is already active",
            outcome.generation
        );
    }
    Ok(())
}

async fn run_recover(root: &Path, discard_request: bool) -> Result<(), UpdateError> {
    if discard_request {
        // Discarding a request is disk-only and must not depend on a readiness URL.
        let store = GenerationStore::new(root)?;
        let state = state_store(root);
        let _guard = acquire_maintenance_exclusive(&store)?;
        let persisted = state.read()?;
        if persisted.pending.is_some() {
            return Err(UpdateError::DuplicateTransaction);
        }
        ApplyRequestStore::for_state(&state).remove()?;
        println!("zerodeckctl: removed the stale apply request");
        return Ok(());
    }
    let (store, state, service) = open_runtime(root)?;
    recover(&store, &state, &service, RecoveryMode::AfterApply).await?;
    print!("{}", summary_line(&state.read()?));
    Ok(())
}

fn run_unquarantine(root: &Path, digest: &str) -> Result<(), UpdateError> {
    let generation = GenerationId::new(digest)?;
    let store = GenerationStore::new(root)?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let state = state_store(root);
    let mut persisted = state.read()?;
    if persisted.quarantined.contains(&generation) {
        persisted.quarantined.retain(|entry| entry != &generation);
        state.write(&persisted)?;
        println!("zerodeckctl: unquarantined {generation}");
    } else {
        println!("zerodeckctl: {generation} is not quarantined");
    }
    Ok(())
}

fn status_document(
    root: &Path,
    persisted: &zerodeck_updater::UpdateState,
    requests: &ApplyRequestStore,
    active: Option<&GenerationId>,
) -> serde_json::Value {
    let candidate =
        match Catalog::open_offline(root).and_then(|catalog| catalog.persisted_authorization()) {
            Ok(Some(release)) => serde_json::json!({
                "version": release.version.to_string(),
                "build_id": release.build_id,
                "digest": release.digest,
                "channel": release.channel.as_str(),
                "size": release.size,
            }),
            Ok(None) => serde_json::Value::Null,
            Err(_) => serde_json::json!("unknown"),
        };
    let pending = persisted.pending.as_ref().map(|pending| {
        serde_json::json!({
            "phase": phase_name(pending.phase),
            "candidate": pending.runtime_candidate(),
            "previous": pending.runtime_previous(),
            "was_running": pending.was_running,
        })
    });
    let request = match requests.read_optional() {
        Ok(Some(request)) => serde_json::json!({
            "kind": apply_kind_name(request.kind),
            "generation": request.generation,
        }),
        Ok(None) => serde_json::Value::Null,
        Err(_) => serde_json::json!("invalid"),
    };
    let preview = persisted.preview.as_ref().map(|session| {
        serde_json::json!({
            "pr": session.pr,
            "version": session.version,
            "build_id": session.build_id,
            "digest": session.digest,
            "anchor": session.anchor,
            "expires": session.expires,
        })
    });
    serde_json::json!({
        "active": active,
        "rollback": persisted.rollback_target,
        "candidate": candidate,
        "quarantine": persisted.quarantined,
        "pending": pending,
        "request": request,
        "preview": preview,
        "last_result": redact_status_text(persisted.last_result.as_deref().unwrap_or("none"), root),
        "last_error": redact_status_text(persisted.last_error.as_deref().unwrap_or("none"), root),
    })
}

fn is_unprivileged_status_error(error: &UpdateError) -> bool {
    matches!(
        error,
        UpdateError::Io { source, .. }
            if matches!(
                source.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound
            )
    )
}

fn run_public_status(root: &Path, json: bool) -> Result<(), UpdateError> {
    let Ok(Some(status)) = zerodeck_updater::public_status::read_status(root) else {
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "schema": zerodeck_updater::PUBLIC_STATUS_SCHEMA,
                    "available": false,
                    "detail": "no readable public status snapshot; it is refreshed on the next install, update or check",
                })
            );
        } else {
            println!(
                "status: unavailable (no readable public snapshot; it is refreshed on the next install, update or check)"
            );
        }
        return Ok(());
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }
    println!(
        "runtime: {} ({})",
        status.installed_version.as_deref().unwrap_or("unknown"),
        status.installed_build_id.as_deref().unwrap_or("unknown")
    );
    println!(
        "selection: {}",
        if status.pinned {
            "pinned"
        } else {
            status.selected_channel.as_deref().unwrap_or("unknown")
        }
    );
    println!(
        "current: {}",
        status
            .current
            .as_ref()
            .map_or_else(|| "none".to_owned(), ToString::to_string)
    );
    println!(
        "last confirmed: {}",
        status
            .last_confirmed
            .as_ref()
            .map_or_else(|| "none".to_owned(), ToString::to_string)
    );
    println!(
        "rollback: {}",
        status
            .rollback
            .as_ref()
            .map_or_else(|| "none".to_owned(), ToString::to_string)
    );
    match &status.pending {
        Some(pending) => println!(
            "pending: {} candidate={} was_running={}",
            pending.phase,
            pending
                .candidate
                .as_ref()
                .map_or_else(|| "host".to_owned(), ToString::to_string),
            pending.was_running
        ),
        None => println!("pending: none"),
    }
    match &status.preview {
        Some(preview) => println!(
            "preview: pr={} version={} digest={}",
            preview.pr, preview.version, preview.digest
        ),
        None => println!("preview: none"),
    }
    match &status.update {
        Some(update) => {
            println!(
                "last check: {} {} (checked at {})",
                update.channel,
                update_outcome_name(update.outcome),
                update.checked_at
            );
            if let Some(version) = &update.available_version {
                println!("available: {version}");
            }
            if let Some(failure) = &update.failure {
                println!("check failure: {}", update_failure_name(*failure));
            }
        }
        None => println!("last check: none"),
    }
    println!("quarantine: {}", status.quarantined);
    println!("controller: {}", status.controller_version);
    println!("source: public snapshot; run `sudo zerodeckctl status` for private detail");
    Ok(())
}

fn update_outcome_name(outcome: zerodeck_protocol::update::UpdateOutcome) -> &'static str {
    use zerodeck_protocol::update::UpdateOutcome;

    match outcome {
        UpdateOutcome::UpToDate => "up-to-date",
        UpdateOutcome::Available => "available",
        UpdateOutcome::Failed => "failed",
    }
}

fn update_failure_name(failure: zerodeck_protocol::update::UpdateCheckFailure) -> &'static str {
    use zerodeck_protocol::update::UpdateCheckFailure;

    match failure {
        UpdateCheckFailure::Unreachable => "unreachable",
        UpdateCheckFailure::Rejected => "rejected",
        UpdateCheckFailure::Expired => "expired",
        UpdateCheckFailure::Invalid => "invalid",
    }
}

fn parse_admin_action(
    action: &str,
    target: &[String],
    full: bool,
) -> Result<AdminAction, UpdateError> {
    match action {
        "upgrade" => Ok(AdminAction::Upgrade {
            channel: target.first().cloned(),
        }),
        "switch" => {
            let first = target.first().ok_or_else(|| {
                UpdateError::InvalidApplyRequest("switch requires a target".to_owned())
            })?;
            let target = match first.as_str() {
                "stable" => ReleaseTarget::Stable,
                "beta" => ReleaseTarget::Beta,
                "pr" => {
                    let pr = target
                        .get(1)
                        .ok_or_else(|| {
                            UpdateError::InvalidApplyRequest("pr requires a number".to_owned())
                        })?
                        .parse::<u64>()
                        .map_err(|_| {
                            UpdateError::InvalidApplyRequest("invalid PR number".to_owned())
                        })?;
                    ReleaseTarget::Preview { pr, full }
                }
                version
                    if semver::Version::parse(version.strip_prefix('v').unwrap_or(version))
                        .is_ok() =>
                {
                    ReleaseTarget::ExactVersion {
                        version: version.to_owned(),
                    }
                }
                other => {
                    return Err(UpdateError::InvalidApplyRequest(format!(
                        "unsupported switch target: {other}"
                    )));
                }
            };
            Ok(AdminAction::Switch { target })
        }
        "rollback" => Ok(AdminAction::Rollback),
        "uninstall" => Ok(AdminAction::Uninstall),
        other => Err(UpdateError::InvalidApplyRequest(format!(
            "unsupported admin action: {other}"
        ))),
    }
}

fn ensure_staged_target(
    root: &Path,
    target: &zerodeck_protocol::PlannedTarget,
) -> Result<(), UpdateError> {
    let release = Catalog::open_offline(root)?
        .persisted_authorization()?
        .ok_or_else(|| {
            UpdateError::InvalidApplyRequest("the staged release disappeared".to_owned())
        })?;
    if release.version.to_string() != target.version
        || target.digest.as_deref() != Some(release.digest.to_string().as_str())
    {
        return Err(UpdateError::InvalidApplyRequest(
            "the signed update target changed after the plan was created".to_owned(),
        ));
    }
    Ok(())
}

fn commit_channel_selection(root: &Path, channel: Channel) -> Result<(), UpdateError> {
    let (store, state, _service) = open_runtime(root)?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let mut updated = state.read()?;
    let current = store
        .current_reference()?
        .ok_or(UpdateError::NoActiveGeneration)?;
    let data_schema = updated
        .confirmed
        .as_ref()
        .map_or(zerodeck_updater::CURRENT_DATA_SCHEMA, |confirmed| {
            confirmed.data_schema
        });
    updated.set_confirmed(
        current,
        zerodeck_updater::Selection::Follow(channel),
        data_schema,
    );
    state.write(&updated)?;
    Ok(())
}

async fn run_switch_channel_expected(
    root: &Path,
    channel: Channel,
    expected: Option<&zerodeck_protocol::PlannedTarget>,
    allow_downgrade: bool,
    expected_source: Option<&GenerationId>,
    operation_id: Option<Uuid>,
    noop_when_selected: bool,
) -> Result<(), UpdateError> {
    let (store, state, _service) = open_runtime(root)?;
    let previous = state.read()?;
    let already_selected = previous.preview.is_none()
        && previous.confirmed.as_ref().is_some_and(|confirmed| {
            confirmed.selection == zerodeck_updater::Selection::Follow(channel)
        });
    // A plan that names the active generation is already satisfied. This also covers the race
    // where another transaction installed the target between planning and apply.
    if expected.is_some_and(|expected| {
        expected.digest.as_deref().is_some_and(|digest| {
            previous
                .confirmed
                .as_ref()
                .is_some_and(|confirmed| confirmed.generation.to_string() == digest)
        })
    }) {
        drop((store, state));
        // An explicit switch must still record the new channel/pin even when the digest is already
        // active (for example Beta to Stable on the same build).
        if noop_when_selected {
            commit_channel_selection(root, channel)?;
        }
        println!("zerodeckctl: the planned target is already active; nothing to change");
        return Ok(());
    }
    // Only a bare `switch stable|beta` without a plan may no-op. An authorized plan names an exact
    // target and must install it even when the channel is already selected.
    if noop_when_selected && already_selected && expected.is_none() {
        println!(
            "zerodeckctl: already following {}; nothing to change",
            channel_name(channel)
        );
        return Ok(());
    }
    drop((store, state));
    let staged = run_update(
        root,
        Some(channel.as_str()),
        false,
        false,
        false,
        false,
        false,
        false,
        true,
        allow_downgrade,
    )
    .await?;
    let digest = staged.ok_or(UpdateError::NoStagedRelease)?;
    if let Some(expected) = expected {
        ensure_staged_target(root, expected)?;
    }
    activate_staged_release(
        root,
        channel,
        &digest,
        true,
        allow_downgrade,
        expected_source,
        operation_id,
    )
    .await?;
    commit_channel_selection(root, channel)
}

#[allow(clippy::too_many_lines)]
async fn execute_admin_action(
    root: &Path,
    plan: &zerodeck_protocol::AdminPlan,
) -> Result<Option<std::path::PathBuf>, UpdateError> {
    let expected_source = plan
        .from
        .as_ref()
        .and_then(|from| from.digest.as_deref())
        .map(GenerationId::new)
        .transpose()?;
    let retained = match &plan.action {
        AdminAction::Upgrade { channel } => {
            let target = plan.target.as_ref().ok_or_else(|| {
                UpdateError::InvalidApplyRequest("the plan has no exact target".to_owned())
            })?;
            let name = target
                .channel
                .as_deref()
                .or(channel.as_deref())
                .unwrap_or("stable");
            let channel =
                Channel::parse(name).ok_or_else(|| UpdateError::InvalidChannel(name.to_owned()))?;
            run_switch_channel_expected(
                root,
                channel,
                Some(target),
                false,
                expected_source.as_ref(),
                Some(plan.operation_id),
                false,
            )
            .await?;
            None
        }
        AdminAction::Switch { target } => {
            match target {
                ReleaseTarget::Stable => {
                    run_switch_channel_expected(
                        root,
                        Channel::Stable,
                        plan.target.as_ref(),
                        true,
                        expected_source.as_ref(),
                        Some(plan.operation_id),
                        true,
                    )
                    .await?;
                }
                ReleaseTarget::Beta => {
                    run_switch_channel_expected(
                        root,
                        Channel::Beta,
                        plan.target.as_ref(),
                        true,
                        expected_source.as_ref(),
                        Some(plan.operation_id),
                        true,
                    )
                    .await?;
                }
                ReleaseTarget::ExactVersion { version } => {
                    run_switch_exact_expected(
                        root,
                        version,
                        plan.target.as_ref(),
                        expected_source.as_ref(),
                        Some(plan.operation_id),
                    )
                    .await?;
                }
                ReleaseTarget::Preview { pr, full } => {
                    run_switch_preview_expected(
                        root,
                        *pr,
                        true,
                        *full,
                        plan.target.as_ref(),
                        expected_source.as_ref(),
                        Some(plan.operation_id),
                        None,
                        None,
                    )
                    .await?;
                }
            }
            None
        }
        AdminAction::Rollback => {
            run_switch_back_expected(
                root,
                true,
                plan.source_generation.as_deref(),
                plan.source_anchor.as_deref(),
                Some(plan.operation_id),
            )
            .await?;
            None
        }
        AdminAction::Uninstall => {
            let home = std::env::var_os("DECKY_USER_HOME")
                .filter(|value| !value.is_empty())
                .map_or_else(|| PathBuf::from("/home/deck"), PathBuf::from);
            let outcome = run_uninstall_outcome(
                root,
                &home,
                &UninstallOptions {
                    root: root.to_path_buf(),
                    retain: None,
                    systemd_dir: PathBuf::from("/etc/systemd/system"),
                    config_dir: PathBuf::from("/etc/zerodeck"),
                    keep_list: PathBuf::from("/etc/atomic-update.conf.d/zerodeck.conf"),
                    homebrew: home.join("homebrew"),
                    systemctl: PathBuf::from("systemctl"),
                },
                true,
            )?;
            outcome.and_then(|outcome| outcome.retained)
        }
        AdminAction::CheckUpdates { .. } => {
            return Err(UpdateError::InvalidApplyRequest(
                "check_updates is not an apply action".to_owned(),
            ));
        }
    };
    Ok(retained)
}

async fn apply_admin_plan(
    root: &Path,
    plan_id: Uuid,
    json: bool,
    require_authorization: bool,
) -> Result<(), UpdateError> {
    let plan = prepare_apply(root, plan_id, require_authorization)?;
    let mut operation = operation_for(&plan, AdminPhase::Applying, None);
    let result = execute_admin_action(root, &plan).await;
    operation.phase = if result.is_ok() {
        AdminPhase::Succeeded
    } else {
        AdminPhase::Failed
    };
    operation.finished_at = Some(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    );
    operation.error = result.as_ref().err().map(ToString::to_string);
    let retained = match &result {
        Ok(retained) => retained.as_deref(),
        Err(_) => None,
    };
    if let Some(path) = terminal_operation_path(root, &plan, retained)
        && let Err(error) = AdminOperationStore::new(path).write(&operation)
    {
        eprintln!("zerodeckctl: warning: terminal operation record was not persisted: {error}");
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&operation)?);
    }
    result.map(|_| ())
}

async fn fetch_exact_target(
    version: &str,
    now: u64,
) -> Result<zerodeck_protocol::PlannedTarget, UpdateError> {
    let tag = if version.starts_with('v') {
        version.to_owned()
    } else {
        format!("v{version}")
    };
    let metadata = ensure_directory_url(environment_url("ZERODECK_UPDATE_METADATA_URL")?);
    let keys = PathBuf::from(update_setting("ZERODECK_UPDATE_TRUSTED_ROOT")?);
    let release_base = metadata
        .join("releases/")
        .and_then(|base| base.join(&format!("{tag}/")))
        .map_err(|error| UpdateError::InvalidBaseUrl {
            url: metadata.to_string(),
            reason: error.to_string(),
        })?;
    let work = std::env::temp_dir().join(format!("zerodeck-exact-plan-{}", Uuid::new_v4()));
    fs::create_dir_all(&work).map_err(|source| UpdateError::Io {
        path: work.clone(),
        source,
    })?;
    let descriptor_path = work.join("install-release.json");
    let signature_path = work.join("install-release.json.sig");
    let result: Result<zerodeck_protocol::PlannedTarget, UpdateError> = async {
        download_file(
            release_base
                .join("install-release.json")
                .map_err(|error| UpdateError::InvalidBaseUrl {
                    url: release_base.to_string(),
                    reason: error.to_string(),
                })?
                .as_str(),
            &descriptor_path,
            1024 * 1024,
        )
        .await?;
        download_file(
            release_base
                .join("install-release.json.sig")
                .map_err(|error| UpdateError::InvalidBaseUrl {
                    url: release_base.to_string(),
                    reason: error.to_string(),
                })?
                .as_str(),
            &signature_path,
            64 * 1024,
        )
        .await?;
        let descriptor = verify_exact_descriptor_files(
            &descriptor_path,
            &signature_path,
            &keys,
            &tag,
            now,
            None,
        )?;
        Ok(zerodeck_protocol::PlannedTarget {
            version: descriptor.version,
            channel: None,
            digest: Some(descriptor.managed.digest),
            host_digest: Some(descriptor.manual.digest),
            preview: None,
        })
    }
    .await;
    let _ = fs::remove_dir_all(&work);
    result
}

fn refreshed_check(
    root: &Path,
    not_before: u64,
) -> Result<zerodeck_protocol::update::UpdateStatus, UpdateError> {
    let update = check_updates(root)?.update;
    if update.checked_at < not_before {
        return Err(UpdateError::InvalidApplyRequest(
            "the signed check was not refreshed for this plan; leave a pinned selection or preview and retry"
                .to_owned(),
        ));
    }
    Ok(update)
}

async fn resolve_admin_plan_for_cli(
    root: &Path,
    action: AdminAction,
    authorization: AdminAuthorization,
    now: u64,
) -> Result<zerodeck_protocol::AdminPlan, UpdateError> {
    let state = StateStore::new(root.join("state/update.json"));
    if AdminOperationStore::for_state(&state)
        .active(now)?
        .is_some()
    {
        return Err(UpdateError::InvalidApplyRequest(
            "another administrative operation is still running".to_owned(),
        ));
    }
    let mut update = None;
    match &action {
        AdminAction::Upgrade { channel } => {
            run_update(
                root,
                channel.as_deref(),
                true,
                false,
                false,
                false,
                false,
                false,
                true,
                false,
            )
            .await?;
            update = Some(refreshed_check(root, now)?);
        }
        AdminAction::Switch { target } => match target {
            ReleaseTarget::Stable | ReleaseTarget::Beta => {
                let channel = if matches!(target, ReleaseTarget::Stable) {
                    "stable"
                } else {
                    "beta"
                };
                run_update(
                    root,
                    Some(channel),
                    true,
                    false,
                    false,
                    false,
                    false,
                    false,
                    true,
                    true,
                )
                .await?;
                update = Some(refreshed_check(root, now)?);
            }
            ReleaseTarget::ExactVersion { version } => {
                let target = fetch_exact_target(version, now).await?;
                return resolve_explicit_plan(root, action, authorization, now, target);
            }
            ReleaseTarget::Preview { pr, full } => {
                let target = fetch_preview_target(root, *pr, *full, now).await?;
                return resolve_explicit_plan(root, action, authorization, now, target);
            }
        },
        AdminAction::CheckUpdates { .. } | AdminAction::Rollback | AdminAction::Uninstall => {}
    }
    resolve_admin_plan(root, action, authorization, now, update.as_ref(), None)
}

#[allow(
    clippy::too_many_lines,
    reason = "one closed CLI dispatcher keeps every admin subcommand in one auditable place"
)]
async fn run_admin(root: &Path, command: AdminCommand) -> Result<(), UpdateError> {
    match command {
        AdminCommand::Check { json } => {
            let result = check_updates(root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!(
                    "update check: {:?} (channel {})",
                    result.update.outcome, result.update.channel
                );
            }
            Ok(())
        }
        AdminCommand::Plan {
            action,
            target,
            full,
            authorization,
            json,
        } => {
            let action = parse_admin_action(&action, &target, full)?;
            let authorization = match authorization.as_deref() {
                Some("polkit") => AdminAuthorization::Polkit,
                Some("unavailable") => AdminAuthorization::Unavailable,
                _ => AdminAuthorization::CliOnly,
            };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            let plan = resolve_admin_plan_for_cli(root, action, authorization, now).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                println!("plan {} created; expires at {}", plan.id, plan.expires_at);
            }
            Ok(())
        }
        AdminCommand::Apply { plan, json } => apply_admin_plan(root, plan, json, false).await,
        AdminCommand::ApplyEnv { json } => {
            let value = std::env::var("ZERODECK_ADMIN_PLAN").map_err(|_| {
                UpdateError::InvalidApplyRequest(
                    "ZERODECK_ADMIN_PLAN is not set; the root service has no exact plan".to_owned(),
                )
            })?;
            let plan = Uuid::parse_str(value.trim()).map_err(|_| {
                UpdateError::InvalidApplyRequest("ZERODECK_ADMIN_PLAN is not a UUID".to_owned())
            })?;
            apply_admin_plan(root, plan, json, true).await
        }
        AdminCommand::Verify {
            plan,
            require_authorization,
            json,
        } => {
            let state = StateStore::new(root.join("state/update.json"));
            let stored = AdminPlanStore::for_state(&state)
                .read_optional()?
                .ok_or(UpdateError::MissingApplyRequest)?;
            if stored.id != plan {
                return Err(UpdateError::MissingApplyRequest);
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            zerodeck_protocol::validate_admin_plan(&stored, now)
                .map_err(|error| UpdateError::InvalidApplyRequest(error.to_string()))?;
            if stored.consumed {
                return Err(UpdateError::RequestPending);
            }
            if AdminOperationStore::for_state(&state)
                .active(now)?
                .is_some()
            {
                return Err(UpdateError::RequestPending);
            }
            if stored.authorization == AdminAuthorization::Unavailable {
                return Err(UpdateError::InvalidApplyRequest(
                    "no administrative authorization mechanism is available".to_owned(),
                ));
            }
            if require_authorization && stored.authorized_at.is_none() {
                return Err(UpdateError::InvalidApplyRequest(
                    "the plan has not been authorized outside the Steam page".to_owned(),
                ));
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&stored)?);
            } else {
                println!("plan {} is valid", stored.id);
            }
            Ok(())
        }
        AdminCommand::Operation { id, json } => {
            let state = StateStore::new(root.join("state/update.json"));
            let operation = AdminOperationStore::for_state(&state).read(id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&operation)?);
            } else {
                println!(
                    "operation: {}",
                    operation.as_ref().map_or_else(
                        || "none".to_owned(),
                        |operation| format!("{:?}", operation.phase)
                    )
                );
            }
            Ok(())
        }
        AdminCommand::Cancel { plan, json } => {
            let state = StateStore::new(root.join("state/update.json"));
            let cancelled = AdminPlanStore::for_state(&state).cancel(plan)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "cancelled": cancelled,
                        "plan": plan,
                    }))?
                );
            } else if cancelled {
                println!("plan {plan} cancelled");
            } else {
                println!("plan {plan} was not cancellable");
            }
            Ok(())
        }
        AdminCommand::Capabilities { json } => {
            let capabilities = serde_json::json!({
                "schema": 1,
                "admin": true,
                "version": env!("CARGO_PKG_VERSION"),
                "commands": [
                    "plan", "authorize", "apply", "apply-env", "verify", "operation", "cancel"
                ],
            });
            if json {
                println!("{}", serde_json::to_string_pretty(&capabilities)?);
            } else {
                println!("admin capabilities: {}", capabilities["commands"]);
            }
            Ok(())
        }
        AdminCommand::Authorize { plan, yes, json } => {
            let state = StateStore::new(root.join("state/update.json"));
            let pending = AdminPlanStore::for_state(&state)
                .read_optional()?
                .ok_or(UpdateError::MissingApplyRequest)?;
            if pending.id != plan {
                return Err(UpdateError::MissingApplyRequest);
            }
            // The external authorizer is the consent surface. Print the exact root-owned plan
            // before recording approval so the operator sees what will be executed.
            eprintln!("{}", serde_json::to_string_pretty(&pending)?);
            if !yes {
                if std::io::stdin().is_terminal() {
                    eprint!("Type 'yes' to authorize this exact plan: ");
                    std::io::Write::flush(&mut std::io::stderr()).map_err(|source| {
                        UpdateError::Io {
                            path: PathBuf::from("<stderr>"),
                            source,
                        }
                    })?;
                    let mut answer = String::new();
                    std::io::stdin()
                        .read_line(&mut answer)
                        .map_err(|source| UpdateError::Io {
                            path: PathBuf::from("<stdin>"),
                            source,
                        })?;
                    if answer.trim() != "yes" {
                        return Err(UpdateError::InvalidApplyRequest(
                            "authorization cancelled".to_owned(),
                        ));
                    }
                } else {
                    return Err(UpdateError::InvalidApplyRequest(
                        "authorization requires an interactive confirmation after reviewing the plan; run the command in a terminal or pass --yes explicitly"
                            .to_owned(),
                    ));
                }
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            let authorized = mark_authorized(root, plan, now)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&authorized)?);
            } else {
                println!("plan {} authorized", authorized.id);
            }
            Ok(())
        }
        AdminCommand::Status { json } => {
            let state = StateStore::new(root.join("state/update.json"));
            let plan = AdminPlanStore::for_state(&state).read_optional()?;
            let operation = AdminOperationStore::for_state(&state).read_optional()?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "plan": plan,
                        "operation": operation,
                    }))?
                );
            } else {
                println!(
                    "plan: {}",
                    plan.as_ref()
                        .map_or_else(|| "none".to_owned(), |plan| plan.id.to_string())
                );
                println!(
                    "operation: {}",
                    operation.as_ref().map_or_else(
                        || "none".to_owned(),
                        |operation| format!("{:?}", operation.phase)
                    )
                );
            }
            Ok(())
        }
    }
}

fn qam_effective_mode(saved_mode: QamMode, saved_source: &'static str) -> (QamMode, &'static str) {
    let mut mode = saved_mode;
    let mut source = saved_source;
    // Match the daemon: an explicit environment override wins over the root-owned file.
    if let Ok(value) = std::env::var("ZERODECK_QAM_NATIVE")
        && let Some(parsed) = QamMode::parse(&value)
    {
        mode = parsed;
        source = "environment";
    }
    (mode, source)
}

#[derive(Debug, Default)]
struct QamRuntimeView {
    reporting: bool,
    active_mode: Option<String>,
    state: Option<String>,
    surface: Option<String>,
    phase: Option<String>,
}

impl QamRuntimeView {
    fn from_runtime(runtime: Option<&serde_json::Value>) -> Self {
        let Some(runtime) = runtime else {
            return Self::default();
        };
        let Some(pid) = runtime
            .get("pid")
            .and_then(serde_json::Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok())
        else {
            return Self::default();
        };
        if !process_is_alive(pid) {
            return Self::default();
        }
        let field = |key: &str| {
            runtime
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        Self {
            reporting: true,
            active_mode: field("mode"),
            state: field("state"),
            surface: field("surface"),
            phase: field("phase"),
        }
    }

    fn pending(&self, mode: QamMode) -> bool {
        !self.reporting
            || self.active_mode.as_deref() != Some(mode.as_str())
            || self.state.as_deref() != Some("active")
    }
}

fn process_is_alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        std::path::Path::new("/proc").join(pid.to_string()).is_dir()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        true
    }
}

fn print_qam_status(
    saved_mode: QamMode,
    saved_source: &'static str,
    mode: QamMode,
    source: &'static str,
    runtime: &QamRuntimeView,
    json: bool,
) -> Result<(), UpdateError> {
    let pending = runtime.pending(mode);
    if json {
        let active = runtime.reporting.then(|| {
            serde_json::json!({
                "mode": runtime.active_mode,
                "surface": runtime.surface,
                "phase": runtime.phase,
                "state": runtime.state,
            })
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "mode": mode.as_str(),
                "source": source,
                "saved": {
                    "mode": saved_mode.as_str(),
                    "source": saved_source,
                },
                "active": active,
                "effective_surface": runtime.surface,
                "pending": pending,
            }))?
        );
        return Ok(());
    }
    println!("qam mode: {} ({source})", mode.as_str());
    println!("saved preference: {} ({saved_source})", saved_mode.as_str());
    if runtime.reporting {
        match runtime.active_mode.as_deref() {
            Some(active_mode) => println!("active mode: {active_mode}"),
            None => println!("active mode: unknown (not confirmed)"),
        }
        match runtime.phase.as_deref() {
            Some(phase) => println!(
                "effective surface: {} ({phase})",
                runtime.surface.as_deref().unwrap_or("unknown")
            ),
            None => println!(
                "effective surface: {}",
                runtime.surface.as_deref().unwrap_or("unknown")
            ),
        }
    } else {
        println!("active mode: unknown (daemon not reporting)");
        println!("effective surface: unknown");
    }
    if pending {
        match runtime.active_mode.as_deref() {
            Some(active_mode) if runtime.reporting && active_mode != mode.as_str() => println!(
                "application pending: yes (active {active_mode}, requested {})",
                mode.as_str()
            ),
            Some(active_mode) if runtime.reporting => println!(
                "application pending: yes (active {active_mode}, state {})",
                runtime.state.as_deref().unwrap_or("unknown")
            ),
            _ => println!(
                "application pending: yes (requested {} not applied)",
                mode.as_str()
            ),
        }
    } else {
        println!("application pending: no");
    }
    Ok(())
}

fn run_qam(root: &Path, action: QamAction, json: bool) -> Result<(), UpdateError> {
    let store = QamModeStore::for_root(root);
    match action {
        QamAction::Status => {
            let (saved_mode, saved_source) = store.read()?;
            let (mode, source) = qam_effective_mode(saved_mode, saved_source);
            let runtime_value = store.read_runtime()?;
            let runtime = QamRuntimeView::from_runtime(runtime_value.as_ref());
            print_qam_status(saved_mode, saved_source, mode, source, &runtime, json)?;
        }
        QamAction::Off | QamAction::Auto | QamAction::On => {
            let mode = match action {
                QamAction::Off => QamMode::Off,
                QamAction::Auto => QamMode::Auto,
                QamAction::On => QamMode::On,
                QamAction::Status => unreachable!(),
            };
            store.write(mode)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({ "mode": mode.as_str() }))?
                );
            } else {
                println!("qam mode set to {}", mode.as_str());
            }
        }
    }
    Ok(())
}

fn run_status(root: &Path, json: bool) -> Result<(), UpdateError> {
    let state = state_store(root);
    if !root.is_dir() {
        return Err(UpdateError::Io {
            path: root.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "update root not found"),
        });
    }
    if !state.path().exists() {
        return run_public_status(root, json);
    }
    let persisted = match state.read() {
        Ok(persisted) => persisted,
        Err(error) if is_unprivileged_status_error(&error) => {
            return run_public_status(root, json);
        }
        Err(error) => return Err(status_unavailable(error)),
    };
    let store = GenerationStore::open_existing(root).map_err(status_unavailable)?;
    let requests = ApplyRequestStore::for_state(&state);

    let active = store.current_reference().map_err(status_unavailable)?;
    if json {
        let document = status_document(root, &persisted, &requests, active.as_ref());
        println!("{}", serde_json::to_string_pretty(&document)?);
        return Ok(());
    }

    println!(
        "active: {}",
        active.map_or_else(|| "none".to_owned(), |generation| generation.to_string())
    );
    println!(
        "rollback: {}",
        persisted
            .rollback_target
            .as_ref()
            .map_or_else(|| "none".to_owned(), ToString::to_string)
    );

    match Catalog::open_offline(root).and_then(|catalog| catalog.persisted_authorization()) {
        Ok(Some(release)) => print_release("candidate", &release),
        Ok(None) => println!("candidate: none"),
        Err(_) => println!("candidate: unknown"),
    }

    if persisted.quarantined.is_empty() {
        println!("quarantine: none");
    } else {
        println!("quarantine: {}", persisted.quarantined.len());
        for generation in &persisted.quarantined {
            println!("  {generation}");
        }
    }

    match &persisted.pending {
        Some(pending) => println!(
            "pending: {} candidate={} previous={} was_running={}",
            phase_name(pending.phase),
            pending
                .runtime_candidate()
                .map_or_else(|| "host".to_owned(), ToString::to_string),
            pending
                .runtime_previous()
                .map_or_else(|| "none".to_owned(), ToString::to_string),
            pending.was_running
        ),
        None => println!("pending: none"),
    }
    match requests.read_optional() {
        Ok(Some(request)) => println!(
            "request: {} candidate={}",
            apply_kind_name(request.kind),
            request.generation
        ),
        Ok(None) => println!("request: none"),
        Err(_) => println!("request: invalid"),
    }
    match &persisted.preview {
        Some(session) => println!(
            "preview: pr={} version={} digest={} anchor={}",
            session.pr,
            session.version,
            session.digest,
            session
                .anchor
                .as_ref()
                .map_or_else(|| "none".to_owned(), |anchor| anchor.generation.to_string())
        ),
        None => println!("preview: none"),
    }
    println!(
        "last_result: {}",
        redact_status_text(persisted.last_result.as_deref().unwrap_or("none"), root)
    );
    println!(
        "last_error: {}",
        redact_status_text(persisted.last_error.as_deref().unwrap_or("none"), root)
    );
    Ok(())
}

fn run_preview_show(
    descriptor: &Path,
    signature: &Path,
    keys: &Path,
    archive: Option<&Path>,
    json: bool,
) -> Result<(), UpdateError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let preview = verify_preview_files(descriptor, signature, keys, now)?;
    let verified = match archive {
        Some(path) => Some(verify_preview_archive(path, &preview)?),
        None => None,
    };
    if json {
        let document = serde_json::json!({
            "pr": preview.pr,
            "scope": preview.scope.as_str(),
            "version": preview.version,
            "build_id": preview.build_id,
            "digest": preview.digest,
            "size": preview.size,
            "head_sha": preview.head_sha,
            "tested_sha": preview.tested_sha,
            "base_sha": preview.base_sha,
            "run_id": preview.run_id,
            "run_attempt": preview.run_attempt,
            "artifact_id": preview.artifact_id,
            "expires": preview.expires,
            "archive_verified": verified.is_some(),
            "archive_size": verified.as_ref().map(|archive| archive.size),
        });
        println!("{}", serde_json::to_string_pretty(&document)?);
        return Ok(());
    }
    println!(
        "preview: PR #{} ({} scope)",
        preview.pr,
        preview.scope.as_str()
    );
    println!("version: {}", preview.version);
    println!("build:   {}", preview.build_id);
    println!(
        "tested:  {} (head {}, base {})",
        preview.tested_sha, preview.head_sha, preview.base_sha
    );
    println!(
        "source:  run {} attempt {} artifact {}",
        preview.run_id, preview.run_attempt, preview.artifact_id
    );
    match &verified {
        Some(archive) => println!(
            "archive: sha256 {} size {} (verified)",
            archive.digest, archive.size
        ),
        None => println!("archive: not provided; digest and size were not checked"),
    }
    println!("expires: {} (unix seconds)", preview.expires);
    println!(
        "This is a development preview, not a Stable or Testing release; it cannot authorize one."
    );
    Ok(())
}

fn preview_release(preview: &PreviewDescriptor) -> Result<AuthorizedRelease, UpdateError> {
    let version = Version::parse(&preview.version).map_err(|error| {
        UpdateError::PreviewRejected(format!("preview descriptor version: {error}"))
    })?;
    Ok(AuthorizedRelease {
        // The channel is only carried for the staging identity; a preview is never persisted as a
        // channel selection and cannot authorize Stable or Testing.
        channel: Channel::Stable,
        version,
        digest: GenerationId::new(&preview.digest)?,
        size: preview.size,
        build_id: preview.build_id.clone(),
        min_updater: Version::parse(env!("CARGO_PKG_VERSION"))
            .expect("workspace version is SemVer"),
        target: format!("preview/pr-{}/{}", preview.pr, preview.digest),
        url: None,
    })
}

fn run_preview_stage(
    root: &Path,
    descriptor: &Path,
    signature: &Path,
    keys: &Path,
    archive: &Path,
    check: bool,
    yes: bool,
) -> Result<(), UpdateError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let preview = verify_preview_files(descriptor, signature, keys, now)?;
    if preview.scope == PreviewScope::Full {
        return Err(UpdateError::PreviewRejected(
            "full-scope previews need a trusted controller upgrade path; only managed previews can be staged"
                .to_owned(),
        ));
    }
    let verified = verify_preview_archive(archive, &preview)?;
    let release = preview_release(&preview)?;
    if check {
        println!(
            "preview: PR #{} ({} scope) {} {}",
            preview.pr,
            preview.scope.as_str(),
            preview.version,
            preview.build_id
        );
        println!(
            "would stage {} (sha256 {}, {} bytes)",
            preview.digest, verified.digest, verified.size
        );
        println!("the active generation is unchanged; pass --yes to stage");
        return Ok(());
    }
    if !yes {
        return Err(UpdateError::PreviewRejected(
            "refusing to stage a preview without --yes; review the plan with --check first"
                .to_owned(),
        ));
    }
    fs::create_dir_all(root).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    let store = GenerationStore::new(root)?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let digest = stage_local_archive(&release, &store, archive)?;
    println!(
        "staged {digest} from preview PR #{} ({} {})",
        preview.pr, preview.version, preview.build_id
    );
    println!(
        "the active generation was not changed; preview activation is not enabled in this build"
    );
    Ok(())
}

fn require_root_for_previews() -> Result<(), UpdateError> {
    if rustix::process::geteuid().as_raw() == 0 {
        Ok(())
    } else {
        Err(UpdateError::PreviewRejected(
            "preview records live in the root-owned update root; run this command with sudo"
                .to_owned(),
        ))
    }
}

fn run_preview_import(
    root: &Path,
    bundle: &Path,
    keys: &Path,
    check: bool,
    yes: bool,
    json: bool,
) -> Result<(), UpdateError> {
    require_root_for_previews()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let verified = zerodeck_updater::verify_preview_bundle(bundle, keys, now)?;
    if check {
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "pr": verified.descriptor.pr,
                    "run_id": verified.descriptor.run_id,
                    "run_attempt": verified.descriptor.run_attempt,
                    "tested_sha": verified.descriptor.tested_sha,
                    "digest": verified.descriptor.digest,
                    "size": verified.descriptor.size,
                    "action": "would-import",
                })
            );
        } else {
            println!(
                "preview bundle: PR #{} run {} attempt {} {}",
                verified.descriptor.pr,
                verified.descriptor.run_id,
                verified.descriptor.run_attempt,
                verified.descriptor.tested_sha
            );
            println!(
                "would import {} ({} bytes); activation still requires `preview install`",
                verified.descriptor.digest, verified.descriptor.size
            );
        }
        return Ok(());
    }
    let record = zerodeck_updater::import_preview_bundle(root, bundle, keys, now, yes)?;
    let state = state_store(root);
    let persisted = state.read()?;
    match zerodeck_updater::prune_previews(root, &persisted, 8) {
        Ok(pruned) if pruned > 0 && !json => {
            println!("pruned {pruned} older imported preview(s)");
        }
        Ok(_) => {}
        Err(error) => eprintln!("zerodeckctl: warning: could not prune old previews: {error}"),
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&record)?);
    } else {
        println!(
            "imported preview PR #{} run {} attempt {} ({}); install with --pr {} --run {} --attempt {} --sha {}",
            record.pr,
            record.run_id,
            record.run_attempt,
            record.digest,
            record.pr,
            record.run_id,
            record.run_attempt,
            record.tested_sha
        );
    }
    Ok(())
}

fn run_preview_remove(root: &Path, pr: u64, digest: &str, yes: bool) -> Result<(), UpdateError> {
    require_root_for_previews()?;
    if !yes {
        return Err(UpdateError::PreviewRejected(
            "refusing to remove an imported preview without --yes".to_owned(),
        ));
    }
    let digest = GenerationId::new(digest)?;
    let state = state_store(root);
    let persisted = state.read()?;
    zerodeck_updater::remove_preview(root, pr, &digest, &persisted)?;
    println!("removed imported preview PR #{pr} ({digest})");
    Ok(())
}

fn run_preview_list(root: &Path, pr: Option<u64>, json: bool) -> Result<(), UpdateError> {
    require_root_for_previews()?;
    let records = zerodeck_updater::list_previews(root, pr)?;
    if json {
        let values: Vec<serde_json::Value> = records
            .iter()
            .map(|(record, directory)| {
                serde_json::json!({
                    "pr": record.pr,
                    "run_id": record.run_id,
                    "run_attempt": record.run_attempt,
                    "tested_sha": record.tested_sha,
                    "digest": record.digest,
                    "imported_at": record.imported_at,
                    "bundle": directory,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&values)?);
        return Ok(());
    }
    if records.is_empty() {
        println!("preview: none imported");
        return Ok(());
    }
    for (record, _) in records {
        println!(
            "preview: pr={} run={} attempt={} sha={} digest={}",
            record.pr, record.run_id, record.run_attempt, record.tested_sha, record.digest
        );
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "one admin flow; each flag is an explicit user confirmation or mode"
)]
#[allow(clippy::too_many_lines)]
async fn run_preview_install(
    root: &Path,
    descriptor: &Path,
    signature: &Path,
    keys: &Path,
    archive: &Path,
    check: bool,
    yes: bool,
    replace: bool,
    start: bool,
    expected_source: Option<&GenerationId>,
    expected_baseline: Option<&GenerationId>,
    operation_id: Option<Uuid>,
) -> Result<(), UpdateError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let preview = verify_preview_files(descriptor, signature, keys, now)?;
    if preview.scope == PreviewScope::Full {
        return Err(UpdateError::PreviewRejected(
            "full-scope previews need a trusted controller upgrade path; only managed previews can be installed"
                .to_owned(),
        ));
    }
    let verified = verify_preview_archive(archive, &preview)?;
    let release = preview_release(&preview)?;
    let state = state_store(root);
    if !check && state.read()?.preview.is_some() && !replace {
        return Err(UpdateError::PreviewRejected(
            "a preview is already active; pass --replace to switch builds or run `preview leave` first"
                .to_owned(),
        ));
    }
    if check {
        println!(
            "preview: PR #{} ({} scope) {} {}",
            preview.pr,
            preview.scope.as_str(),
            preview.version,
            preview.build_id
        );
        println!(
            "would install {} (sha256 {}, {} bytes)",
            preview.digest, verified.digest, verified.size
        );
        println!("the pre-preview generation is retained as the offline anchor");
        return Ok(());
    }
    if !yes {
        return Err(UpdateError::PreviewRejected(
            "refusing to install a preview without --yes; review the plan with --check first"
                .to_owned(),
        ));
    }
    fs::create_dir_all(root).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    let store = GenerationStore::new(root)?;
    {
        let _guard = acquire_maintenance_exclusive(&store)?;
        if let Some(expected) = expected_baseline {
            let current = store.current_reference()?;
            if current.as_ref() != Some(expected) {
                return Err(UpdateError::StaleRequest {
                    expected: Some(expected.clone()),
                    found: current,
                });
            }
        }
        stage_local_archive(&release, &store, archive)?;
    }

    let (store, state, service) = open_runtime(root)?;
    let request = {
        let _guard = acquire_maintenance_exclusive(&store)?;
        let persisted = state.read()?;
        if persisted.pending.is_some() {
            return Err(UpdateError::DuplicateTransaction);
        }
        if persisted.preview.is_some() && !replace {
            return Err(UpdateError::PreviewRejected(
                "a preview is already active; pass --replace to switch builds or run `preview leave` first"
                    .to_owned(),
            ));
        }
        let requests = ApplyRequestStore::for_state(&state);
        if requests.read_optional()?.is_some() {
            return Err(UpdateError::RequestPending);
        }
        if !service.is_active().await? && !start {
            return Err(UpdateError::StartRequired);
        }
        let current = store.current_reference()?;
        if let Some(expected) = expected_baseline
            && current.as_ref() != Some(expected)
        {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
        if let Some(expected) = expected_source
            && current.as_ref() != Some(expected)
        {
            return Err(UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
        let existing = persisted.preview.clone();
        let anchor = existing
            .as_ref()
            .and_then(|session| session.anchor.clone())
            .or_else(|| {
                let current = current.clone()?;
                let selection = persisted
                    .confirmed
                    .as_ref()
                    .map_or(zerodeck_updater::Selection::Unknown, |confirmed| {
                        confirmed.selection.clone()
                    });
                let data_schema = persisted
                    .confirmed
                    .as_ref()
                    .map_or(1, |confirmed| confirmed.data_schema);
                Some(zerodeck_updater::ConfirmedGeneration {
                    generation: current,
                    selection,
                    data_schema,
                })
            });
        let previous_preview = existing.as_ref().map(|session| session.digest.clone());
        let anchor_host = existing
            .as_ref()
            .and_then(|session| session.anchor_host.clone())
            .or_else(|| persisted.host.clone());
        let anchor_host_backup = existing
            .as_ref()
            .and_then(|session| session.anchor_host_backup.clone());
        let mut session = preview.session(anchor, anchor_host, previous_preview, now);
        session.anchor_host_backup = anchor_host_backup;
        let request = ApplyRequest::preview(
            release,
            session,
            expected_baseline.or(expected_source).cloned().or(current),
            start,
        )
        .with_operation_id(operation_id);
        requests.enqueue(&request)?;
        request
    };
    println!(
        "entering preview PR #{} ({} {}); the pre-preview generation is retained offline",
        preview.pr, preview.version, preview.build_id
    );
    start_apply_and_report(&state, &request.generation).await
}

/// Stages the freshest signed release of `channel` without the installed-version downgrade guard.
///
/// Only an explicit `preview leave --channel` path may select a numerically older release; the
/// normal update path keeps enforcing downgrade and version-reuse rules.
async fn stage_channel_for_leave(
    root: &Path,
    channel: Channel,
) -> Result<Option<(AuthorizedRelease, GenerationId)>, UpdateError> {
    let store = GenerationStore::new(root)?;
    let state = state_store(root);
    let guard = acquire_maintenance_exclusive(&store)?;
    store.sweep()?;
    let metadata_url = environment_url("ZERODECK_UPDATE_METADATA_URL")?;
    let targets_url = environment_url("ZERODECK_UPDATE_TARGETS_URL")?;
    let trusted_root_path = update_setting("ZERODECK_UPDATE_TRUSTED_ROOT")?;
    let trusted_root = fs::read(&trusted_root_path).map_err(|source| UpdateError::Io {
        path: PathBuf::from(&trusted_root_path),
        source,
    })?;
    let catalog = Catalog::load(root, metadata_url, targets_url, &trusted_root, channel).await?;
    let policy = SelectionPolicy::new(crate_version())
        .with_channel(channel)
        .with_prereleases(matches!(channel, Channel::Beta | Channel::Testing))
        .with_quarantined(state.read()?.quarantined);
    let Some(release) = catalog.candidate(&policy)? else {
        return Ok(None);
    };
    let digest = stage_release(&release, &store).await?;
    store.verify_generation(&digest)?;
    drop(guard);
    Ok(Some((release, digest)))
}

#[allow(
    clippy::too_many_lines,
    reason = "the offline and channel leave plans share validation and are one user-facing flow"
)]
async fn run_preview_leave(
    root: &Path,
    offline: bool,
    channel: Option<&str>,
    yes: bool,
    start: bool,
) -> Result<(), UpdateError> {
    if !yes {
        return Err(UpdateError::PreviewRejected(
            "refusing to leave the preview without --yes".to_owned(),
        ));
    }
    match (offline, channel) {
        (true, None) | (false, Some(_)) => {}
        (true, Some(_)) => {
            return Err(UpdateError::PreviewRejected(
                "choose either --offline or --channel, not both".to_owned(),
            ));
        }
        (false, None) => {
            return Err(UpdateError::PreviewRejected(
                "choose --offline or --channel stable|testing".to_owned(),
            ));
        }
    }
    if let Some(channel) = channel {
        let channel = Channel::parse(channel)
            .ok_or_else(|| UpdateError::InvalidChannel(channel.to_owned()))?;
        let (store, state, service) = open_runtime(root)?;
        let active = state.read()?.preview.clone();
        let full_preview = active
            .as_ref()
            .is_some_and(|session| session.anchor_host_backup.is_some());
        {
            let _guard = acquire_maintenance_exclusive(&store)?;
            if state.read()?.preview.is_none() {
                return Err(UpdateError::PreviewRejected(
                    "no preview is active".to_owned(),
                ));
            }
        }
        drop((store, state, service));
        if full_preview {
            let session = active.expect("full preview session");
            restore_full_preview_anchor(root, &session, start, None).await?;
        }
        let Some((release, digest)) = stage_channel_for_leave(root, channel).await? else {
            if full_preview {
                println!(
                    "zerodeckctl: no newer {} release is available; the anchor host and generation are restored",
                    channel_name(channel)
                );
            } else {
                println!(
                    "zerodeckctl: no newer {} release is available; the preview is still active",
                    channel_name(channel)
                );
            }
            return Ok(());
        };
        let (store, state, service) = open_runtime(root)?;
        let request = {
            let _guard = acquire_maintenance_exclusive(&store)?;
            let persisted = state.read()?;
            if persisted.preview.is_none() && !full_preview {
                return Err(UpdateError::PreviewRejected(
                    "no preview is active".to_owned(),
                ));
            }
            if persisted.pending.is_some() {
                return Err(UpdateError::DuplicateTransaction);
            }
            let requests = ApplyRequestStore::for_state(&state);
            if requests.read_optional()?.is_some() {
                return Err(UpdateError::RequestPending);
            }
            if !service.is_active().await? && !start {
                return Err(UpdateError::StartRequired);
            }
            let current = store.current_reference()?;
            let request = if full_preview {
                ApplyRequest::upgrade(release, current, start)
            } else {
                ApplyRequest::upgrade_exit_preview(release, current, start)
            };
            requests.enqueue(&request)?;
            request
        };
        println!(
            "leaving the preview for {} ({digest})",
            channel_name(channel)
        );
        return start_apply_and_report(&state, &request.generation).await;
    }

    let (store, state, service) = open_runtime(root)?;
    let active = state.read()?.preview.clone();
    if let Some(session) = active
        && session.anchor_host_backup.is_some()
    {
        drop((store, state, service));
        return restore_full_preview_anchor(root, &session, start, None).await;
    }
    let request = {
        let _guard = acquire_maintenance_exclusive(&store)?;
        let mut persisted = state.read()?;
        let session = persisted
            .preview
            .clone()
            .ok_or(UpdateError::PreviewActive)?;
        let anchor = session.anchor.clone().ok_or_else(|| {
            UpdateError::PreviewRejected("this preview has no offline anchor".to_owned())
        })?;
        store.verify_generation(&anchor.generation)?;
        let current = store.current_reference()?;
        if current.as_ref() == Some(&anchor.generation) {
            persisted.preview = None;
            state.write(&persisted)?;
            println!(
                "already at the pre-preview generation {}",
                anchor.generation
            );
            return Ok(());
        }
        if persisted.pending.is_some() {
            return Err(UpdateError::DuplicateTransaction);
        }
        let requests = ApplyRequestStore::for_state(&state);
        if requests.read_optional()?.is_some() {
            return Err(UpdateError::RequestPending);
        }
        // The rollback path requires the anchor to be the retained rollback target.
        persisted.rollback_target = Some(anchor.generation.clone());
        state.write(&persisted)?;
        let request = ApplyRequest::rollback(anchor.generation, current);
        requests.enqueue(&request)?;
        request
    };
    println!("leaving the preview and restoring the pre-preview generation");
    start_apply_and_report(&state, &request.generation).await
}

/// Fixed journal arguments: the units are constants, so no user input reaches the command line
/// and the output stays bounded. Following passes through untouched; the caller forwards Ctrl-C.
fn journal_arguments(follow: bool, lines: u16) -> Vec<String> {
    let mut args = vec![
        "--unit".to_owned(),
        "zerodeck.service".to_owned(),
        "--unit".to_owned(),
        "zerodeck-apply.service".to_owned(),
        "--unit".to_owned(),
        "zerodeck-admin.service".to_owned(),
        "--unit".to_owned(),
        "zerodeck-recovery.service".to_owned(),
        "--no-pager".to_owned(),
        "--lines".to_owned(),
        lines.to_string(),
    ];
    if follow {
        args.push("--follow".to_owned());
    }
    args
}

fn run_logs(follow: bool, lines: u16) -> Result<(), UpdateError> {
    use std::io::{BufRead, Write};
    use std::process::Stdio;

    let mut command = std::process::Command::new("journalctl");
    command.args(journal_arguments(follow, lines));
    command.stdout(Stdio::piped());
    command.stderr(Stdio::inherit());
    let mut child = command.spawn().map_err(|source| UpdateError::Io {
        path: PathBuf::from("journalctl"),
        source,
    })?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| UpdateError::ExternalCommand {
            program: "journalctl".to_owned(),
            status: "no readable output".to_owned(),
        })?;
    let reader = std::io::BufReader::new(stdout);
    let stdout_handle = std::io::stdout();
    let mut output = stdout_handle.lock();
    for line in reader.lines() {
        let line = line.map_err(|source| UpdateError::Io {
            path: PathBuf::from("journalctl"),
            source,
        })?;
        if let Err(source) = writeln!(output, "{}", redact_log_line(&line)) {
            if source.kind() == std::io::ErrorKind::BrokenPipe {
                // `zerodeckctl logs | head` closes the pipe; that is a normal end, not a failure.
                let _ = child.kill();
                let _ = child.wait();
                return Ok(());
            }
            return Err(UpdateError::Io {
                path: PathBuf::from("stdout"),
                source,
            });
        }
    }
    let status = child.wait().map_err(|source| UpdateError::Io {
        path: PathBuf::from("journalctl"),
        source,
    })?;
    if status.success() {
        return Ok(());
    }
    Err(UpdateError::ExternalCommand {
        program: "journalctl".to_owned(),
        status: format!("{status}; reading the ZeroDeck journal may require the adm group or sudo"),
    })
}

/// Removes credentials and the sensitive CDP endpoint from one journal line while keeping the
/// diagnostic text that makes the entry useful.
fn redact_log_line(line: &str) -> String {
    let mut redact_next = false;
    let mut words = Vec::new();
    for word in line.split_whitespace() {
        if redact_next {
            words.push("<redacted>".to_owned());
            redact_next = false;
            continue;
        }
        let lower = word.to_ascii_lowercase();
        if lower == "bearer" || lower.ends_with("bearer") {
            words.push(word.to_owned());
            redact_next = true;
            continue;
        }
        if let Some(prefix) = assignment_prefix(word, "bearer") {
            words.push(format!("{prefix}=<redacted>"));
            continue;
        }
        if lower.contains("x-decky-auth") {
            if let Some((prefix, rest)) = word.split_once(':') {
                if rest.is_empty() {
                    words.push(format!("{prefix}:"));
                    redact_next = true;
                } else {
                    words.push(format!("{prefix}:<redacted>"));
                }
            } else if let Some((prefix, rest)) = word.split_once('=') {
                words.push(if rest.is_empty() {
                    format!("{prefix}=")
                } else {
                    format!("{prefix}=<redacted>")
                });
                if rest.is_empty() {
                    redact_next = true;
                }
            } else {
                words.push(word.to_owned());
                redact_next = true;
            }
            continue;
        }
        if let Some(replaced) = redact_quoted_assignment(word, "auth")
            .or_else(|| redact_quoted_assignment(word, "token"))
        {
            words.push(replaced);
            continue;
        }
        if let Some(prefix) = assignment_prefix(word, "auth") {
            words.push(format!("{prefix}=<redacted>"));
            continue;
        }
        if let Some(prefix) = assignment_prefix(word, "token") {
            words.push(format!("{prefix}=<redacted>"));
            continue;
        }
        if lower.contains("127.0.0.1:8080")
            || lower.contains("localhost:8080")
            || lower.contains("[::1]:8080")
        {
            words.push("<cdp-endpoint>".to_owned());
            continue;
        }
        words.push(word.to_owned());
    }
    words.join(" ")
}

/// Redacts the value of `"key":"value"` while keeping the surrounding token.
fn redact_quoted_assignment(word: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = word.to_ascii_lowercase().find(&needle)?;
    let value = start + needle.len();
    let end = value + word[value..].find('"')?;
    Some(format!("{}<redacted>{}", &word[..value], &word[end..]))
}

/// Returns the text up to `key` (without the `=`) when the token sets that credential.
fn assignment_prefix<'a>(word: &'a str, key: &str) -> Option<&'a str> {
    let lower = word.to_ascii_lowercase();
    let mut start = 0;
    while let Some(index) = lower[start..].find(key) {
        let absolute = start + index;
        let boundary = absolute == 0
            || lower
                .as_bytes()
                .get(absolute - 1)
                .is_none_or(|byte| !byte.is_ascii_alphanumeric());
        let after = absolute + key.len();
        if boundary && lower.as_bytes().get(after) == Some(&b'=') {
            return Some(&word[..after]);
        }
        start = after;
    }
    None
}

fn run_steam_preflight(
    home: Option<PathBuf>,
    enable: bool,
    disable: bool,
    json: bool,
) -> Result<(), UpdateError> {
    if rustix::process::geteuid().as_raw() == 0 {
        return Err(UpdateError::SteamIntegration(
            "run `steam-preflight` as the desktop user, not root; root cannot create or own the user's CEF marker"
                .to_owned(),
        ));
    }
    let home = home
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .ok_or_else(|| {
            UpdateError::SteamIntegration(
                "no Steam home was given and HOME is not set; pass --home".to_owned(),
            )
        })?;
    let prerequisite = inspect_steam_prerequisite(&home);
    let (action, detail) = if enable {
        match enable_marker(&home)? {
            zerodeck_updater::MarkerChange::Created(provenance) => (
                "created",
                format!(
                    "{} (recorded in the user's state directory)",
                    provenance.path.display()
                ),
            ),
            zerodeck_updater::MarkerChange::Unchanged => (
                "unchanged",
                "the marker or a reachable debugger is already present".to_owned(),
            ),
            zerodeck_updater::MarkerChange::Retained(reason) => ("retained", reason),
            zerodeck_updater::MarkerChange::Removed => ("removed", String::new()),
        }
    } else if disable {
        match disable_marker(&home)? {
            zerodeck_updater::MarkerChange::Removed => {
                ("removed", "ZeroDeck-created marker removed".to_owned())
            }
            zerodeck_updater::MarkerChange::Retained(reason) => ("retained", reason),
            zerodeck_updater::MarkerChange::Unchanged => ("unchanged", String::new()),
            zerodeck_updater::MarkerChange::Created(_) => ("created", String::new()),
        }
    } else {
        let detail = match prerequisite {
            zerodeck_updater::SteamPrerequisite::DebuggerReachable => {
                "the loopback debugger already answers; no marker is needed"
            }
            zerodeck_updater::SteamPrerequisite::MarkerPresent => {
                "the marker exists; fully restart Steam if the debugger is unreachable"
            }
            zerodeck_updater::SteamPrerequisite::MarkerInvalid => {
                "the marker path exists but is not a regular file; inspect it before enabling CEF debugging"
            }
            zerodeck_updater::SteamPrerequisite::MarkerAbsent => {
                "Steam is running and the marker is absent; enabling it requires a Steam restart"
            }
            zerodeck_updater::SteamPrerequisite::SteamNotRunning => {
                "the marker is absent; start Steam once before enabling it"
            }
            zerodeck_updater::SteamPrerequisite::Ambiguous => {
                "more than one Steam root exists; refusing to guess"
            }
            zerodeck_updater::SteamPrerequisite::Unknown => "no native Steam root was found",
        };
        ("observed", detail.to_owned())
    };
    if json {
        println!(
            "{}",
            serde_json::json!({
                "schema": 1,
                "action": action,
                "prerequisite": prerequisite.as_str(),
                "detail": detail,
            })
        );
    } else {
        println!("steam debugging: {} · {}", prerequisite.as_str(), detail);
        if action == "created" {
            println!(
                "Quit Steam completely and start it again (or reboot) before reopening the panel."
            );
        }
    }
    Ok(())
}

async fn run_doctor_command(
    root: &Path,
    ready_url: &str,
    systemd_dir: &Path,
    plugin_root: &Path,
    steam_home: &Path,
    json: bool,
) -> Result<(), UpdateError> {
    let report = run_doctor(DoctorOptions {
        root: root.to_path_buf(),
        ready_url: ready_url.to_owned(),
        systemd_dir: systemd_dir.to_path_buf(),
        plugins_dir: plugin_root.join("plugins"),
        steam_home: steam_home.to_path_buf(),
        timeout: Duration::from_secs(2),
    })
    .await;
    if json {
        println!("{}", report.render_json());
    } else {
        print!("{}", report.render());
    }
    if report.is_healthy() {
        Ok(())
    } else {
        Err(UpdateError::DoctorFailed {
            failures: report.failures(),
        })
    }
}

fn run_backup_command(homebrew: &Path, output: &Path) -> Result<(), UpdateError> {
    let outcome = create_backup(homebrew, output)?;
    println!(
        "backup: path={} sha256={} bytes={}",
        outcome.path.display(),
        outcome.sha256,
        outcome.bytes
    );
    Ok(())
}

async fn run_restore_command(
    root: &Path,
    homebrew: &Path,
    archive: &Path,
    sha256: &str,
) -> Result<(), UpdateError> {
    // Restoring while the daemon runs would race its writes to the same trees.
    let store = GenerationStore::new(root)?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let service = managed_service()?;
    if service.is_active().await? {
        return Err(UpdateError::RestoreRefused(
            "stop the managed service before restoring plugin data".to_owned(),
        ));
    }
    let outcome = restore_backup(homebrew, archive, sha256, restore_owner(homebrew))?;
    println!("restored: roots={}", outcome.replaced.join(","));
    Ok(())
}

/// As root, restored trees inherit the host user that owns the existing data, not root.
fn restore_owner(homebrew: &Path) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;

    if zerodeck_platform::current_process_identity().euid != 0 {
        return None;
    }
    ["data", "settings"]
        .iter()
        .find_map(|root| {
            fs::symlink_metadata(homebrew.join(root))
                .ok()
                .filter(|meta| meta.file_type().is_dir())
        })
        .or_else(|| fs::symlink_metadata(homebrew).ok())
        .map(|meta| (meta.uid(), meta.gid()))
}

async fn run_apply(root: &Path) -> Result<(), UpdateError> {
    apply_waiting_for_lock(root, APPLY_LOCK_WAIT).await
}

/// Runs the pending apply, retrying while another maintenance operation holds the lock.
///
/// When the lock stays busy past `lock_wait` the request is discarded and the failure is final: a
/// request left in the single slot would make every later `upgrade` answer "request pending" and
/// nothing would ever consume it.
async fn apply_waiting_for_lock(root: &Path, lock_wait: Duration) -> Result<(), UpdateError> {
    let (store, state, service) = open_runtime(root)?;
    let catalog = Catalog::open_offline(root)?;
    let deadline = Instant::now() + lock_wait;
    loop {
        match apply_pending(&store, &state, &catalog, &service).await {
            Err(UpdateError::Busy) if Instant::now() < deadline => {
                tokio::time::sleep(APPLY_LOCK_POLL).await;
            }
            Err(UpdateError::Busy) => {
                ApplyRequestStore::for_state(&state).remove()?;
                return Err(UpdateError::ActivationFailed(format!(
                    "another maintenance operation held the update lock for {}s; the request was \
                     discarded, rerun `zerodeckctl upgrade`",
                    lock_wait.as_secs()
                )));
            }
            result => {
                result?;
                break;
            }
        }
    }
    println!("{}", summary_line(&state.read()?));
    Ok(())
}

async fn start_apply_and_report(
    state: &StateStore,
    expected: &zerodeck_updater::GenerationId,
) -> Result<(), UpdateError> {
    let requests = ApplyRequestStore::for_state(state);
    let systemctl = std::env::var("ZERODECK_SYSTEMCTL").unwrap_or_else(|_| "systemctl".to_owned());
    let mut command = tokio::process::Command::new(systemctl);
    command
        .args(["start", "--wait", "--", APPLY_UNIT])
        .kill_on_drop(true);
    // `--wait` returns once the unit, including its `ExecStopPost` recovery, has finished, and the
    // unit's own `TimeoutStartSec` bounds that: no client-side timeout or polling is needed.
    let systemctl_reason = match command.output().await {
        Ok(output) if output.status.success() => None,
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Some(format!(
                "apply unit exited with {}: {stderr}",
                output.status
            ))
        }
        Err(error) => Some(format!("cannot start {APPLY_UNIT}: {error}")),
    };

    let persisted = state.read()?;
    let request_pending = requests.read_optional()?.is_some();
    if persisted.pending.is_none() && !request_pending {
        if persisted.is_confirmed(expected) {
            println!("zerodeckctl: activated {expected}");
            return Ok(());
        }
        let reason = persisted
            .last_error
            .or(systemctl_reason)
            .unwrap_or_else(|| {
                "apply completed without confirming the requested generation".to_owned()
            });
        return Err(UpdateError::ActivationFailed(reason));
    }
    Err(UpdateError::ActivationFailed(
        persisted
            .last_error
            .or(systemctl_reason)
            .unwrap_or_else(|| format!("{APPLY_UNIT} finished without reconciling {expected}")),
    ))
}

fn exec_current(root: &Path) -> Result<(), UpdateError> {
    let store = GenerationStore::new(root)?;
    // Ordering alone does not stop systemd from starting the daemon after a failed or skipped
    // boot recovery. Refuse to exec unless disk reconciliation completed for this kernel boot.
    BootRecoveryMarker::verify(&store)?;
    let generation = store.current()?.ok_or(UpdateError::NoActiveGeneration)?;
    let layout = store.verify_generation(&generation)?;
    let mut command = std::process::Command::new(layout.binary());
    command
        .arg("--managed-generation")
        .arg(layout.root())
        .env_remove("PYTHONPATH")
        .env_remove("ZERODECK_FRONTEND_DIR");

    let error = command.exec();
    Err(UpdateError::Io {
        path: layout.binary().to_path_buf(),
        source: error,
    })
}

fn installed_release(store: &GenerationStore) -> Option<(Version, zerodeck_updater::GenerationId)> {
    let generation = match store.current_reference() {
        Ok(Some(generation)) => generation,
        Ok(None) => return None,
        Err(_) => {
            eprintln!(
                "zerodeckctl: warning: the active generation reference is unreadable; treating \
                 the installed version as unknown"
            );
            return None;
        }
    };
    if let Ok(layout) = store.verify_generation(&generation) {
        Some((layout.release().version().clone(), generation))
    } else {
        eprintln!(
            "zerodeckctl: warning: active generation {generation} is corrupt or incomplete; \
             treating the installed version as unknown"
        );
        None
    }
}

fn status_unavailable(_error: UpdateError) -> UpdateError {
    UpdateError::ActivationFailed("status is unavailable".to_owned())
}

fn redact_status_text(value: &str, root: &Path) -> String {
    let root_text = root.to_string_lossy();
    let replaced = value.replace(&*root_text, "<root>");
    replaced
        .split_whitespace()
        .map(|token| {
            if looks_like_path(token) {
                "<path>".to_owned()
            } else {
                token.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn looks_like_path(token: &str) -> bool {
    let token = token.trim_matches(|character: char| {
        matches!(
            character,
            '`' | '\'' | '"' | ':' | ',' | ';' | '(' | ')' | '[' | ']'
        )
    });
    token.starts_with('/')
        || token.starts_with("./")
        || token.starts_with("../")
        || token.starts_with("~/")
        || token.starts_with("<root>")
}

async fn run_adopt_plugin(root: &Path, request: AdoptPluginRequest) -> Result<(), UpdateError> {
    // The exclusive lock serializes adoption with update, rollback and activation.
    let store = GenerationStore::new(root)?;
    let _guard = acquire_maintenance_exclusive(&store)?;
    let service = managed_service()?;
    let active = service.is_active().await?;
    let outcome = adopt_plugin(&request, Some(root), active)?;
    println!(
        "adopted: name={} directory={} sha256={} replaced={}",
        outcome.name, outcome.directory, outcome.sha256, outcome.replaced
    );
    Ok(())
}

fn open_runtime(root: &Path) -> Result<(GenerationStore, StateStore, SystemdService), UpdateError> {
    let store = GenerationStore::new(root)?;
    let state = state_store(root);
    let persisted = state.read()?;
    enforce_min_controller(&persisted)?;
    let service = managed_service()?;
    Ok((store, state, service))
}

fn digest_bytes(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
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
        let read =
            std::io::Read::read(&mut file, &mut buffer).map_err(|source| UpdateError::Io {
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

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn state_store(root: &Path) -> StateStore {
    StateStore::new(root.join("state/update.json"))
}

fn managed_service() -> Result<SystemdService, UpdateError> {
    let endpoint =
        std::env::var("ZERODECK_READY_URL").unwrap_or_else(|_| DEFAULT_READY_URL.to_owned());
    let url = Url::parse(&endpoint).map_err(|error| UpdateError::InvalidReadyEndpoint {
        endpoint: endpoint.clone(),
        reason: error.to_string(),
    })?;
    let systemctl = std::env::var("ZERODECK_SYSTEMCTL")
        .map_or_else(|_| PathBuf::from("systemctl"), PathBuf::from);
    Ok(SystemdService::with_systemctl(
        DAEMON_UNIT,
        url,
        std::sync::Arc::new(TokioSystemctl::with_binary(systemctl)),
    ))
}

/// Looks `name` up in the environment first, then in the installer's `update.env`.
///
/// `ZERODECK_UPDATE_ENV_FILE` lets tests point at an isolated file, so a suite on a machine with a
/// real installation produces the same result as the clean CI container.
fn update_setting(name: &'static str) -> Result<String, UpdateError> {
    if let Ok(value) = std::env::var(name) {
        return Ok(value);
    }
    let path = std::env::var_os("ZERODECK_UPDATE_ENV_FILE")
        .map_or_else(|| PathBuf::from(UPDATE_ENV_FILE), PathBuf::from);
    fs::read_to_string(path)
        .ok()
        .and_then(|contents| env_file_value(&contents, name))
        .ok_or(UpdateError::MissingEnvironment(name))
}

/// Extracts `name` from `KEY=VALUE` lines, ignoring comments and blank lines.
fn env_file_value(contents: &str, name: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        (key.trim() == name && !value.trim().is_empty()).then(|| value.trim().to_owned())
    })
}

fn environment_url(name: &'static str) -> Result<Url, UpdateError> {
    let value = update_setting(name)?;
    Url::parse(&value).map_err(|error| UpdateError::InvalidEnvironmentUrl {
        name,
        reason: error.to_string(),
    })
}

fn enforce_min_controller(persisted: &zerodeck_updater::UpdateState) -> Result<(), UpdateError> {
    if let Some(host) = &persisted.host
        && crate_version() < host.min_controller
    {
        return Err(UpdateError::UpdaterTooOld {
            required: host.min_controller.clone(),
            current: crate_version(),
        });
    }
    Ok(())
}

fn crate_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("workspace version is SemVer")
}

/// One machine-readable report for `zerodeckctl update --check-only --json`.
///
/// The serialized object always carries a `kind` discriminator; every path that reports a channel
/// check also carries `channel` and `available` (`{version, digest, build_id}` or `null`):
///
/// - `available`: `{"kind":"available","channel":"stable","available":{"version":"...","digest":"...","build_id":"..."}}`
/// - `unavailable`: `{"kind":"unavailable","channel":"stable","available":null}`
/// - `pinned`: `{"kind":"pinned","pinned":"...","build_id":"...","available":null}`
/// - `preview`: `{"kind":"preview","preview":{...},"available":{...}}` (the nested `available`
///   summary never repeats a `kind`)
/// - `error`: `{"kind":"error","channel":"stable","available":null,"error":"..."}` or, when a
///   preview is active, `{"kind":"error","preview":{...},"available":null,"error":"..."}`
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum UpdateCheckReport {
    Available {
        channel: &'static str,
        available: ReleaseSummaryJson,
    },
    Unavailable {
        channel: &'static str,
        available: Option<ReleaseSummaryJson>,
    },
    Pinned {
        pinned: String,
        build_id: String,
        available: Option<ReleaseSummaryJson>,
    },
    Preview {
        preview: serde_json::Value,
        available: Option<ReleaseSummaryJson>,
    },
    Error {
        #[serde(skip_serializing_if = "Option::is_none")]
        channel: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        preview: Option<serde_json::Value>,
        available: Option<ReleaseSummaryJson>,
        error: String,
    },
}

impl UpdateCheckReport {
    fn error(
        channel: Option<&'static str>,
        preview: Option<serde_json::Value>,
        error: String,
    ) -> Self {
        Self::Error {
            channel,
            preview,
            available: None,
            error,
        }
    }
}

#[derive(Debug, Serialize)]
struct ReleaseSummaryJson {
    version: String,
    digest: String,
    build_id: String,
}

impl ReleaseSummaryJson {
    fn from_release(release: &AuthorizedRelease) -> Self {
        Self {
            version: release.version.to_string(),
            digest: release.digest.to_string(),
            build_id: release.build_id.clone(),
        }
    }
}

fn print_update_check_report(report: &UpdateCheckReport) -> Result<(), UpdateError> {
    println!("{}", serde_json::to_string(report)?);
    Ok(())
}

fn preview_json(preview: &zerodeck_updater::PreviewSession) -> serde_json::Value {
    serde_json::json!({
        "pr": preview.pr,
        "version": preview.version,
        "build_id": preview.build_id,
        "digest": preview.digest,
        "scope": preview.scope.as_str(),
        "expires": preview.expires,
    })
}

fn print_release(label: &str, release: &AuthorizedRelease) {
    println!(
        "{label}: {} {} {} ({})",
        release.version,
        release.digest,
        release.build_id,
        channel_name(release.channel)
    );
}

fn print_no_update_message(catalog: &Catalog, policy: &SelectionPolicy, channel: Channel) {
    if let Some((version, required)) = catalog.updater_requirement(policy) {
        println!(
            "zerodeckctl: {} release {} requires zerodeckctl >= {} (current {}); re-run the installer to update zerodeckctl",
            channel_name(channel),
            version,
            required,
            policy.updater_version
        );
    } else {
        println!(
            "zerodeckctl: no newer {} release is available",
            channel_name(channel)
        );
    }
}

fn summary_line(state: &zerodeck_updater::UpdateState) -> String {
    format!(
        "result: {} error: {}\n",
        state.last_result.as_deref().unwrap_or("none"),
        state.last_error.as_deref().unwrap_or("none")
    )
}

fn channel_name(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "stable",
        Channel::Beta => "beta",
        Channel::Testing => "testing",
    }
}

fn phase_name(phase: zerodeck_updater::TransactionPhase) -> &'static str {
    match phase {
        zerodeck_updater::TransactionPhase::Prepared => "prepared",
        zerodeck_updater::TransactionPhase::Journaled => "journaled",
        zerodeck_updater::TransactionPhase::Committing => "committing",
        zerodeck_updater::TransactionPhase::Stopped => "stopped",
        zerodeck_updater::TransactionPhase::Switched => "switched",
        zerodeck_updater::TransactionPhase::Verifying => "verifying",
        zerodeck_updater::TransactionPhase::Confirmed => "confirmed",
        zerodeck_updater::TransactionPhase::Reverting => "reverting",
    }
}

fn apply_kind_name(kind: zerodeck_updater::ApplyKind) -> &'static str {
    match kind {
        zerodeck_updater::ApplyKind::Upgrade => "upgrade",
        zerodeck_updater::ApplyKind::Rollback => "rollback",
        zerodeck_updater::ApplyKind::Preview => "preview",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn env_file_value_reads_keys_and_skips_comments() {
        let contents = "# generated\nZERODECK_UPDATE_TRUSTED_ROOT=/etc/zerodeck/trusted-root.json\n\nOTHER=1\nEMPTY=\n";
        assert_eq!(
            super::env_file_value(contents, "ZERODECK_UPDATE_TRUSTED_ROOT").as_deref(),
            Some("/etc/zerodeck/trusted-root.json")
        );
        assert_eq!(super::env_file_value(contents, "EMPTY"), None);
        assert_eq!(super::env_file_value(contents, "MISSING"), None);
    }

    #[test]
    fn exact_switch_accepts_plain_and_v_prefixed_semver() {
        use zerodeck_protocol::{AdminAction, ReleaseTarget};

        for version in ["0.1.8", "v0.1.8"] {
            let action = super::parse_admin_action("switch", &[version.to_owned()], false)
                .expect("exact version");
            assert_eq!(
                action,
                AdminAction::Switch {
                    target: ReleaseTarget::ExactVersion {
                        version: version.to_owned()
                    }
                }
            );
        }
        assert!(super::parse_admin_action("switch", &["not-a-version".to_owned()], false).is_err());
    }

    use std::time::Duration;

    use super::apply_waiting_for_lock;
    use super::{EXIT_REQUIRES_START, exit_code};
    use zerodeck_updater::UpdateError;

    #[test]
    fn log_lines_redact_credentials_and_cdp_endpoints() {
        let line = "zerodeckd: GET /cef/status?auth=deadbeef X-Decky-Auth: abc123 \
                    token=supersecret Authorization: Bearer topsecret Authorization:Bearer compactsecret \
                    bearer=bearersecret {\"auth\":\"jsonsecret\",\"ok\":true} http://127.0.0.1:8080/json";
        let redacted = super::redact_log_line(line);
        for secret in [
            "deadbeef",
            "abc123",
            "supersecret",
            "topsecret",
            "compactsecret",
            "bearersecret",
            "jsonsecret",
        ] {
            assert!(!redacted.contains(secret), "leaked {secret}: {redacted}");
        }
        assert!(
            !redacted.contains("127.0.0.1:8080"),
            "leaked CDP: {redacted}"
        );
        assert!(
            redacted.contains("/cef/status"),
            "dropped the diagnostic: {redacted}"
        );
        assert!(
            redacted.contains("<redacted>"),
            "did not mark redaction: {redacted}"
        );
        assert!(
            redacted.contains("<cdp-endpoint>"),
            "did not mark CDP: {redacted}"
        );
    }

    #[test]
    fn qam_runtime_view_accepts_the_daemon_payload_and_clears_pending() {
        let daemon = zerodeck_protocol::QamRuntimeStatus {
            schema: 1,
            pid: std::process::id(),
            daemon_instance: "daemon-1".to_owned(),
            updated_at: 1_700_000_000,
            mode: Some("auto".to_owned()),
            desired: "auto".to_owned(),
            pending: false,
            surface: "native".to_owned(),
            phase: "ready".to_owned(),
            state: "active".to_owned(),
        };
        let runtime = serde_json::to_value(&daemon).expect("serialize daemon payload");
        let view = super::QamRuntimeView::from_runtime(Some(&runtime));
        assert!(view.reporting);
        assert_eq!(view.active_mode.as_deref(), Some("auto"));
        assert_eq!(view.state.as_deref(), Some("active"));
        assert_eq!(view.surface.as_deref(), Some("native"));
        assert_eq!(view.phase.as_deref(), Some("ready"));
        assert!(
            !view.pending(zerodeck_updater::QamMode::Auto),
            "a confirmed active mode from the daemon payload must not stay pending"
        );
    }

    #[test]
    fn qam_runtime_view_reports_live_mode_and_pending_state() {
        let runtime = serde_json::json!({
            "schema": 1,
            "pid": std::process::id(),
            "daemon_instance": "daemon-1",
            "updated_at": 1_700_000_000_u64,
            "mode": "auto",
            "state": "active",
            "surface": "native",
            "phase": "ready",
        });
        let view = super::QamRuntimeView::from_runtime(Some(&runtime));
        assert!(view.reporting);
        assert_eq!(view.active_mode.as_deref(), Some("auto"));
        assert_eq!(view.surface.as_deref(), Some("native"));
        assert!(!view.pending(zerodeck_updater::QamMode::Auto));
        assert!(view.pending(zerodeck_updater::QamMode::Off));

        let bootstrapping = serde_json::json!({
            "schema": 1,
            "pid": std::process::id(),
            "mode": "auto",
            "state": "bootstrapping",
        });
        let view = super::QamRuntimeView::from_runtime(Some(&bootstrapping));
        assert!(view.reporting);
        assert!(view.pending(zerodeck_updater::QamMode::Auto));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn qam_runtime_view_treats_a_dead_daemon_pid_as_not_reporting() {
        let runtime = serde_json::json!({
            "schema": 1,
            "pid": u32::MAX,
            "daemon_instance": "daemon-1",
            "updated_at": 1_700_000_000_u64,
            "mode": "auto",
            "state": "active",
            "surface": "native",
            "phase": "ready",
        });
        let view = super::QamRuntimeView::from_runtime(Some(&runtime));
        assert!(!view.reporting);
        assert!(view.active_mode.is_none());
        assert!(view.surface.is_none());
        assert!(view.pending(zerodeck_updater::QamMode::Auto));

        let without_pid = serde_json::json!({"mode": "auto", "state": "active"});
        let view = super::QamRuntimeView::from_runtime(Some(&without_pid));
        assert!(!view.reporting);
        assert!(view.pending(zerodeck_updater::QamMode::Auto));
    }

    #[test]
    fn requires_start_has_a_distinct_exit_code() {
        assert_eq!(exit_code(&UpdateError::StartRequired), EXIT_REQUIRES_START);
        assert_eq!(EXIT_REQUIRES_START, 75);
        assert_eq!(exit_code(&UpdateError::Busy), 1);
    }

    #[tokio::test]
    async fn apply_discards_its_request_when_the_lock_stays_busy() {
        use zerodeck_updater::{
            ApplyRequest, ApplyRequestStore, GenerationId, GenerationStore,
            acquire_maintenance_exclusive,
        };

        let root = std::env::temp_dir().join(format!("zerodeckctl-busy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("create root");
        let store = GenerationStore::new(&root).expect("open store");
        let target = GenerationId::new("a".repeat(64)).expect("id");
        let requests = ApplyRequestStore::for_state(&super::state_store(&root));
        requests
            .enqueue(&ApplyRequest::rollback(target, None))
            .expect("enqueue");
        let _held = acquire_maintenance_exclusive(&store).expect("hold the lock");

        let error = apply_waiting_for_lock(&root, Duration::from_millis(300))
            .await
            .expect_err("a busy lock must fail");

        assert!(matches!(
            error,
            zerodeck_updater::UpdateError::ActivationFailed(_)
        ));
        assert!(requests.read_optional().expect("read").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn preview_stage_requires_an_explicit_archive() {
        use clap::Parser as _;

        let parsed = super::Cli::try_parse_from([
            "zerodeckctl",
            "preview",
            "stage",
            "--descriptor",
            "preview.json",
            "--signature",
            "preview.json.sig",
            "--archive",
            "managed.tar.gz",
            "--check",
        ])
        .expect("parse preview stage");
        assert!(matches!(
            parsed.command,
            super::Command::Preview {
                command: super::PreviewCommand::Stage {
                    check: true,
                    yes: false,
                    ..
                }
            }
        ));
    }

    #[test]
    fn status_json_is_explicit_opt_in() {
        use clap::Parser as _;

        let text = super::Cli::try_parse_from(["zerodeckctl", "status"]).expect("parse status");
        assert!(matches!(
            text.command,
            super::Command::Status { json: false }
        ));
        let json =
            super::Cli::try_parse_from(["zerodeckctl", "status", "--json"]).expect("parse json");
        assert!(matches!(
            json.command,
            super::Command::Status { json: true }
        ));
    }

    #[test]
    fn admin_handoff_commands_accept_the_documented_plan_flag() {
        use clap::Parser as _;

        let id = "11111111-1111-1111-1111-111111111111";
        for (command, expected) in [
            ("authorize", "authorize"),
            ("apply", "apply"),
            ("cancel", "cancel"),
        ] {
            let parsed =
                super::Cli::try_parse_from(["zerodeckctl", "admin", command, "--plan", id])
                    .unwrap_or_else(|error| panic!("parse {command}: {error}"));
            let super::Command::Admin {
                command: parsed_command,
            } = parsed.command
            else {
                panic!("unexpected command for {command}");
            };
            match (expected, parsed_command) {
                ("authorize", super::AdminCommand::Authorize { plan, .. })
                | ("apply", super::AdminCommand::Apply { plan, .. })
                | ("cancel", super::AdminCommand::Cancel { plan, .. }) => {
                    assert_eq!(plan.to_string(), id);
                }
                _ => panic!("unexpected admin command for {command}"),
            }
        }
        let parsed = super::Cli::try_parse_from([
            "zerodeckctl",
            "admin",
            "verify",
            "--plan",
            id,
            "--require-authorization",
        ])
        .expect("parse verify");
        assert!(matches!(
            parsed.command,
            super::Command::Admin {
                command: super::AdminCommand::Verify {
                    plan,
                    require_authorization: true,
                    ..
                }
            } if plan.to_string() == id
        ));
    }

    #[test]
    fn preview_show_defaults_to_the_opt_in_keyring() {
        use clap::Parser as _;
        use std::path::PathBuf;

        let parsed = super::Cli::try_parse_from([
            "zerodeckctl",
            "preview",
            "show",
            "--descriptor",
            "preview.json",
            "--signature",
            "preview.json.sig",
        ])
        .expect("parse preview show");
        match parsed.command {
            super::Command::Preview {
                command: super::PreviewCommand::Show { keys, archive, .. },
            } => {
                assert_eq!(keys, PathBuf::from("/etc/zerodeck/preview-root.json"));
                assert!(archive.is_none());
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn journal_arguments_are_fixed_and_bounded() {
        assert_eq!(
            super::journal_arguments(false, 50),
            vec![
                "--unit",
                "zerodeck.service",
                "--unit",
                "zerodeck-apply.service",
                "--unit",
                "zerodeck-admin.service",
                "--unit",
                "zerodeck-recovery.service",
                "--no-pager",
                "--lines",
                "50"
            ]
        );
        assert!(super::journal_arguments(true, 5).ends_with(&["--follow".to_owned()]));
    }

    #[test]
    fn completion_scripts_use_the_public_name() {
        use clap::CommandFactory as _;

        let mut command = super::Cli::command().name("zerodeck");
        let mut buffer = Vec::new();
        clap_complete::generate(
            clap_complete::Shell::Bash,
            &mut command,
            "zerodeck",
            &mut buffer,
        );
        let text = String::from_utf8(buffer).expect("utf8");
        assert!(text.contains("zerodeck"), "{text}");
    }

    #[test]
    fn the_public_link_shows_the_invoked_name() {
        use clap::CommandFactory as _;

        let help = super::Cli::command()
            .name("zerodeck")
            .render_help()
            .to_string();
        assert!(help.contains("zerodeck"), "{help}");
        assert!(!help.contains("zerodeckctl"), "{help}");
    }

    #[test]
    fn update_apply_and_check_only_conflict() {
        use clap::Parser as _;

        let parsed =
            super::Cli::try_parse_from(["zerodeckctl", "update", "--apply", "--check-only"]);
        assert!(parsed.is_err());
    }

    #[test]
    fn update_apply_rejects_a_request_for_another_generation() {
        use zerodeck_updater::{ApplyRequest, GenerationId};

        let staged = GenerationId::new("a".repeat(64)).expect("staged");
        let other = GenerationId::new("b".repeat(64)).expect("other");
        let request = ApplyRequest::rollback(other, None);
        let error = super::ensure_request_matches(&request, &staged)
            .expect_err("a different generation must be refused");
        assert!(matches!(
            error,
            zerodeck_updater::UpdateError::ActivationFailed(_)
        ));
    }

    #[test]
    fn update_apply_discards_a_mismatched_request() {
        use zerodeck_updater::{ApplyRequest, ApplyRequestStore, GenerationId};

        let root =
            std::env::temp_dir().join(format!("zerodeck-apply-slot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("state")).expect("state dir");
        let state = super::state_store(&root);
        let requests = ApplyRequestStore::for_state(&state);
        let expected = GenerationId::new("d".repeat(64)).expect("expected");
        let other = GenerationId::new("e".repeat(64)).expect("other");
        let request = ApplyRequest::rollback(other, None);
        requests.enqueue(&request).expect("enqueue");
        let error = super::ensure_request_matches_or_discard(&state, &request, &expected)
            .expect_err("mismatch must fail");
        assert!(matches!(
            error,
            zerodeck_updater::UpdateError::ActivationFailed(_)
        ));
        assert!(requests.read_optional().expect("read").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn update_apply_accepts_the_request_it_staged() {
        use zerodeck_updater::{ApplyRequest, GenerationId};

        let staged = GenerationId::new("c".repeat(64)).expect("staged");
        let request = ApplyRequest::rollback(staged.clone(), None);
        super::ensure_request_matches(&request, &staged).expect("matching generation");
    }

    #[test]
    fn removing_a_desktop_link_is_idempotent_when_the_home_is_already_gone() {
        let home =
            std::env::temp_dir().join(format!("zerodeck-missing-home-{}", uuid::Uuid::new_v4()));
        let root =
            std::env::temp_dir().join(format!("zerodeck-missing-root-{}", uuid::Uuid::new_v4()));
        super::remove_desktop_link(&home, &root).expect("missing home is a no-op");
    }

    #[test]
    fn preview_digest_binding_is_explicit_and_required_when_supplied() {
        let path =
            std::env::temp_dir().join(format!("zerodeck-preview-digest-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"descriptor").expect("write descriptor");
        let actual = super::digest_bytes(b"descriptor");
        super::check_preview_digest(&path, Some(&actual)).expect("matching digest");
        let error = super::check_preview_digest(&path, Some(&"0".repeat(64)))
            .expect_err("a changed descriptor must fail closed");
        assert!(matches!(
            error,
            zerodeck_updater::UpdateError::PreviewRejected(_)
        ));
        super::check_preview_digest(&path, None).expect("unbound direct CLI use");
        let _ = std::fs::remove_file(path);
    }
}
