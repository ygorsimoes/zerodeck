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
    /// Print the installed, staged and pending state.
    Status,
    /// Verify the signed catalog and stage an available update.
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
    },
    /// Restore the retained rollback generation.
    Rollback,
    /// Check the installation and report repair guidance.
    Repair,
    /// Print read-only diagnostics.
    Doctor,
    /// Show bounded service logs.
    Logs {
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

fn repair(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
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
    let args = vec![
        "install".to_owned(),
        "--yes".to_owned(),
        "--force-reinstall".to_owned(),
        "--root".to_owned(),
        cli.root.display().to_string(),
        "--keys".to_owned(),
        "/etc/zerodeck/trusted-root.json".to_owned(),
    ];
    let mut command = if zerodeck_platform::current_process_identity().euid == 0 {
        Command::new(&installer)
    } else {
        let mut command = Command::new("sudo");
        command.arg(&installer);
        command
    };
    command.args(&args);
    let status = command.status()?;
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

#[allow(clippy::too_many_lines)]
fn run(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Vec::new();
    let mut mutating = false;
    match &cli.command {
        CommandKind::Completions { shell } => {
            let mut command = Cli::command().name("zerodeck");
            clap_complete::generate(*shell, &mut command, "zerodeck", &mut std::io::stdout());
            return Ok(());
        }
        CommandKind::Status => args.push("status".to_owned()),
        CommandKind::Update { channel } => {
            // Public `update` is advisory only; `upgrade` performs the one-shot update.
            args.push("update".to_owned());
            args.push("--check-only".to_owned());
            args.push("--read-only".to_owned());
            if cli.json {
                args.push("--json".to_owned());
            }
            if let Some(channel) = channel {
                args.extend(["--channel".to_owned(), channel.clone()]);
            }
        }
        CommandKind::Upgrade { channel } => {
            mutating = true;
            args.extend([
                "update".to_owned(),
                "--apply".to_owned(),
                "--start".to_owned(),
            ]);
            if let Some(channel) = channel {
                args.extend(["--channel".to_owned(), channel.clone()]);
            }
        }
        CommandKind::Switch { target } => {
            mutating = true;
            args.push("switch".to_owned());
            args.extend(target.iter().cloned());
            args.push("--start".to_owned());
        }
        CommandKind::Rollback => {
            mutating = true;
            args.push("rollback".to_owned());
        }
        CommandKind::Repair => {
            return repair(cli);
        }
        CommandKind::Doctor => args.push("doctor".to_owned()),
        CommandKind::Logs { follow, lines } => {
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
            mutating = true;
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
            mutating = true;
            args.extend(["uninstall".to_owned(), "--yes".to_owned()]);
        }
    }
    if cli.json
        && matches!(
            cli.command,
            CommandKind::Status | CommandKind::Doctor | CommandKind::Repair
        )
    {
        args.push("--json".to_owned());
    }
    args.push("--root".to_owned());
    args.push(cli.root.display().to_string());
    let program = if mutating && zerodeck_platform::current_process_identity().euid != 0 {
        "sudo".to_owned()
    } else {
        cli.controller.display().to_string()
    };
    let mut command = Command::new(&program);
    if program == "sudo" {
        command.arg(&cli.controller);
    }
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
