//! Public `zerodeck` wrapper tests against a fake controller, fake sudo and fake installer.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-public-cli-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("temp");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, contents: &str, mode: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, contents).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

struct Fixture {
    temp: Temp,
    controller: PathBuf,
    args: PathBuf,
    install_args: PathBuf,
    sudo_log: PathBuf,
    env_log: PathBuf,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let temp = Temp::new(label);
        let bin = temp.0.join("bin");
        let controller = bin.join("zerodeckctl");
        let installer = bin.join("zerodeck-install");
        let args = temp.0.join("controller.args");
        let install_args = temp.0.join("installer.args");
        let sudo_log = temp.0.join("sudo.log");
        let env_log = temp.0.join("env.log");
        write_file(
            &controller,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ZERODECK_ARGS\"\nprintf '%s' \"${NO_COLOR-unset}\" > \"$ZERODECK_ENV\"\nif [ \"${1:-}\" = status ] || [ \"${1:-}\" = doctor ]; then echo '{\"ok\":true}'; else echo 'controller-ok'; fi\n",
            0o755,
        );
        write_file(
            &installer,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ZERODECK_INSTALL_ARGS\"\n",
            0o755,
        );
        write_file(
            &bin.join("sudo"),
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$ZERODECK_SUDO_LOG\"\nwhile [ $# -gt 0 ]; do case \"$1\" in --*) shift ;; *) break ;; esac; done\nexec \"$@\"\n",
            0o755,
        );
        let root = temp.0.join("root");
        fs::create_dir_all(&root).expect("root");
        let config = temp.0.join("config");
        write_file(&config.join("trusted-root.json"), "{}\n", 0o644);
        write_file(
            &config.join("update.env"),
            "ZERODECK_UPDATE_METADATA_URL=https://example.test/channels\nZERODECK_UPDATE_TARGETS_URL=https://example.test/releases\n",
            0o644,
        );
        Self {
            temp,
            controller,
            args,
            install_args,
            sudo_log,
            env_log,
            root,
            config,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zerodeck"));
        command
            .arg("--controller")
            .arg(&self.controller)
            .arg("--root")
            .arg(&self.root)
            .args(args)
            .env("PATH", self.temp.0.join("bin"))
            .env("ZERODECK_ARGS", &self.args)
            .env("ZERODECK_INSTALL_ARGS", &self.install_args)
            .env("ZERODECK_SUDO_LOG", &self.sudo_log)
            .env("ZERODECK_ENV", &self.env_log)
            .env("ZERODECK_CONFIG_DIR", &self.config)
            .env("NO_COLOR", "");
        command
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run zerodeck")
    }

    fn controller_args(&self) -> String {
        fs::read_to_string(&self.args).unwrap_or_default()
    }

    fn installer_args(&self) -> String {
        fs::read_to_string(&self.install_args).unwrap_or_default()
    }

    fn sudo(&self) -> String {
        fs::read_to_string(&self.sudo_log).unwrap_or_default()
    }
}

fn reset_cef_fixture(reset: bool) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let endpoint = format!("http://{}", listener.local_addr().expect("addr"));
    let handle = std::thread::spawn(move || {
        for (expected_path, method, body) in [
            ("/auth/token", "GET", "test-token".to_owned()),
            ("/cef/reset", "POST", format!(r#"{{"reset":{reset}}}"#)),
        ] {
            let (mut stream, _) = listener.accept().expect("connection");
            let mut buf = [0; 2048];
            let n = stream.read(&mut buf).expect("request");
            let request = String::from_utf8_lossy(&buf[..n]);
            assert!(
                request.starts_with(&format!("{method} {expected_path} ")),
                "unexpected request: {request}"
            );
            if expected_path == "/cef/reset" {
                assert!(
                    request
                        .to_ascii_lowercase()
                        .contains("x-decky-auth: test-token")
                );
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("response");
        }
    });
    (endpoint, handle)
}

#[test]
fn reset_cef_requires_a_semantic_reset_from_the_configured_endpoint() {
    let (endpoint, server) = reset_cef_fixture(true);
    let output = Command::new(env!("CARGO_BIN_EXE_zerodeck"))
        .args(["reset-cef"])
        .env("ZERODECK_READY_URL", &endpoint)
        .output()
        .expect("reset-cef");
    assert_success(&output);
    server.join().expect("server");
    assert!(String::from_utf8_lossy(&output.stdout).contains("true"));

    let (endpoint, server) = reset_cef_fixture(false);
    let output = Command::new(env!("CARGO_BIN_EXE_zerodeck"))
        .args(["reset-cef"])
        .env("ZERODECK_READY_URL", &endpoint)
        .output()
        .expect("reset-cef");
    assert!(!output.status.success());
    server.join().expect("server");
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn update_is_advisory_privileged_and_forwards_flags() {
    let fixture = Fixture::new("update");
    let output = fixture.output(&["--json", "update", "--channel", "beta"]);
    assert_success(&output);
    let args = fixture.controller_args();
    assert!(
        args.contains("update\n--check-only\n--read-only\n"),
        "{args}"
    );
    assert!(args.contains("--json\n"), "{args}");
    assert!(args.contains("--channel\nbeta\n"), "{args}");
    assert!(fixture.sudo().contains("zerodeckctl"), "{}", fixture.sudo());
}

#[test]
fn update_offline_forwards_the_flag() {
    let fixture = Fixture::new("offline");
    let output = fixture.output(&["--offline", "update"]);
    assert_success(&output);
    assert!(
        fixture.controller_args().contains("--offline\n"),
        "{}",
        fixture.controller_args()
    );
}

#[test]
fn upgrade_check_is_privileged_and_read_only() {
    let fixture = Fixture::new("upgrade-check");
    let output = fixture.output(&["--json", "--check", "upgrade"]);
    assert_success(&output);
    let args = fixture.controller_args();
    assert!(
        args.contains("update\n--check-only\n--read-only\n"),
        "{args}"
    );
    assert!(!args.contains("--apply"), "{args}");
    assert!(
        fixture.sudo().contains("zerodeckctl"),
        "upgrade --check reads protected state and must use the privileged path: {}",
        fixture.sudo()
    );
}

#[test]
fn upgrade_applies_once_with_start() {
    let fixture = Fixture::new("upgrade");
    let output = fixture.output(&["upgrade"]);
    assert_success(&output);
    let args = fixture.controller_args();
    assert!(args.contains("update\n--apply\n--start\n"), "{args}");
    assert!(fixture.sudo().contains("zerodeckctl"), "{}", fixture.sudo());
}

#[test]
fn switch_forwards_full_scope_flag() {
    let fixture = Fixture::new("switch-full");
    let output = fixture.output(&["switch", "pr", "7", "--full"]);
    assert_success(&output);
    let args = fixture.controller_args();
    assert!(args.contains("switch\npr\n7\n--start\n--full\n"), "{args}");
}

#[test]
fn uninstall_forwards_yes_only_when_requested() {
    let fixture = Fixture::new("uninstall");
    let output = fixture.output(&["uninstall"]);
    assert_success(&output);
    assert!(
        !fixture.controller_args().contains("--yes"),
        "{}",
        fixture.controller_args()
    );
    let fixture = Fixture::new("uninstall-yes");
    let output = fixture.output(&["--yes", "uninstall"]);
    assert_success(&output);
    assert!(
        fixture.controller_args().contains("--yes\n"),
        "{}",
        fixture.controller_args()
    );
}

#[test]
fn switch_rejects_check_before_running_the_controller() {
    let fixture = Fixture::new("switch-check");
    let output = fixture.output(&["--check", "switch", "stable"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--check is not supported"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fixture.controller_args(), "");
}

#[test]
fn backup_rejects_yes_before_running_the_controller() {
    let fixture = Fixture::new("backup-yes");
    let output = fixture.output(&[
        "--yes",
        "backup",
        "--output",
        "new-backup.tar.gz",
        "--homebrew",
        fixture.root.to_str().expect("root"),
    ]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--yes is not supported"), "{stderr}");
    assert_eq!(fixture.controller_args(), "");
    assert!(fixture.sudo().is_empty(), "{}", fixture.sudo());
}

#[test]
fn backup_help_documents_the_new_output_and_mode() {
    let fixture = Fixture::new("backup-help");
    let output = fixture.output(&["backup", "--help"]);
    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("new verified archive"), "{stdout}");
    assert!(stdout.contains("must not already exist"), "{stdout}");
    assert!(stdout.contains("0600"), "{stdout}");
}

#[test]
fn repair_checks_and_forwards_installed_endpoints() {
    let fixture = Fixture::new("repair");
    let output = fixture.output(&["--check", "repair"]);
    assert_success(&output);
    let args = fixture.installer_args();
    assert!(args.contains("install\n--force-reinstall\n"), "{args}");
    assert!(args.contains("--check\n"), "{args}");
    assert!(!args.contains("--yes"), "{args}");
    assert!(
        args.contains("--metadata-url\nhttps://example.test/channels\n"),
        "{args}"
    );
    assert!(
        args.contains("--targets-url\nhttps://example.test/releases\n"),
        "{args}"
    );
    assert!(
        fixture.sudo().contains("zerodeck-install"),
        "{}",
        fixture.sudo()
    );
}

#[test]
fn repair_requires_yes_for_a_real_reinstall() {
    let fixture = Fixture::new("repair-no-yes");
    let output = fixture.output(&["repair"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--yes"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fixture.installer_args(), "");
}

#[test]
fn quiet_suppresses_human_output_but_keeps_json() {
    let fixture = Fixture::new("quiet");
    let quiet = fixture.output(&["--quiet", "update"]);
    assert_success(&quiet);
    assert!(
        quiet.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&quiet.stdout)
    );
    let json = fixture.output(&["--quiet", "--json", "status"]);
    assert_success(&json);
    assert!(!json.stdout.is_empty(), "json stdout was empty");
}

#[test]
fn no_color_is_forwarded_through_sudo() {
    let fixture = Fixture::new("no-color");
    let output = fixture.output(&["--no-color", "update"]);
    assert_success(&output);
    assert!(
        fixture.sudo().starts_with("--preserve-env=NO_COLOR\n"),
        "{}",
        fixture.sudo()
    );
    assert_eq!(
        fs::read_to_string(&fixture.env_log).unwrap_or_default(),
        "1"
    );
}

#[test]
fn unsupported_json_is_rejected() {
    let fixture = Fixture::new("json");
    let output = fixture.output(&["--json", "switch", "stable"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--json is not supported"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn qam_status_is_read_only_and_forwards_json() {
    let fixture = Fixture::new("qam-status");
    let output = fixture.output(&["--json", "qam", "status"]);
    assert_success(&output);
    let args = fixture.controller_args();
    assert!(args.contains("qam\nstatus\n"), "{args}");
    assert!(args.contains("--json\n"), "{args}");
    assert!(fixture.sudo().contains("zerodeckctl"), "{}", fixture.sudo());
}

#[test]
fn qam_mode_change_uses_the_privileged_controller_path() {
    let fixture = Fixture::new("qam-off");
    let output = fixture.output(&["qam", "off"]);
    assert_success(&output);
    assert!(
        fixture.controller_args().contains("qam\noff\n"),
        "{}",
        fixture.controller_args()
    );
    assert!(fixture.sudo().contains("zerodeckctl"), "{}", fixture.sudo());
}

#[test]
fn dashboard_requires_a_terminal_and_does_not_call_the_controller_or_sudo() {
    let fixture = Fixture::new("dashboard-no-tty");
    let output = fixture.output(&["dashboard"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("dashboard requires an interactive terminal"),
        "{stderr}"
    );
    assert!(stderr.contains("zerodeck status --json"), "{stderr}");
    assert_eq!(fixture.controller_args(), "");
    assert!(fixture.sudo().is_empty(), "{}", fixture.sudo());
}

#[test]
fn dashboard_alias_tui_also_requires_a_terminal() {
    let fixture = Fixture::new("tui-no-tty");
    let output = fixture.output(&["tui"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("dashboard requires an interactive terminal"),
        "{stderr}"
    );
    assert_eq!(fixture.controller_args(), "");
    assert!(fixture.sudo().is_empty(), "{}", fixture.sudo());
}

#[test]
fn dashboard_rejects_json_before_touching_the_controller_or_sudo() {
    let fixture = Fixture::new("dashboard-json");
    let output = fixture.output(&["--json", "dashboard"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--json is not supported"), "{stderr}");
    assert_eq!(fixture.controller_args(), "");
    assert!(fixture.sudo().is_empty(), "{}", fixture.sudo());
}
