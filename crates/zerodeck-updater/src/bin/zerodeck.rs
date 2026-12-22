//! Public `zerodeck` command.
//!
//! The controller (`zerodeckctl`) owns the administrative semantics. This binary is the supported
//! user-facing surface: it maps commands, keeps stdout machine-readable, and requests sudo for
//! commands that read root-owned state or mutate the installation.

#![forbid(unsafe_code)]
#![cfg(unix)]

use std::io::{IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use clap::{CommandFactory, Parser, Subcommand};
use zerodeck_tui::model::{Action, DoctorReport, Load, QamStatus, Status};
use zerodeck_tui::run::{Backend, LoadSender, LoadTargets, LoadUpdate};
use zerodeck_tui::{App, Theme};

const DEFAULT_CONTROLLER: &str = "/home/.zerodeck/bin/zerodeckctl";
const DEFAULT_ROOT: &str = "/home/.zerodeck";
/// Upper bound for automatic dashboard reads (`status`, `doctor`, `logs`).
const DASHBOARD_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Parser)]
#[command(name = "zerodeck", version, about = "ZeroDeck plugin loader")]
#[allow(clippy::struct_excessive_bools)]
struct Cli {
    /// Print machine-readable JSON where supported (`status`, `doctor`, `update`, `upgrade --check`, `qam`).
    #[arg(long, global = true)]
    json: bool,
    /// Suppress human-oriented status lines; JSON output is preserved.
    #[arg(long, global = true)]
    quiet: bool,
    /// Disable color in delegated output.
    #[arg(long, global = true)]
    no_color: bool,
    /// Verify only (supported by `update`, `upgrade` and `repair`).
    #[arg(long, global = true)]
    check: bool,
    /// Assume yes for confirmations.
    #[arg(long, global = true)]
    yes: bool,
    /// Stay offline (supported by `update`, `status`, `doctor`, `logs`, `rollback`, `completions` and `switch back`).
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
    /// Check the signed catalog without staging an update (advisory/read-only).
    Update {
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["stable", "beta", "testing"]))]
        channel: Option<String>,
        /// Accepted for symmetry with `zerodeckctl update --check-only`; public `update` is always advisory.
        #[arg(long)]
        check_only: bool,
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
    /// Open the interactive terminal dashboard.
    #[command(alias = "tui")]
    Dashboard,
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
    /// Export plugin settings and data to a new verified archive (mode 0600).
    Backup {
        /// Output archive path; must not already exist (existing files, symlinks and directories
        /// are refused).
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
            "repair reinstalls the currently installed build; rerun with --yes after reviewing `zerodeck repair --check`"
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
            | CommandKind::Upgrade { .. }
            | CommandKind::Qam { .. }
    )
}

fn supports_check(command: &CommandKind) -> bool {
    matches!(
        command,
        CommandKind::Update { .. } | CommandKind::Upgrade { .. } | CommandKind::Repair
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
        | CommandKind::Upgrade { .. }
        | CommandKind::Switch { .. }
        | CommandKind::Rollback
        | CommandKind::Restore { .. }
        | CommandKind::Uninstall
        | CommandKind::Qam { .. } => true,
        CommandKind::Restart
        | CommandKind::ResetCef
        | CommandKind::Repair
        | CommandKind::Status
        | CommandKind::Doctor
        | CommandKind::Dashboard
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
        if matches!(cli.command, CommandKind::Backup { .. }) {
            return Err(
                "--check is not supported by `backup`; export always writes a new archive".into(),
            );
        }
        return Err("--check is not supported by this command; use `--help`".into());
    }
    if cli.offline && !supports_offline(&cli.command) {
        return Err("--offline is not supported by this command".into());
    }
    if cli.yes && matches!(cli.command, CommandKind::Backup { .. }) {
        return Err(
            "--yes is not supported by `backup`; export always writes a new archive".into(),
        );
    }
    if matches!(cli.command, CommandKind::Upgrade { .. }) && cli.json && !cli.check {
        return Err("--json with `upgrade` requires --check".into());
    }
    let mut args = Vec::new();
    match &cli.command {
        CommandKind::Dashboard => return run_dashboard(cli),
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
        CommandKind::Update {
            channel,
            check_only: _,
        } => {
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
            if cli.quiet {
                args.push("--quiet".to_owned());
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
                if cli.quiet {
                    args.push("--quiet".to_owned());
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Invocation {
    program: String,
    args: Vec<String>,
}

impl Invocation {
    fn display(&self) -> String {
        if self.args.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, self.args.join(" "))
        }
    }
}

fn controller_invocation(
    controller: &Path,
    root: &Path,
    args: &[&str],
    privileged: bool,
    euid: u32,
    no_color: bool,
) -> Invocation {
    let use_sudo = privileged && euid != 0;
    let program = if use_sudo {
        "sudo".to_owned()
    } else {
        controller.display().to_string()
    };
    let mut full_args = Vec::new();
    if use_sudo {
        if no_color {
            full_args.push("--preserve-env=NO_COLOR".to_owned());
        }
        full_args.push(controller.display().to_string());
    }
    full_args.extend(args.iter().map(|arg| (*arg).to_owned()));
    full_args.push("--root".to_owned());
    full_args.push(root.display().to_string());
    Invocation {
        program,
        args: full_args,
    }
}

fn action_invocation(
    controller: &Path,
    root: &Path,
    action: Action,
    euid: u32,
    no_color: bool,
) -> Invocation {
    controller_invocation(
        controller,
        root,
        action.args(),
        action.privileged(),
        euid,
        no_color,
    )
}

fn qam_status_invocation(controller: &Path, root: &Path, euid: u32, no_color: bool) -> Invocation {
    controller_invocation(
        controller,
        root,
        &["qam", "status", "--json"],
        true,
        euid,
        no_color,
    )
}

fn command_failure(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim().to_owned()
    } else if !stdout.trim().is_empty() {
        stdout.trim().to_owned()
    } else {
        output.status.code().map_or_else(
            || "terminated by signal".to_owned(),
            |code| format!("exit code {code}"),
        )
    };
    detail.chars().take(500).collect()
}

fn run_bounded_command(mut command: Command, timeout: Duration) -> Result<Output, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Put the child in its own process group so a timeout can kill the whole tree,
        // not only the direct child (grandchildren would otherwise survive and leak).
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot run command: {error}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = stdout {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = stderr {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_command_tree(&mut child);
                    let _ = stdout_reader.join();
                    let _ = stderr_reader.join();
                    return Err(format!("timed out after {} ms", timeout.as_millis()));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                kill_command_tree(&mut child);
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(format!("cannot wait for command: {error}"));
            }
        }
    };
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn kill_command_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Best-effort: kill the whole process group created by `process_group(0)`.
        let pid = child.id().to_string();
        let _ = Command::new("kill")
            .args(["-9", "--"])
            .arg(format!("-{pid}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[derive(Debug, Clone)]
struct ControllerBackend {
    controller: PathBuf,
    root: PathBuf,
    no_color: bool,
}

impl ControllerBackend {
    fn base_command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.controller);
        command.args(args);
        command.arg("--root").arg(&self.root);
        if self.no_color {
            command.env("NO_COLOR", "1");
        }
        command
    }

    fn read_output(&self, args: &[&str]) -> Result<String, String> {
        let output = run_bounded_command(self.base_command(args), DASHBOARD_QUERY_TIMEOUT)
            .map_err(|error| format!("cannot run {}: {error}", self.controller.display()))?;
        if !output.status.success() {
            return Err(command_failure(&output));
        }
        String::from_utf8(output.stdout).map_err(|error| format!("output is not UTF-8: {error}"))
    }

    fn load_status(&self) -> Load<Status> {
        match self.read_output(&["status", "--json"]) {
            Ok(stdout) => Status::parse(&stdout).map_or_else(Load::Failed, Load::Ready),
            Err(error) => Load::Failed(error),
        }
    }

    fn load_doctor(&self) -> Load<DoctorReport> {
        let output = match run_bounded_command(
            self.base_command(&["doctor", "--json"]),
            DASHBOARD_QUERY_TIMEOUT,
        ) {
            Ok(output) => output,
            Err(error) => {
                return Load::Failed(format!("cannot run {}: {error}", self.controller.display()));
            }
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        let parse_error = if stdout.trim().is_empty() {
            "doctor returned no JSON".to_owned()
        } else {
            match DoctorReport::parse(&stdout) {
                Ok(report) => return Load::Ready(report),
                Err(error) => error,
            }
        };
        if !output.status.success() {
            return Load::Failed(command_failure(&output));
        }
        Load::Failed(parse_error)
    }

    fn query_qam(&self) -> Load<QamStatus> {
        let invocation = qam_status_invocation(
            &self.controller,
            &self.root,
            zerodeck_platform::current_process_identity().euid,
            self.no_color,
        );
        let mut command = Command::new(&invocation.program);
        command
            .args(&invocation.args)
            .stdin(Stdio::inherit())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if self.no_color {
            command.env("NO_COLOR", "1");
        }
        let output = match command.output() {
            Ok(output) => output,
            Err(error) => {
                return Load::Failed(format!("cannot run {}: {error}", invocation.program));
            }
        };
        if !output.status.success() {
            return Load::Failed(command_failure(&output));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        if stdout.trim().is_empty() {
            return Load::Failed("qam status returned no JSON".to_owned());
        }
        match QamStatus::parse(&stdout) {
            Ok(qam) => Load::Ready(qam),
            Err(error) => Load::Failed(error),
        }
    }

    fn load_logs(&self) -> Load<String> {
        match self.read_output(&["logs", "--lines", "200"]) {
            Ok(stdout) => Load::Ready(stdout),
            Err(error) => Load::Failed(error),
        }
    }
}

impl Backend for ControllerBackend {
    fn load(&mut self, app: &mut App) {
        app.set_status(self.load_status());
        app.set_doctor(self.load_doctor());
        app.set_logs(self.load_logs());
    }

    fn start_load(&mut self, generation: u64, targets: LoadTargets, updates: LoadSender) -> bool {
        if targets.status {
            let backend = self.clone();
            let updates = updates.clone();
            let _ = std::thread::spawn(move || {
                let load = Box::new(backend.load_status());
                let _ = updates.send(LoadUpdate::Status { generation, load });
            });
        }
        if targets.doctor {
            let backend = self.clone();
            let updates = updates.clone();
            let _ = std::thread::spawn(move || {
                let load = backend.load_doctor();
                let _ = updates.send(LoadUpdate::Doctor { generation, load });
            });
        }
        if targets.logs {
            let backend = self.clone();
            let updates = updates.clone();
            let _ = std::thread::spawn(move || {
                let load = backend.load_logs();
                let _ = updates.send(LoadUpdate::Logs { generation, load });
            });
        }
        true
    }

    fn load_qam(&mut self) -> Load<QamStatus> {
        self.query_qam()
    }

    fn qam_command_line(&self) -> String {
        qam_status_invocation(
            &self.controller,
            &self.root,
            zerodeck_platform::current_process_identity().euid,
            self.no_color,
        )
        .display()
    }

    fn execute(&mut self, action: Action) -> Result<(), String> {
        let invocation = action_invocation(
            &self.controller,
            &self.root,
            action,
            zerodeck_platform::current_process_identity().euid,
            self.no_color,
        );
        let mut command = Command::new(&invocation.program);
        command.args(&invocation.args);
        if self.no_color {
            command.env("NO_COLOR", "1");
        }
        command
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let status = command
            .status()
            .map_err(|error| format!("cannot run {}: {error}", invocation.program))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("command exited with {status}"))
        }
    }

    fn command_line(&self, action: Action) -> String {
        action_invocation(
            &self.controller,
            &self.root,
            action,
            zerodeck_platform::current_process_identity().euid,
            self.no_color,
        )
        .display()
    }
}

fn run_dashboard(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err(zerodeck_tui::NOT_A_TERMINAL_MESSAGE.into());
    }
    let theme = if cli.no_color {
        Theme::monochrome()
    } else {
        Theme::from_env()
    };
    let mut app = App::with_theme(theme);
    let mut backend = ControllerBackend {
        controller: cli.controller.clone(),
        root: cli.root.clone(),
        no_color: cli.no_color,
    };
    zerodeck_tui::run::run(&mut app, &mut backend)
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })
}

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(&cli) {
        eprintln!("zerodeck: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{Invocation, action_invocation, qam_status_invocation};
    use std::path::Path;
    use zerodeck_tui::model::Action;

    #[test]
    fn action_invocation_uses_the_privileged_wrapper_path() {
        let controller = Path::new("/home/.zerodeck/bin/zerodeckctl");
        let root = Path::new("/home/.zerodeck");
        let invocation = action_invocation(controller, root, Action::Upgrade, 1000, true);
        assert_eq!(invocation.program, "sudo");
        assert_eq!(
            invocation.args,
            [
                "--preserve-env=NO_COLOR",
                "/home/.zerodeck/bin/zerodeckctl",
                "update",
                "--apply",
                "--start",
                "--root",
                "/home/.zerodeck",
            ]
        );
        assert_eq!(
            invocation.display(),
            "sudo --preserve-env=NO_COLOR /home/.zerodeck/bin/zerodeckctl update --apply --start --root /home/.zerodeck"
        );
    }

    #[test]
    fn action_invocation_handles_root_and_qam_actions() {
        let controller = Path::new("/custom/zerodeckctl");
        let root = Path::new("/custom/root");
        let root_invocation = action_invocation(controller, root, Action::Rollback, 0, false);
        assert_eq!(root_invocation.program, "/custom/zerodeckctl");
        assert_eq!(root_invocation.args, ["rollback", "--root", "/custom/root"]);

        let qam_on = action_invocation(controller, root, Action::QamOn, 1000, false);
        assert_eq!(qam_on.program, "sudo");
        assert_eq!(
            qam_on,
            Invocation {
                program: "sudo".to_owned(),
                args: vec![
                    "/custom/zerodeckctl".to_owned(),
                    "qam".to_owned(),
                    "on".to_owned(),
                    "--root".to_owned(),
                    "/custom/root".to_owned(),
                ],
            }
        );
    }

    #[test]
    fn qam_status_invocation_uses_sudo_for_root_owned_state() {
        let controller = Path::new("/home/.zerodeck/bin/zerodeckctl");
        let root = Path::new("/home/.zerodeck");
        let invocation = qam_status_invocation(controller, root, 1000, true);
        assert_eq!(invocation.program, "sudo");
        assert_eq!(
            invocation.args,
            [
                "--preserve-env=NO_COLOR",
                "/home/.zerodeck/bin/zerodeckctl",
                "qam",
                "status",
                "--json",
                "--root",
                "/home/.zerodeck",
            ]
        );
        assert_eq!(
            invocation.display(),
            "sudo --preserve-env=NO_COLOR /home/.zerodeck/bin/zerodeckctl qam status --json --root /home/.zerodeck"
        );
        let root_invocation = qam_status_invocation(controller, root, 0, false);
        assert_eq!(root_invocation.program, "/home/.zerodeck/bin/zerodeckctl");
        assert_eq!(
            root_invocation.args,
            ["qam", "status", "--json", "--root", "/home/.zerodeck"]
        );
    }

    #[test]
    fn action_invocation_matches_public_wrapper_arguments() {
        let controller = Path::new("/home/.zerodeck/bin/zerodeckctl");
        let root = Path::new("/home/.zerodeck");
        let check = action_invocation(controller, root, Action::UpdateCheck, 1000, false);
        assert_eq!(check.program, "sudo");
        assert_eq!(
            check.args,
            [
                "/home/.zerodeck/bin/zerodeckctl",
                "update",
                "--check-only",
                "--read-only",
                "--root",
                "/home/.zerodeck",
            ]
        );
        let switch = action_invocation(controller, root, Action::SwitchBack, 1000, false);
        assert_eq!(
            switch.args,
            [
                "/home/.zerodeck/bin/zerodeckctl",
                "switch",
                "back",
                "--start",
                "--root",
                "/home/.zerodeck",
            ]
        );
    }
}
