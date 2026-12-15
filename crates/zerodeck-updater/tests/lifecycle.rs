//! End-to-end lifecycle tests for the packaged bootstrap and controller.
//!
//! The fixture case packages the real `zerodeckd`/`zerodeckctl` binaries and starts the real daemon
//! on a disposable home and port. The packaged cases consume exact release archives from
//! `ZERODECK_LIFECYCLE_MANUAL`/`ZERODECK_LIFECYCLE_MANAGED` and compare them with the signed
//! evidence digests before running. Only `systemctl` is a fixture: the readiness endpoint and every
//! daemon request are real.

#![cfg(unix)]

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use sha2::{Digest as _, Sha256};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILD_ID: &str = "test-build";
const INVOCATION_ID: &str = "test-invocation";

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-lifecycle-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, bytes: &[u8], mode: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

fn copy_file(from: &Path, to: &Path, mode: u32) {
    fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
    fs::copy(from, to).expect("copy");
    fs::set_permissions(to, fs::Permissions::from_mode(mode)).expect("mode");
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("mkdir tree");
    for entry in fs::read_dir(from).expect("read tree") {
        let entry = entry.expect("entry");
        let source = entry.path();
        let destination = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &destination);
        } else {
            copy_file(&source, &destination, 0o644);
        }
    }
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn sha256_file(path: &Path) -> String {
    let mut file = fs::File::open(path).expect("hash open");
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).expect("hash read");
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    hex::encode(hasher.finalize())
}

fn archive(dir: &Path, prefix: &str) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    append_children(&mut builder, dir, Path::new(""), prefix);
    let encoder = builder.into_inner().expect("tar finish");
    encoder.finish().expect("gzip finish")
}

fn append_children<W: io::Write>(
    builder: &mut tar::Builder<W>,
    base: &Path,
    relative: &Path,
    prefix: &str,
) {
    let path = base.join(relative);
    let mut entries: Vec<_> = fs::read_dir(&path)
        .expect("read archive directory")
        .map(|entry| entry.expect("archive entry").path())
        .collect();
    entries.sort();
    for entry in entries {
        let name = relative.join(entry.file_name().expect("file name"));
        let archive_name = if prefix.is_empty() {
            name.to_string_lossy().replace('\\', "/")
        } else {
            format!("{prefix}/{}", name.to_string_lossy().replace('\\', "/"))
        };
        let metadata = fs::symlink_metadata(&entry).expect("archive metadata");
        if metadata.is_dir() {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("{archive_name}/"), io::empty())
                .expect("append directory");
            append_children(builder, base, &name, prefix);
        } else {
            let mut file = fs::File::open(&entry).expect("open archive member");
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&metadata);
            header.set_cksum();
            builder
                .append_data(&mut header, archive_name, &mut file)
                .expect("append file");
        }
    }
}

fn release_json(version: &str, build_id: &str) -> Vec<u8> {
    let document = serde_json::json!({
        "schema": 1,
        "version": version,
        "build_id": build_id,
    });
    format!("{document}\n").into_bytes()
}

fn repo_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn archive_env(name: &str) -> PathBuf {
    let value = std::env::var(name)
        .unwrap_or_else(|_| panic!("set {name} to the packaged release archive"));
    let path = PathBuf::from(&value);
    if path.is_absolute() {
        path
    } else {
        repo_file(&value)
    }
}

fn daemon_bin() -> PathBuf {
    if let Ok(path) = std::env::var("ZERODECK_DAEMON_BIN") {
        return PathBuf::from(path);
    }
    let candidate = repo_file("target/debug/zerodeckd");
    assert!(
        candidate.is_file(),
        "build the daemon first (`cargo build -p zerodeckd`) or set ZERODECK_DAEMON_BIN"
    );
    candidate
}

fn write_frontend_fixture(dir: &Path) {
    for file in ["index.js", "bootstrap.js", "fallback.js"] {
        write_file(
            &dir.join(file),
            b"console.log('zerodeck lifecycle fixture');\n",
            0o644,
        );
    }
}

fn write_systemd_units(dir: &Path) {
    for unit in [
        "zerodeck.service",
        "zerodeck-apply.service",
        "zerodeck-admin.service",
        "zerodeck-recovery.service",
        "zerodeck-check.service",
        "zerodeck-check.timer",
    ] {
        copy_file(
            &repo_file(&format!("deploy/systemd/{unit}")),
            &dir.join(unit),
            0o644,
        );
    }
}

fn package_manual(
    temp: &Temp,
    controller: &Path,
    daemon: &Path,
    version: &str,
    build_id: &str,
) -> (PathBuf, String) {
    let wrapper = format!("zerodeck-v{version}-linux-x86_64");
    let root = temp.0.join("manual").join(&wrapper);
    copy_file(daemon, &root.join("bin/zerodeckd"), 0o755);
    copy_file(controller, &root.join("bin/zerodeckctl"), 0o755);
    copy_file(
        Path::new(env!("CARGO_BIN_EXE_zerodeck-install")),
        &root.join("bin/zerodeck-install"),
        0o755,
    );
    copy_file(
        &repo_file("target/debug/zerodeck-recover"),
        &root.join("bin/zerodeck-recover"),
        0o755,
    );
    copy_file(
        Path::new(env!("CARGO_BIN_EXE_zerodeck")),
        &root.join("bin/zerodeck"),
        0o755,
    );
    copy_file(
        &repo_file("deploy/update/trusted-root.json"),
        &root.join("trusted-root.json"),
        0o644,
    );
    write_systemd_units(&root.join("systemd"));
    copy_tree(
        &repo_file("hosts/python/zerodeck_py_host"),
        &root.join("python/zerodeck_py_host"),
    );
    write_frontend_fixture(&root.join("frontend"));
    write_file(
        &root.join("release.json"),
        &release_json(version, build_id),
        0o644,
    );
    let bytes = archive(&temp.0.join("manual"), "");
    let path = temp
        .0
        .join(format!("zerodeck-v{version}-linux-x86_64.tar.gz"));
    fs::write(&path, &bytes).expect("write manual");
    (path, sha256(&bytes))
}

fn package_managed(temp: &Temp, daemon: &Path, version: &str, build_id: &str) -> (PathBuf, String) {
    let root = temp.0.join(format!("managed-{version}"));
    copy_file(daemon, &root.join("bin/zerodeckd"), 0o755);
    copy_tree(
        &repo_file("hosts/python/zerodeck_py_host"),
        &root.join("python/zerodeck_py_host"),
    );
    write_frontend_fixture(&root.join("frontend"));
    write_file(
        &root.join("release.json"),
        &release_json(version, build_id),
        0o644,
    );
    let bytes = archive(&root, "");
    let path = temp
        .0
        .join(format!("zerodeck-v{version}-linux-x86_64.managed.tar.gz"));
    fs::write(&path, &bytes).expect("write managed");
    (path, sha256(&bytes))
}

#[allow(clippy::too_many_lines)]
fn fake_systemctl(temp: &Temp, root: &Path, port: u16, home: &Path) -> PathBuf {
    let state = temp.0.join("systemctl-state");
    fs::create_dir_all(&state).expect("state");
    let invocation = state.join("invocation");
    fs::write(&invocation, "0").expect("invocation");
    let hook = temp.0.join("start-hook");
    let hook_script = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
invocation="$1"
state="{state}"
root="{root}"
home="{home}"
port="{port}"
if [[ -f "$state/daemon.pid" ]]; then
    pid="$(cat "$state/daemon.pid")"
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
    rm -f "$state/daemon.pid"
fi
generation="$root/generations/$(cat "$root/current")"
UNPRIVILEGED_PATH="$home" PRIVILEGED_PATH="$home" DECKY_USER_HOME="$home" \
INVOCATION_ID="$invocation" PYTHONDONTWRITEBYTECODE=1 \
nohup "$generation/bin/zerodeckd" --managed-generation "$generation" \
    --host 127.0.0.1 --port "$port" >>"{log}" 2>&1 &
echo $! >"$state/daemon.pid"
"#,
        state = state.display(),
        root = root.display(),
        home = home.display(),
        port = port,
        log = temp.0.join("daemon-hook.log").display()
    );
    write_file(&hook, hook_script.as_bytes(), 0o755);
    let path = temp.0.join("fake-systemctl");
    let script = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
state="{state}"
root="{root}"
mkdir -p "$state"
printf '%s\n' "$*" >>"{log}"
if [[ "${{1:-}}" == "show" ]]; then
    property="${{2:-}}"
    if [[ "${{property}}" == "-p" ]]; then property="${{3:-}}"; fi
    property="${{property#--property=}}"
    active=false
    [[ -f "$state/active" ]] && active=true
    case "$property" in
        InvocationID) if [[ "$active" == true ]]; then cat "$state/invocation"; fi ;;
        MainPID) if [[ "$active" == true ]]; then echo "1234"; else echo "0"; fi ;;
        ActiveState) if [[ "$active" == true ]]; then echo "active"; else echo "inactive"; fi ;;
        *) echo "" ;;
    esac
    exit 0
fi
if [[ "${{1:-}}" == "is-active" ]]; then
    unit="${{3:-}}"
    case "$unit" in
        decky.service|decky-loader.service|plugin_loader.service) exit 3 ;;
    esac
    [[ -f "$state/active" ]] && exit 0
    exit 3
fi
if [[ "${{1:-}}" == "is-enabled" ]]; then
    if grep -qx "${{2:-}}" "$state/enabled" 2>/dev/null; then echo enabled; exit 0; fi
    echo disabled
    exit 1
fi
if [[ "${{1:-}}" == "enable" ]]; then
    shift
    for unit in "$@"; do
        grep -qx "$unit" "$state/enabled" 2>/dev/null || echo "$unit" >>"$state/enabled"
    done
    exit 0
fi
if [[ "${{1:-}}" == "disable" ]]; then
    shift
    for unit in "$@"; do
        grep -vx "$unit" >"$state/enabled.tmp" 2>/dev/null <"$state/enabled" || true
        mv "$state/enabled.tmp" "$state/enabled" 2>/dev/null || true
    done
    exit 0
fi
if [[ "${{1:-}}" == "stop" ]]; then
    rm -f "$state/active"
    if [[ -f "$state/daemon.pid" ]]; then
        kill "$(cat "$state/daemon.pid")" 2>/dev/null || true
        rm -f "$state/daemon.pid"
    fi
    exit 0
fi
if [[ "${{1:-}}" == "start" ]]; then
    # Real interruption for the packaged recovery scenario: the release installer has no debug
    # fault hook, so the fixture kills the process that invoked systemctl after the journal exists.
    if [[ "${{FAKE_SYSTEMCTL_KILL_PARENT_ON_START:-0}}" == "1" ]]; then
        kill -9 "$PPID" 2>/dev/null || true
        exit 1
    fi
    if [[ "$*" == *"zerodeck-apply.service"* ]]; then
        ZERODECK_SYSTEMCTL="$0" ZERODECK_READY_URL="http://127.0.0.1:{port}" \
            "$root/bin/zerodeckctl" --root "$root" apply
        exit $?
    fi
    if [[ -f "$state/daemon.pid" ]]; then
        kill "$(cat "$state/daemon.pid")" 2>/dev/null || true
        rm -f "$state/daemon.pid"
    fi
    next=$(( $(cat "$state/invocation" 2>/dev/null | tr -dc "0-9" || echo 0) + 1 ))
    value="invocation-$next"
    echo "$value" >"$state/invocation"
    touch "$state/active"
    "{hook}" "$value"
    exit 0
fi
if [[ "${{1:-}}" == "reset-failed" ]]; then exit 0; fi
exit 0
"#,
        state = state.display(),
        log = temp.0.join("systemctl.log").display(),
        hook = hook.display(),
        port = port,
        root = root.display()
    );
    write_file(&path, script.as_bytes(), 0o755);
    path
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind port");
    listener.local_addr().expect("addr").port()
}

struct Daemon {
    child: Child,
    port: u16,
    logs: PathBuf,
}

impl Daemon {
    fn start(generation: &Path, home: &Path, port: u16, logs: &Path, pid: Option<&Path>) -> Self {
        let stdout = fs::File::create(logs).expect("daemon log");
        let stderr = stdout.try_clone().expect("clone log");
        let binary = generation.join("bin/zerodeckd");
        assert!(
            binary.is_file(),
            "generation has no bin/zerodeckd: {}",
            binary.display()
        );
        let child = Command::new(binary)
            .args([
                "--managed-generation",
                generation.to_str().expect("generation"),
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ])
            .env("UNPRIVILEGED_PATH", home)
            .env("PRIVILEGED_PATH", home)
            .env("DECKY_USER_HOME", home)
            .env("INVOCATION_ID", INVOCATION_ID)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .spawn()
            .expect("spawn daemon");
        if let Some(pid) = pid {
            fs::create_dir_all(pid.parent().expect("pid parent")).expect("pid dir");
            fs::write(pid, child.id().to_string()).expect("pid file");
        }
        let daemon = Self {
            child,
            port,
            logs: logs.to_path_buf(),
        };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if Instant::now() >= deadline {
                let log = fs::read_to_string(&self.logs).unwrap_or_default();
                panic!("daemon did not become ready:\n{log}");
            }
            if let Ok(token) = self.token()
                && self.readyz(&token).is_ok()
            {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn token(&self) -> Result<String, String> {
        http_get(self.port, "/auth/token", &[]).map(|body| body.trim().to_owned())
    }

    fn readyz(&self, token: &str) -> Result<serde_json::Value, String> {
        let body = http_get(self.port, "/readyz", &[("X-Decky-Auth", token)])?;
        serde_json::from_str(&body).map_err(|error| error.to_string())
    }

    fn assert_identity(&self, version: &str, build_id: &str) {
        let token = self.token().expect("auth token");
        assert!(!token.is_empty(), "/auth/token must return a token");
        let ready = self.readyz(&token).expect("readyz");
        assert_eq!(ready["version"], version);
        assert_eq!(ready["build_id"], build_id);
        // The fake systemd start hook restarts the daemon with its own invocation id; the host
        // transaction already compared that id with the unit's InvocationID.
        assert!(
            ready["invocation_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
        assert_eq!(ready["python_host_ready"], true);
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http_get(port: u16, path: &str, headers: &[(&str, &str)]) -> Result<String, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    for (name, value) in headers {
        let _ = write!(request, "{name}: {value}\r\n");
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|error| error.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&response);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or("malformed HTTP response")?;
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.1 401") {
        return Err(format!(
            "unexpected status: {}",
            head.lines().next().unwrap_or("")
        ));
    }
    if head.contains(" 401 ") {
        return Err("401".to_owned());
    }
    Ok(body.to_owned())
}

fn extract_archive(archive: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("extract dir");
    let file = fs::File::open(archive).expect("open archive");
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    archive.unpack(destination).expect("unpack archive");
}

fn release_identity(managed: &Path, destination: &Path) -> (String, String) {
    extract_archive(managed, destination);
    let mut release_path = destination.join("release.json");
    if !release_path.is_file()
        && let Some(wrapper) = fs::read_dir(destination)
            .expect("release root")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.is_dir())
    {
        release_path = wrapper.join("release.json");
    }
    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(&release_path).expect("release.json"))
            .expect("release json");
    (
        document["version"].as_str().expect("version").to_owned(),
        document["build_id"].as_str().expect("build_id").to_owned(),
    )
}

fn expected_digest(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} to the digest from signed evidence"))
}

fn require_qualification_platform() {
    let override_platform =
        std::env::var("ZERODECK_LIFECYCLE_ALLOW_NON_X86_64").as_deref() == Ok("1");
    if std::env::consts::OS != "linux" || std::env::consts::ARCH != "x86_64" {
        assert!(
            override_platform,
            "release qualification requires linux/x86_64; got {}/{} (set \
             ZERODECK_LIFECYCLE_ALLOW_NON_X86_64=1 only for a local non-qualifying run)",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn run_host(
    installer: &Path,
    manual: &Path,
    manual_digest: &str,
    managed: &Path,
    managed_digest: &str,
    temp: &Temp,
    systemctl: &Path,
    port: u16,
    convert: bool,
) -> std::process::Output {
    let base = temp.0.join("install");
    let root = base.join("var/lib/zerodeck");
    let controller_root = base.join("usr/local/lib/zerodeck");
    let systemd_dir = base.join("etc/systemd/system");
    let config_dir = base.join("etc/zerodeck");
    let keep_list_dir = base.join("etc/atomic-update.conf.d");
    let data_dir = base.join("home/deck/homebrew");
    let mut command = Command::new(installer);
    command
        .arg("host")
        .arg("--package")
        .arg(manual)
        .arg("--sha256")
        .arg(manual_digest)
        .arg("--generation")
        .arg(managed)
        .arg("--generation-sha256")
        .arg(managed_digest)
        .arg("--root")
        .arg(&root)
        .arg("--controller-root")
        .arg(&controller_root)
        .arg("--systemd-dir")
        .arg(&systemd_dir)
        .arg("--config-dir")
        .arg(&config_dir)
        .arg("--keep-list-dir")
        .arg(&keep_list_dir)
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--ready-url")
        .arg(format!("http://127.0.0.1:{port}"))
        .arg("--systemctl")
        .arg(systemctl)
        .arg("--start");
    if convert {
        command.arg("--convert-existing-zerodeck");
    }
    command
        .env("FAKE_SYSTEMCTL_STATE", temp.0.join("systemctl-state"))
        .env("FAKE_SYSTEMCTL_LOG", temp.0.join("systemctl.log"))
        .env("ZERODECK_BIN_DIR", temp.0.join("install/bin"))
        .env("ZERODECK_ACTIVATION_TIMEOUT_SECS", "5")
        .output()
        .expect("run bootstrap")
}

fn assert_bootstrap_ok(output: &std::process::Output) {
    assert!(
        output.status.success(),
        "bootstrap failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn install_root(temp: &Temp) -> PathBuf {
    temp.0.join("install/var/lib/zerodeck")
}

fn controller_path(temp: &Temp) -> PathBuf {
    temp.0
        .join("install/usr/local/lib/zerodeck/bin/zerodeckctl")
}

fn clone_managed(
    temp: &Temp,
    source: &Path,
    label: &str,
    version: &str,
    build_id: &str,
) -> (PathBuf, String) {
    let root = temp.0.join(format!("clone-{label}"));
    copy_tree(source, &root);
    // copy_tree uses fixture modes; the daemon must stay executable for the restart hook.
    fs::set_permissions(
        root.join("bin/zerodeckd"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("daemon mode");
    write_file(
        &root.join("release.json"),
        &release_json(version, build_id),
        0o644,
    );
    // Keep the real packaged identity and prove the upgrade by distinct bytes, not a forged
    // release.json that the packaged daemon cannot report.
    write_file(&root.join("upgrade-fixture"), label.as_bytes(), 0o644);
    let bytes = archive(&root, "");
    let path = temp
        .0
        .join(format!("zerodeck-v{version}-linux-x86_64.managed.tar.gz"));
    fs::write(&path, &bytes).expect("write clone");
    (path, sha256(&bytes))
}

fn record_scenario(name: &str) {
    let Some(directory) = std::env::var("ZERODECK_LIFECYCLE_RESULT_DIR").ok() else {
        return;
    };
    let directory = PathBuf::from(directory);
    fs::create_dir_all(&directory).expect("scenario dir");
    fs::write(
        directory.join(format!("{name}.json")),
        format!("{{\"scenario\":\"{name}\",\"status\":\"passed\"}}\n"),
    )
    .expect("scenario result");
}

fn stop_fake_service(systemctl: &Path) {
    let status = Command::new(systemctl)
        .args(["stop", "--", "zerodeck.service"])
        .status()
        .expect("stop fake service");
    assert!(status.success(), "fake systemctl stop failed");
}

fn daemon_pid(temp: &Temp) -> PathBuf {
    temp.0.join("systemctl-state/daemon.pid")
}

fn clone_manual(
    temp: &Temp,
    source: &Path,
    label: &str,
    version: &str,
    build_id: &str,
) -> (PathBuf, String) {
    let root = temp.0.join(format!("manual-clone-{label}"));
    extract_archive(source, &root);
    let wrapper = fs::read_dir(&root)
        .expect("manual root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("manual wrapper");
    write_file(
        &wrapper.join("release.json"),
        &release_json(version, build_id),
        0o644,
    );
    write_file(&wrapper.join("upgrade-fixture"), label.as_bytes(), 0o644);
    let bytes = archive(&root, "");
    let path = temp
        .0
        .join(format!("zerodeck-v{version}-{label}-linux-x86_64.tar.gz"));
    fs::write(&path, &bytes).expect("write manual clone");
    (path, sha256(&bytes))
}

fn systemctl_log(temp: &Temp) -> String {
    fs::read_to_string(temp.0.join("systemctl.log")).expect("systemctl log")
}

#[test]
fn host_check_rejects_mixed_archives_without_creating_the_root() {
    let temp = Temp::new("mixed-check");
    let manual_root = temp.0.join("manual/zerodeck-v0.1.7-linux-x86_64");
    for file in [
        "bin/zerodeckctl",
        "bin/zerodeck-install",
        "bin/zerodeck-recover",
        "bin/zerodeck",
    ] {
        write_file(&manual_root.join(file), b"#!/bin/sh\n", 0o755);
    }
    write_file(&manual_root.join("trusted-root.json"), b"{}\n", 0o644);
    for unit in [
        "zerodeck.service",
        "zerodeck-apply.service",
        "zerodeck-admin.service",
        "zerodeck-recovery.service",
        "zerodeck-check.service",
        "zerodeck-check.timer",
    ] {
        write_file(&manual_root.join("systemd").join(unit), b"[Unit]\n", 0o644);
    }
    write_file(
        &manual_root.join("release.json"),
        &release_json("0.1.7", "build-manual"),
        0o644,
    );
    let managed_root = temp.0.join("managed");
    write_file(&managed_root.join("bin/zerodeckd"), b"#!/bin/sh\n", 0o755);
    fs::create_dir_all(managed_root.join("python/zerodeck_py_host")).expect("python");
    fs::create_dir_all(managed_root.join("frontend")).expect("frontend");
    write_file(
        &managed_root.join("release.json"),
        &release_json("0.1.7", "build-managed"),
        0o644,
    );
    let manual = temp.0.join("manual.tar.gz");
    fs::write(&manual, archive(&temp.0.join("manual"), "")).expect("manual archive");
    let managed = temp.0.join("managed.tar.gz");
    fs::write(&managed, archive(&managed_root, "")).expect("managed archive");
    let root = install_root(&temp);
    let error = zerodeck_updater::install_host(&zerodeck_updater::HostInstallOptions {
        package: manual.clone(),
        package_sha256: sha256_file(&manual),
        generation: managed.clone(),
        generation_sha256: sha256_file(&managed),
        root: root.clone(),
        controller_root: temp.0.join("install/usr/local/lib/zerodeck"),
        systemd_dir: temp.0.join("install/etc/systemd/system"),
        config_dir: temp.0.join("install/etc/zerodeck"),
        keep_list_dir: temp.0.join("install/etc/atomic-update.conf.d"),
        data_dir: temp.0.join("install/home/deck/homebrew"),
        ready_url: "http://127.0.0.1:1".to_owned(),
        systemctl: temp.0.join("fake-systemctl"),
        start: false,
        convert: false,
        check: true,
        expected_version: None,
        expected_build_id: None,
        expected_generation: None,
    })
    .expect_err("mixed archives must be rejected");
    assert!(
        error.to_string().contains("managed archive identifies"),
        "unexpected error: {error}"
    );
    assert!(
        !root.exists(),
        "a rejected check created the update root at {}",
        root.display()
    );
}

#[test]
#[ignore = "packaged lifecycle test; run with just test-lifecycle"]
fn bootstrap_installs_and_confirms_a_verified_generation() {
    require_qualification_platform();
    let temp = Temp::new("bootstrap");
    let controller = Path::new(env!("CARGO_BIN_EXE_zerodeckctl"));
    let daemon = daemon_bin();
    let (manual, manual_digest) = package_manual(&temp, controller, &daemon, VERSION, BUILD_ID);
    let (managed, managed_digest) = package_managed(&temp, &daemon, VERSION, BUILD_ID);
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let generation = temp.0.join("running-generation");
    extract_archive(&managed, &generation);
    let running = Daemon::start(
        &generation,
        temp.0.join("home/deck/homebrew").as_path(),
        port,
        &temp.0.join("daemon.log"),
        Some(&daemon_pid(&temp)),
    );

    let output = run_host(
        Path::new(env!("CARGO_BIN_EXE_zerodeck-install")),
        &manual,
        &manual_digest,
        &managed,
        &managed_digest,
        &temp,
        &systemctl,
        port,
        false,
    );
    assert_bootstrap_ok(&output);
    running.assert_identity(VERSION, BUILD_ID);

    let root = install_root(&temp);
    assert_eq!(
        fs::read_to_string(root.join("current"))
            .expect("current")
            .trim(),
        managed_digest
    );
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/update.json")).expect("state"))
            .expect("state json");
    assert_eq!(state["confirmed"]["generation"], managed_digest);
    assert!(state["pending"].is_null());
    let generation_dir = root.join("generations").join(&managed_digest);
    assert!(generation_dir.is_dir());
    let store = zerodeck_updater::GenerationStore::open_existing(&root).expect("open store");
    let generation_id = zerodeck_updater::GenerationId::new(managed_digest.clone()).expect("id");
    assert_eq!(
        store
            .verify_integrity(&generation_id)
            .expect("verify inventory")
            .1,
        zerodeck_updater::IntegrityState::Verified
    );
    fs::write(generation_dir.join("frontend/index.js"), b"tampered").expect("tamper asset");
    assert!(
        store.verify_integrity(&generation_id).is_err(),
        "a modified generation asset must fail integrity verification"
    );
    fs::write(
        generation_dir.join("frontend/index.js"),
        b"console.log('zerodeck lifecycle fixture');\n",
    )
    .expect("restore asset");
    assert!(
        temp.0
            .join("install/usr/local/lib/zerodeck/bin/zerodeckctl")
            .is_file()
    );
    assert!(
        temp.0
            .join("install/etc/zerodeck/trusted-root.json")
            .is_file()
    );

    let log = systemctl_log(&temp);
    for expected in ["daemon-reload", "enable", "start"] {
        assert!(
            log.contains(expected),
            "systemctl log missing {expected}:\n{log}"
        );
    }
}

#[test]
#[ignore = "packaged lifecycle test; run with just test-lifecycle"]
fn bootstrap_rejects_a_ready_identity_mismatch() {
    require_qualification_platform();
    let temp = Temp::new("identity-mismatch");
    let controller = Path::new(env!("CARGO_BIN_EXE_zerodeckctl"));
    let daemon = daemon_bin();
    // Both archives agree with each other, so the transaction reaches the daemon. The daemon
    // binary itself reports the compile-time build id, which cannot match the forged descriptor.
    let (manual, manual_digest) =
        package_manual(&temp, controller, &daemon, "0.0.1-test", "wrong-build");
    let (managed, managed_digest) = package_managed(&temp, &daemon, "0.0.1-test", "wrong-build");
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let output = run_host(
        Path::new(env!("CARGO_BIN_EXE_zerodeck-install")),
        &manual,
        &manual_digest,
        &managed,
        &managed_digest,
        &temp,
        &systemctl,
        port,
        false,
    );
    assert!(
        !output.status.success(),
        "the host transaction accepted a mismatched readiness identity"
    );
    let _ = String::from_utf8_lossy(&output.stderr);
    let root = install_root(&temp);
    assert!(!root.join("current").exists(), "current was left switched");
    assert!(
        !temp
            .0
            .join("install/usr/local/lib/zerodeck/bin/zerodeckctl")
            .exists(),
        "controller was left installed"
    );
}

#[test]
#[ignore = "packaged lifecycle test; run with just test-lifecycle"]
fn bootstrap_failure_restores_managed_files_and_preserves_personal_data() {
    require_qualification_platform();
    let temp = Temp::new("failure-cleanup");
    let controller = Path::new(env!("CARGO_BIN_EXE_zerodeckctl"));
    let daemon = daemon_bin();
    let (manual, manual_digest) = package_manual(&temp, controller, &daemon, VERSION, BUILD_ID);
    let (managed, managed_digest) = package_managed(&temp, &daemon, VERSION, BUILD_ID);
    let port = free_port();
    let data_dir = temp.0.join("install/home/deck/homebrew");
    let systemctl = fake_systemctl(&temp, &install_root(&temp), port, &data_dir);
    let enabled_state = temp.0.join("systemctl-state/enabled");
    fs::create_dir_all(temp.0.join("systemctl-state")).expect("state");
    fs::write(&enabled_state, "zerodeck-check.timer\n").expect("pre-enable timer");
    let personal_file = data_dir.join("plugins/personal.txt");
    // The unit starts but never becomes ready, forcing the transaction to roll back. Writing a
    // personal file from the activation hook proves rollback never treats the desktop data
    // directory as a recursively removable installation artifact.
    write_file(
        &temp.0.join("start-hook"),
        format!(
            "#!/usr/bin/env bash\nset -euo pipefail\nprintf 'keep me\\n' > '{}'\nexit 0\n",
            personal_file.display()
        )
        .as_bytes(),
        0o755,
    );
    let output = run_host(
        Path::new(env!("CARGO_BIN_EXE_zerodeck-install")),
        &manual,
        &manual_digest,
        &managed,
        &managed_digest,
        &temp,
        &systemctl,
        port,
        false,
    );
    assert!(
        !output.status.success(),
        "host transaction unexpectedly succeeded"
    );
    let root = install_root(&temp);
    for path in [
        root.join("current"),
        root.join("state/update.json"),
        temp.0
            .join("install/usr/local/lib/zerodeck/bin/zerodeckctl"),
        temp.0
            .join("install/usr/local/lib/zerodeck/bin/zerodeck-install"),
        temp.0
            .join("install/usr/local/lib/zerodeck/bin/zerodeck-recover"),
        temp.0.join("install/etc/systemd/system/zerodeck.service"),
        temp.0
            .join("install/etc/systemd/system/zerodeck-recovery.service"),
        temp.0.join("install/etc/zerodeck/trusted-root.json"),
        temp.0.join("install/etc/zerodeck/update.env"),
        root.join("generations").join(&managed_digest),
    ] {
        assert!(!path.exists(), "failed transaction left {}", path.display());
    }
    assert_eq!(
        fs::read_to_string(&personal_file).expect("personal file survived rollback"),
        "keep me\n",
        "rollback deleted or rewrote desktop data"
    );
    assert!(
        zerodeck_updater::RecoveryJournal::read(&root)
            .expect("journal")
            .is_none(),
        "failed transaction left a recovery journal"
    );
    let enabled = fs::read_to_string(temp.0.join("systemctl-state/enabled")).unwrap_or_default();
    assert!(
        !enabled.lines().any(|line| line == "zerodeck.service"),
        "failed transaction left the service enabled"
    );
    assert!(
        !enabled
            .lines()
            .any(|line| line == "zerodeck-recovery.service"),
        "failed transaction left the recovery service enabled"
    );
    assert!(
        enabled.lines().any(|line| line == "zerodeck-check.timer"),
        "failed transaction disabled a pre-existing check timer"
    );
    let log = systemctl_log(&temp);
    assert!(
        log.lines().any(|line| line.starts_with("stop")),
        "failed transaction did not stop the service it started:\n{log}"
    );
}

#[test]
#[ignore = "packaged lifecycle test; run with just test-lifecycle"]
fn an_interrupted_host_install_is_restored_by_zerodeck_recover() {
    require_qualification_platform();
    let temp = Temp::new("interrupted-host");
    let controller = Path::new(env!("CARGO_BIN_EXE_zerodeckctl"));
    let daemon = daemon_bin();
    let (manual, manual_digest) = package_manual(&temp, controller, &daemon, VERSION, BUILD_ID);
    let (managed, managed_digest) = package_managed(&temp, &daemon, VERSION, BUILD_ID);
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let status = Command::new(env!("CARGO_BIN_EXE_zerodeck-install"))
        .arg("host")
        .arg("--package")
        .arg(&manual)
        .arg("--sha256")
        .arg(&manual_digest)
        .arg("--generation")
        .arg(&managed)
        .arg("--generation-sha256")
        .arg(&managed_digest)
        .arg("--root")
        .arg(install_root(&temp))
        .arg("--controller-root")
        .arg(temp.0.join("install/usr/local/lib/zerodeck"))
        .arg("--systemd-dir")
        .arg(temp.0.join("install/etc/systemd/system"))
        .arg("--config-dir")
        .arg(temp.0.join("install/etc/zerodeck"))
        .arg("--keep-list-dir")
        .arg(temp.0.join("install/etc/atomic-update.conf.d"))
        .arg("--data-dir")
        .arg(temp.0.join("install/home/deck/homebrew"))
        .arg("--ready-url")
        .arg(format!("http://127.0.0.1:{port}"))
        .arg("--systemctl")
        .arg(&systemctl)
        .arg("--start")
        .env("ZERODECK_BIN_DIR", temp.0.join("install/bin"))
        .env("ZERODECK_HOST_TEST_PANIC_AFTER_PREPARE", "1")
        .env("ZERODECK_ACTIVATION_TIMEOUT_SECS", "2")
        .output()
        .expect("run host");
    assert!(
        !status.status.success(),
        "injected fault unexpectedly succeeded"
    );
    let root = install_root(&temp);
    assert!(
        zerodeck_updater::RecoveryJournal::read(&root)
            .expect("journal")
            .is_some(),
        "the interrupted transaction did not leave a journal"
    );

    let recover = repo_file("target/debug/zerodeck-recover");
    assert!(recover.is_file(), "build zerodeck-recover first");
    let recovered = Command::new(&recover)
        .arg("--root")
        .arg(&root)
        .output()
        .expect("recover");
    assert!(
        recovered.status.success(),
        "recovery failed: {}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    for path in [
        root.join("current"),
        root.join("state/update.json"),
        temp.0
            .join("install/usr/local/lib/zerodeck/bin/zerodeckctl"),
        temp.0.join("install/etc/systemd/system/zerodeck.service"),
        root.join("generations").join(&managed_digest),
    ] {
        assert!(
            !path.exists(),
            "recovery left an installed path {}",
            path.display()
        );
    }
    assert!(
        zerodeck_updater::RecoveryJournal::read(&root)
            .expect("journal")
            .is_none()
    );
}

#[test]
#[ignore = "requires packaged release archives; run with just test-qualification"]
fn packaged_release_installs_and_confirms() {
    require_qualification_platform();
    let manual = archive_env("ZERODECK_LIFECYCLE_MANUAL");
    let managed = archive_env("ZERODECK_LIFECYCLE_MANAGED");
    assert!(
        manual.is_file(),
        "manual archive is missing: {}",
        manual.display()
    );
    assert!(
        managed.is_file(),
        "managed archive is missing: {}",
        managed.display()
    );
    let expected_manual = expected_digest("ZERODECK_LIFECYCLE_MANUAL_SHA256");
    let expected_managed = expected_digest("ZERODECK_LIFECYCLE_MANAGED_SHA256");
    assert_eq!(
        sha256_file(&manual),
        expected_manual,
        "manual digest differs from signed evidence"
    );
    assert_eq!(
        sha256_file(&managed),
        expected_managed,
        "managed digest differs from signed evidence"
    );

    let temp = Temp::new("packaged");
    let tag = std::env::var("ZERODECK_LIFECYCLE_TAG").expect("set ZERODECK_LIFECYCLE_TAG");
    let (version, build_id) = release_identity(&managed, &temp.0.join("release"));
    assert_eq!(format!("v{version}"), tag);
    let (manual_version, manual_build) = release_identity(&manual, &temp.0.join("manual-release"));
    assert_eq!(manual_version, version, "manual/managed versions differ");
    assert_eq!(manual_build, build_id, "manual/managed builds differ");
    let generation = temp.0.join("running-generation");
    extract_archive(&managed, &generation);
    let manual_root = temp.0.join("manual-extract");
    extract_archive(&manual, &manual_root);
    let wrapper = fs::read_dir(&manual_root)
        .expect("manual root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("manual wrapper");
    let installer = wrapper.join("bin/zerodeck-install");
    assert!(installer.is_file(), "packaged installer missing");
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let running = Daemon::start(
        &generation,
        temp.0.join("home/deck/homebrew").as_path(),
        port,
        &temp.0.join("daemon.log"),
        Some(&daemon_pid(&temp)),
    );

    let output = run_host(
        &installer,
        &manual,
        &expected_manual,
        &managed,
        &expected_managed,
        &temp,
        &systemctl,
        port,
        false,
    );
    assert_bootstrap_ok(&output);
    running.assert_identity(&version, &build_id);
    let root = install_root(&temp);
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/update.json")).expect("state"))
            .expect("json");
    assert_eq!(state["confirmed"]["generation"], expected_managed);
    let log = systemctl_log(&temp);
    for expected in ["daemon-reload", "enable", "start"] {
        assert!(
            log.contains(expected),
            "systemctl log missing {expected}:\n{log}"
        );
    }
    record_scenario("install");
    record_scenario("confirm");
}

#[test]
#[ignore = "requires packaged release archives; run with just test-qualification"]
fn packaged_release_rejects_mismatched_readiness_identity() {
    require_qualification_platform();
    let manual = archive_env("ZERODECK_LIFECYCLE_MANUAL");
    let managed = archive_env("ZERODECK_LIFECYCLE_MANAGED");
    let temp = Temp::new("mismatch");
    let generation = temp.0.join("packaged-generation");
    extract_archive(&managed, &generation);
    let manual_root = temp.0.join("manual-extract");
    extract_archive(&manual, &manual_root);
    let wrapper = fs::read_dir(&manual_root)
        .expect("manual root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("manual wrapper");
    let installer = wrapper.join("bin/zerodeck-install");
    // Both archives agree on a forged identity, so the transaction reaches the daemon. The
    // packaged binary reports its real build id, which cannot match the forged descriptor.
    let (wrong_manual, wrong_manual_digest) =
        clone_manual(&temp, &manual, "wrong", "0.0.1-test", "wrong-build");
    let (wrong_managed, wrong_managed_digest) =
        clone_managed(&temp, &generation, "wrong", "0.0.1-test", "wrong-build");
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let output = run_host(
        &installer,
        &wrong_manual,
        &wrong_manual_digest,
        &wrong_managed,
        &wrong_managed_digest,
        &temp,
        &systemctl,
        port,
        false,
    );
    assert!(
        !output.status.success(),
        "bootstrap accepted a mismatched readiness identity"
    );
    let root = install_root(&temp);
    assert!(!root.join("current").exists(), "current was left switched");
    record_scenario("negative-identity");
}

#[test]
#[ignore = "requires packaged release archives; run with just test-qualification"]
#[allow(clippy::too_many_lines)]
fn packaged_release_upgrades_and_rolls_back() {
    require_qualification_platform();
    let manual = archive_env("ZERODECK_LIFECYCLE_MANUAL");
    let managed = archive_env("ZERODECK_LIFECYCLE_MANAGED");
    let expected_manual = expected_digest("ZERODECK_LIFECYCLE_MANUAL_SHA256");
    let expected_managed = expected_digest("ZERODECK_LIFECYCLE_MANAGED_SHA256");
    let temp = Temp::new("upgrade");
    let tag = std::env::var("ZERODECK_LIFECYCLE_TAG").expect("set ZERODECK_LIFECYCLE_TAG");
    let (version, build_id) = release_identity(&managed, &temp.0.join("release"));
    assert_eq!(format!("v{version}"), tag);
    let generation = temp.0.join("running-baseline");
    extract_archive(&managed, &generation);
    let manual_root = temp.0.join("manual-extract");
    extract_archive(&manual, &manual_root);
    let wrapper = fs::read_dir(&manual_root)
        .expect("manual root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("manual wrapper");
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let baseline = Daemon::start(
        &generation,
        temp.0.join("home/deck/homebrew").as_path(),
        port,
        &temp.0.join("baseline.log"),
        Some(&daemon_pid(&temp)),
    );
    let output = run_host(
        &wrapper.join("bin/zerodeck-install"),
        &manual,
        &expected_manual,
        &managed,
        &expected_managed,
        &temp,
        &systemctl,
        port,
        false,
    );
    assert_bootstrap_ok(&output);
    baseline.assert_identity(&version, &build_id);
    drop(baseline);
    stop_fake_service(&systemctl);

    let (manual_b, manual_digest_b) = clone_manual(&temp, &manual, "b", &version, &build_id);
    let (managed_b, managed_digest_b) = clone_managed(&temp, &generation, "b", &version, &build_id);
    let generation_b = temp.0.join("running-candidate");
    extract_archive(&managed_b, &generation_b);
    let candidate = Daemon::start(
        &generation_b,
        temp.0.join("home/deck/homebrew").as_path(),
        port,
        &temp.0.join("candidate.log"),
        Some(&daemon_pid(&temp)),
    );
    let upgrade = run_host(
        &wrapper.join("bin/zerodeck-install"),
        &manual_b,
        &manual_digest_b,
        &managed_b,
        &managed_digest_b,
        &temp,
        &systemctl,
        port,
        true,
    );
    assert_bootstrap_ok(&upgrade);
    candidate.assert_identity(&version, &build_id);
    drop(candidate);
    stop_fake_service(&systemctl);

    let root = install_root(&temp);
    let controller = controller_path(&temp);
    assert!(controller.is_file(), "controller missing");
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/update.json")).expect("state"))
            .expect("json");
    assert_eq!(state["confirmed"]["generation"], managed_digest_b);
    assert_eq!(state["rollback_target"], expected_managed);

    let rollback = Command::new(&controller)
        .arg("--root")
        .arg(&root)
        .arg("rollback")
        .env("ZERODECK_SYSTEMCTL", &systemctl)
        .env("ZERODECK_READY_URL", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("rollback");
    assert!(
        rollback.status.success(),
        "rollback request failed: {}",
        String::from_utf8_lossy(&rollback.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("current"))
            .expect("current")
            .trim(),
        expected_managed
    );
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/update.json")).expect("state"))
            .expect("json");
    assert_eq!(state["confirmed"]["generation"], expected_managed);
    record_scenario("baseline");
    record_scenario("upgrade");
    record_scenario("rollback");
}

#[test]
#[ignore = "requires packaged release archives; run with just test-qualification"]
fn packaged_release_recovers_an_interrupted_bootstrap() {
    require_qualification_platform();
    let manual = archive_env("ZERODECK_LIFECYCLE_MANUAL");
    let managed = archive_env("ZERODECK_LIFECYCLE_MANAGED");
    let expected_manual = expected_digest("ZERODECK_LIFECYCLE_MANUAL_SHA256");
    let expected_managed = expected_digest("ZERODECK_LIFECYCLE_MANAGED_SHA256");
    let temp = Temp::new("recovery");
    let manual_root = temp.0.join("manual-extract");
    extract_archive(&manual, &manual_root);
    let wrapper = fs::read_dir(&manual_root)
        .expect("manual root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("manual wrapper");
    let port = free_port();
    let systemctl = fake_systemctl(
        &temp,
        &install_root(&temp),
        port,
        &temp.0.join("install/home/deck/homebrew"),
    );
    let root = install_root(&temp);
    let status = Command::new(wrapper.join("bin/zerodeck-install"))
        .arg("host")
        .arg("--package")
        .arg(&manual)
        .arg("--sha256")
        .arg(&expected_manual)
        .arg("--generation")
        .arg(&managed)
        .arg("--generation-sha256")
        .arg(&expected_managed)
        .arg("--root")
        .arg(&root)
        .arg("--controller-root")
        .arg(temp.0.join("install/usr/local/lib/zerodeck"))
        .arg("--systemd-dir")
        .arg(temp.0.join("install/etc/systemd/system"))
        .arg("--config-dir")
        .arg(temp.0.join("install/etc/zerodeck"))
        .arg("--keep-list-dir")
        .arg(temp.0.join("install/etc/atomic-update.conf.d"))
        .arg("--data-dir")
        .arg(temp.0.join("install/home/deck/homebrew"))
        .arg("--ready-url")
        .arg(format!("http://127.0.0.1:{port}"))
        .arg("--systemctl")
        .arg(&systemctl)
        .arg("--start")
        .env("ZERODECK_BIN_DIR", temp.0.join("install/bin"))
        .env("FAKE_SYSTEMCTL_KILL_PARENT_ON_START", "1")
        .env("ZERODECK_ACTIVATION_TIMEOUT_SECS", "2")
        .output()
        .expect("run interrupted host install");
    assert!(
        !status.status.success(),
        "the interrupted host install unexpectedly succeeded"
    );
    assert!(
        zerodeck_updater::RecoveryJournal::read(&root)
            .expect("journal")
            .is_some(),
        "the interrupted transaction left no recovery journal"
    );
    let recovered = Command::new(wrapper.join("bin/zerodeck-recover"))
        .arg("--root")
        .arg(&root)
        .output()
        .expect("recover");
    assert!(
        recovered.status.success(),
        "recovery failed: {}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    assert!(!root.join("current").exists(), "recovery left current set");
    assert!(
        !root.join("state/update.json").exists(),
        "recovery left a confirmed state"
    );
    assert!(
        !temp
            .0
            .join("install/usr/local/lib/zerodeck/bin/zerodeckctl")
            .exists(),
        "recovery left the controller installed"
    );
    assert!(
        zerodeck_updater::RecoveryJournal::read(&root)
            .expect("journal")
            .is_none()
    );
    record_scenario("recovery");
}
