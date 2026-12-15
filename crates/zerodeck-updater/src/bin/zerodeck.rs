//! Public `zerodeck` command.
//!
//! The controller (`zerodeckctl`) owns the administrative semantics. This binary is the supported
//! user-facing surface: it maps commands, keeps stdout machine-readable, and requests sudo only for
//! commands that mutate the installation.

#![forbid(unsafe_code)]
#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Stdio};

use clap::{CommandFactory, Parser, Subcommand};

const DEFAULT_CONTROLLER: &str = "/home/.zerodeck/bin/zerodeckctl";
const DEFAULT_ROOT: &str = "/home/.zerodeck";

#[derive(Debug, Parser)]
#[command(name = "zerodeck", version, about = "ZeroDeck plugin loader")]
#[allow(clippy::struct_excessive_bools)]
struct Cli {
    /// Print machine-readable JSON where the command supports it.
    #[arg(long, global = true)]
    json: bool,
    /// Suppress human-oriented status lines.
    #[arg(long, global = true)]
    quiet: bool,
    /// Disable color in delegated output.
    #[arg(long, global = true)]
    no_color: bool,
    /// Verify without changing anything.
    #[arg(long, global = true)]
    check: bool,
    /// Assume yes for confirmations.
    #[arg(long, global = true)]
    yes: bool,
    /// Stay offline (no catalog or release download).
    #[arg(long, global = true)]
    offline: bool,
    /// Root-owned update root.
    #[arg(long, global = true, env = "ZERODECK_UPDATE_ROOT", default_value = DEFAULT_ROOT)]
    root: PathBuf,
    /// Controller executable.
    #[arg(long, global = true, env = "ZERODECK_CONTROLLER", default_value = DEFAULT_CONTROLLER)]
    controller: PathBuf,
    #[command(subcommand)]
    command: CommandKind,
}

#[derive(Debug, Subcommand)]
enum CommandKind {
    /// Inspect or change the native QAM mode.
    Qam {
        /// `status`, `off`, `auto` or `on`.
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(["status", "off", "auto", "on"]))]
        action: String,
    },
    /// Print the installed, staged and pending state.
    Status,
    /// Restart the installed daemon via systemd.
    Restart,
    /// Reset CEF safe mode using the local daemon.
    ResetCef,
    /// Check the signed catalog without staging an update.
    Update {
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["stable", "beta", "testing"]))]
        channel: Option<String>,
    },
    /// Activate the staged update.
    Upgrade {
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["stable", "beta", "testing"]))]
        channel: Option<String>,
    },
    /// Select stable, beta, back, an exact version or a preview.
    Switch {
        #[arg(required = true, num_args = 1..=2)]
        target: Vec<String>,
        /// Require a PR preview to have full scope.
        #[arg(long)]
        full: bool,
    },
    /// Restore the retained rollback generation.
    Rollback,
    /// Check the installation and report repair guidance.
    Repair,
    /// Print read-only diagnostics.
    Doctor,
    /// Show bounded service logs.
    Logs {
        /// Show the last desktop installation report.
        #[arg(long, conflicts_with = "follow")]
        install: bool,
        #[arg(long)]
        follow: bool,
        #[arg(long, default_value_t = 100)]
        lines: u16,
    },
    /// Export plugin settings and data.
    Backup {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, env = "UNPRIVILEGED_PATH", default_value = "/home/deck/homebrew")]
        homebrew: PathBuf,
    },
    /// Restore plugin settings and data.
    Restore {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long, env = "UNPRIVILEGED_PATH", default_value = "/home/deck/homebrew")]
        homebrew: PathBuf,
    },
    /// Remove the managed installation and keep user data.
    Uninstall,
    /// Print a shell completion script.
    Completions {
        #[arg(value_enum, default_value_t = clap_complete::Shell::Bash)]
        shell: clap_complete::Shell,
    },
}

fn config_dir() -> PathBuf {
    std::env::var("ZERODECK_CONFIG_DIR")
        .map_or_else(|_| PathBuf::from("/etc/zerodeck"), PathBuf::from)
}

fn update_env_value(name: &str) -> Option<String> {
    let contents = std::fs::read_to_string(config_dir().join("update.env")).ok()?;
    contents.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == name).then(|| value.trim().to_owned())
    })
}

fn repair(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let config_dir = config_dir();
    let installer = cli.controller.parent().map_or_else(
        || cli.root.join("bin/zerodeck-install"),
        |parent| parent.join("zerodeck-install"),
    );
    if !installer.is_file() {
        return Err(format!(
            "repair requires the pinned installer at {} (run install.sh --force-reinstall)",
            installer.display()
        )
        .into());
    }
    if !cli.check && !cli.yes {
        return Err(
            "repair reinstalls the currently installed build; rerun with --yes after reviewing              `zerodeck repair --check`"
                .into(),
        );
    }
    let mut args = vec![
        "install".to_owned(),
        "--force-reinstall".to_owned(),
        "--root".to_owned(),
        cli.root.display().to_string(),
        "--keys".to_owned(),
        config_dir.join("trusted-root.json").display().to_string(),
        "--config-dir".to_owned(),
        config_dir.display().to_string(),
    ];
    if cli.check {
        args.push("--check".to_owned());
    }
    if cli.yes {
        args.push("--yes".to_owned());
    }
    if let Some(metadata) = update_env_value("ZERODECK_UPDATE_METADATA_URL") {
        args.extend(["--metadata-url".to_owned(), metadata]);
    }
    if let Some(targets) = update_env_value("ZERODECK_UPDATE_TARGETS_URL") {
        args.extend(["--targets-url".to_owned(), targets]);
    }
    let mut command = if zerodeck_platform::current_process_identity().euid == 0 {
        Command::new(&installer)
    } else {
        let mut command = Command::new("sudo");
        if cli.no_color {
            command.arg("--preserve-env=NO_COLOR");
        }
        command.arg(&installer);
        command
    };
    command.args(&args);
    if cli.no_color {
        command.env("NO_COLOR", "1");
    }
    command.stdout(if cli.quiet && !cli.json {
        Stdio::null()
    } else {
        Stdio::inherit()
    });
    command.stderr(Stdio::inherit());
    let status = command.status()?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn supports_json(command: &CommandKind) -> bool {
    matches!(
        command,
        CommandKind::Status
            | CommandKind::Doctor
            | CommandKind::Update { .. }
            | CommandKind::Qam { .. }
    ) || matches!(command, CommandKind::Upgrade { .. })
}

fn supports_check(command: &CommandKind) -> bool {
    matches!(
        command,
        CommandKind::Update { .. }
            | CommandKind::Upgrade { .. }
            | CommandKind::Repair
            | CommandKind::Status
            | CommandKind::Doctor
            | CommandKind::Logs { .. }
            | CommandKind::Backup { .. }
            | CommandKind::Completions { .. }
    )
}

fn supports_offline(command: &CommandKind) -> bool {
    match command {
        CommandKind::Update { .. }
        | CommandKind::Status
        | CommandKind::Doctor
        | CommandKind::Logs { .. }
        | CommandKind::Rollback
        | CommandKind::Completions { .. } => true,
        CommandKind::Switch { target, .. } => target.as_slice() == ["back"],
        _ => false,
    }
}

fn needs_privilege(cli: &Cli) -> bool {
    match &cli.command {
        CommandKind::Update { .. }
        | CommandKind::Switch { .. }
        | CommandKind::Rollback
        | CommandKind::Restore { .. }
        | CommandKind::Uninstall
        | CommandKind::Qam { .. } => true,
        CommandKind::Upgrade { .. } => !cli.check,
        CommandKind::Restart
        | CommandKind::ResetCef
        | CommandKind::Repair
        | CommandKind::Status
        | CommandKind::Doctor
        | CommandKind::Logs { .. }
        | CommandKind::Backup { .. }
        | CommandKind::Completions { .. } => false,
    }
}

fn keeps_stdout(command: &CommandKind) -> bool {
    matches!(
        command,
        CommandKind::Status
            | CommandKind::Doctor
            | CommandKind::Logs { .. }
            | CommandKind::Backup { .. }
            | CommandKind::Completions { .. }
    )
}

#[allow(clippy::too_many_lines)]
fn run(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    if cli.json && !supports_json(&cli.command) {
        return Err("--json is not supported by this command".into());
    }
    if cli.check && !supports_check(&cli.command) {
        return Err("--check is not supported by this command; use `--help`".into());
    }
    if cli.offline && !supports_offline(&cli.command) {
        return Err("--offline is not supported by this command".into());
    }
    if matches!(cli.command, CommandKind::Upgrade { .. }) && cli.json && !cli.check {
        return Err("--json with `upgrade` requires --check".into());
    }
    let mut args = Vec::new();
    match &cli.command {
        CommandKind::Completions { shell } => {
            let mut command = Cli::command().name("zerodeck");
            clap_complete::generate(*shell, &mut command, "zerodeck", &mut std::io::stdout());
            return Ok(());
        }
        CommandKind::Qam { action } => {
            args.push("qam".to_owned());
            args.push(action.clone());
            if cli.json {
                args.push("--json".to_owned());
            }
        }
        CommandKind::Restart => {
            let mut command = if zerodeck_platform::current_process_identity().euid == 0 {
                Command::new("/usr/bin/systemctl")
            } else {
                let mut command = Command::new("sudo");
                command.args(["--", "/usr/bin/systemctl"]);
                command
            };
            if !command
                .args(["restart", "zerodeck.service"])
                .status()?
                .success()
            {
                return Err("daemon restart failed".into());
            }
            return Ok(());
        }
        CommandKind::ResetCef => {
            let endpoint = std::env::var("ZERODECK_READY_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:1337".to_owned());
            let base = url::Url::parse(&endpoint)?;
            let token_url = base.join("/auth/token")?;
            let reset_url = base.join("/cef/reset")?;
            let client = reqwest::blocking::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(5))
                .build()?;
            let token = client.get(token_url).send()?.error_for_status()?.text()?;
            let response = client
                .post(reset_url)
                .header("X-Decky-Auth", token.trim())
                .send()?
                .error_for_status()?;
            let result: serde_json::Value = serde_json::from_str(&response.text()?)?;
            if result.get("reset").and_then(serde_json::Value::as_bool) != Some(true) {
                return Err("CEF safe mode reset was not accepted by the daemon".into());
            }
            if !cli.quiet {
                println!("CEF safe mode reset: true");
            }
            return Ok(());
        }
        CommandKind::Status => {
            args.push("status".to_owned());
            if cli.json {
                args.push("--json".to_owned());
            }
        }
        CommandKind::Update { channel } => {
            // Public `update` is advisory only; `upgrade` performs the one-shot update.
            args.push("update".to_owned());
            args.push("--check-only".to_owned());
            args.push("--read-only".to_owned());
            if cli.offline {
                args.push("--offline".to_owned());
            }
            if cli.json {
                args.push("--json".to_owned());
            }
            if let Some(channel) = channel {
                args.extend(["--channel".to_owned(), channel.clone()]);
            }
        }
        CommandKind::Upgrade { channel } => {
            if cli.check {
                args.extend([
                    "update".to_owned(),
                    "--check-only".to_owned(),
                    "--read-only".to_owned(),
                ]);
                if cli.json {
                    args.push("--json".to_owned());
                }
            } else {
                args.extend([
                    "update".to_owned(),
                    "--apply".to_owned(),
                    "--start".to_owned(),
                ]);
            }
            if let Some(channel) = channel {
                args.extend(["--channel".to_owned(), channel.clone()]);
            }
        }
        CommandKind::Switch { target, full } => {
            args.push("switch".to_owned());
            args.extend(target.iter().cloned());
            args.push("--start".to_owned());
            if *full {
                args.push("--full".to_owned());
            }
        }
        CommandKind::Rollback => args.push("rollback".to_owned()),
        CommandKind::Repair => return repair(cli),
        CommandKind::Doctor => {
            args.push("doctor".to_owned());
            if cli.json {
                args.push("--json".to_owned());
            }
        }
        CommandKind::Logs {
            follow,
            lines,
            install,
        } => {
            if *install {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&zerodeck_updater::install_log::latest()?)?
                );
                return Ok(());
            }
            args.extend(["logs".to_owned(), "--lines".to_owned(), lines.to_string()]);
            if *follow {
                args.push("--follow".to_owned());
            }
        }
        CommandKind::Backup { output, homebrew } => {
            args.extend([
                "backup".to_owned(),
                "--output".to_owned(),
                output.display().to_string(),
                "--homebrew".to_owned(),
                homebrew.display().to_string(),
            ]);
        }
        CommandKind::Restore {
            archive,
            sha256,
            homebrew,
        } => {
            args.extend([
                "restore".to_owned(),
                "--archive".to_owned(),
                archive.display().to_string(),
                "--sha256".to_owned(),
                sha256.clone(),
                "--homebrew".to_owned(),
                homebrew.display().to_string(),
            ]);
        }
        CommandKind::Uninstall => {
            args.push("uninstall".to_owned());
            if cli.yes {
                args.push("--yes".to_owned());
            }
        }
    }
    args.push("--root".to_owned());
    args.push(cli.root.display().to_string());
    let program = if needs_privilege(cli) && zerodeck_platform::current_process_identity().euid != 0
    {
        "sudo".to_owned()
    } else {
        cli.controller.display().to_string()
    };
    let mut command = Command::new(&program);
    if program == "sudo" {
        if cli.no_color {
            command.arg("--preserve-env=NO_COLOR");
        }
        command.arg(&cli.controller);
    }
    command.args(&args);
    if cli.no_color {
        command.env("NO_COLOR", "1");
    }
    let suppress = cli.quiet && !cli.json && !keeps_stdout(&cli.command);
    command.stdout(if suppress {
        Stdio::null()
    } else {
        Stdio::inherit()
    });
    command.stderr(Stdio::inherit());
    let status = command.status().map_err(|source| {
        format!(
            "cannot run {}: {source}",
            if program == "sudo" {
                "sudo"
            } else {
                cli.controller.to_str().unwrap_or("controller")
            }
        )
    })?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(&cli) {
        eprintln!("zerodeck: {error}");
        std::process::exit(1);
    }
}
