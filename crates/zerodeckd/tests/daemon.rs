//! End-to-end tests that run the real `zerodeckd` binary.

#![cfg(unix)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_zerodeckd");

static NEXT_HOME: AtomicUsize = AtomicUsize::new(0);
static NEXT_PLUGIN_QUERY: AtomicUsize = AtomicUsize::new(0);

struct TempHome(PathBuf);

impl TempHome {
    fn new(label: &str) -> Self {
        Self::under(&std::env::temp_dir(), label)
    }

    fn under(parent: &Path, label: &str) -> Self {
        let path = parent.join(format!(
            "zerodeckd-{label}-{}-{}",
            std::process::id(),
            NEXT_HOME.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create temp homebrew");
        Self(path)
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Kills the daemon if a test fails before it shuts down on its own.
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port(host: &str) -> u16 {
    TcpListener::bind((host, 0))
        .expect("bind ephemeral port")
        .local_addr()
        .expect("local addr")
        .port()
}

fn daemon_command(home: &TempHome, host: &str, port: u16) -> Command {
    daemon_command_at(Path::new(BIN), home, host, port)
}

fn daemon_command_at(binary: &Path, home: &TempHome, host: &str, port: u16) -> Command {
    let mut cmd = Command::new(binary);
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home.0)
        .env("UNPRIVILEGED_PATH", &home.0)
        .env("PRIVILEGED_PATH", &home.0)
        .env("SERVER_HOST", host)
        .env("SERVER_PORT", port.to_string())
        .env("RUST_LOG", "warn")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Under `just coverage` the daemon binary is instrumented; keep its profile output where
    // cargo-llvm-cov collects it instead of a stray `default_*.profraw` in the working directory.
    if let Some(profile_file) = std::env::var_os("LLVM_PROFILE_FILE") {
        cmd.env("LLVM_PROFILE_FILE", profile_file);
    }
    cmd
}

/// Spawns a freshly copied generation binary. The Docker volume can briefly report ETXTBSY after
/// `std::fs::copy` closes, so retry that specific race instead of failing the test sporadically.
fn spawn_generation(cmd: &mut Command) -> Child {
    let mut attempts = 0;
    loop {
        match cmd.spawn() {
            Ok(child) => return child,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 100 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => panic!("spawn the generation's zerodeckd: {err}"),
        }
    }
}

fn healthcheck(home: &TempHome, host: &str, port: u16) -> bool {
    daemon_command(home, host, port)
        .arg("--healthcheck")
        .status()
        .expect("run --healthcheck")
        .success()
}

fn wait_until_healthy(home: &TempHome, host: &str, port: u16) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if healthcheck(home, host, port) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("daemon never became healthy on {host}:{port}");
}

fn wait_for_exit(daemon: &mut Daemon, timeout: Duration) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = daemon.0.try_wait().expect("poll daemon") {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "daemon did not exit within {timeout:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn sigterm(daemon: &Daemon) {
    let status = Command::new("kill")
        .args(["-TERM", &daemon.0.id().to_string()])
        .status()
        .expect("send SIGTERM");
    assert!(status.success());
}

fn serve_then_shutdown(host: &str) {
    let home = TempHome::new("serve");
    let port = free_port(host);
    let mut daemon = Daemon(
        daemon_command(&home, host, port)
            .spawn()
            .expect("spawn zerodeckd"),
    );

    wait_until_healthy(&home, host, port);
    sigterm(&daemon);
    let status = wait_for_exit(&mut daemon, Duration::from_secs(10));
    assert!(status.success(), "daemon exited with {status}");
}

#[test]
fn check_config_succeeds_on_empty_homebrew() {
    let home = TempHome::new("check-config");
    let status = daemon_command(&home, "127.0.0.1", 1)
        .arg("--check-config")
        .status()
        .expect("run --check-config");
    assert!(status.success());
}

#[test]
fn check_config_standalone_does_not_require_python_host() {
    let home = TempHome::new("check-config-no-python");
    let empty = home.0.join("no-python-host");
    std::fs::create_dir_all(&empty).expect("create empty python path");
    let status = daemon_command(&home, "127.0.0.1", 1)
        .env("PYTHONPATH", &empty)
        .arg("--check-config")
        .status()
        .expect("run --check-config");
    assert!(status.success());
}

#[test]
fn daemon_refuses_to_start_with_an_ambiguous_plugin_installation() {
    let home = TempHome::new("ambiguous-install");
    let plugins = home.0.join("plugins");
    let target = plugins.join("demo");
    std::fs::create_dir_all(&target).expect("create candidate tree");
    std::fs::write(
        target.join("plugin.json"),
        r#"{"name":"Demo","author":"Alice","api_version":1}"#,
    )
    .expect("write manifest");
    std::fs::write(target.join(".zerodeck-revision"), "candidate\n").expect("write revision");
    std::fs::write(
        plugins.join(".zerodeck-install-demo.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "directory": "demo",
            "candidate_revision": "candidate",
            "previous": ".demo.previous-missing",
            "state": "published",
        }))
        .expect("serialize journal"),
    )
    .expect("write journal");

    // A validation-only run stays read-only and therefore reports the layout, not recovery state.
    let check = daemon_command(&home, "127.0.0.1", free_port("127.0.0.1"))
        .arg("--check-config")
        .status()
        .expect("run --check-config");
    assert!(check.success(), "--check-config must not reconcile");
    assert!(plugins.join(".zerodeck-install-demo.json").exists());

    let output = daemon_command(&home, "127.0.0.1", free_port("127.0.0.1"))
        .stderr(Stdio::piped())
        .output()
        .expect("run zerodeckd");
    assert!(
        !output.status.success(),
        "an ambiguous installation must stop the daemon"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("reconcile interrupted plugin installations")
            && stderr.contains("ambiguous"),
        "stderr should explain the refusal: {stderr}"
    );
}

#[test]
fn check_config_tolerates_a_broken_plugin() {
    let home = TempHome::new("check-config-broken");
    let plugin = home.0.join("plugins").join("broken");
    std::fs::create_dir_all(&plugin).expect("create plugin dir");
    std::fs::write(plugin.join("plugin.json"), "{not json").expect("write broken manifest");

    let status = daemon_command(&home, "127.0.0.1", 1)
        .arg("--check-config")
        .status()
        .expect("run --check-config");
    assert!(status.success());
}

#[test]
fn healthcheck_fails_when_nothing_is_listening() {
    let home = TempHome::new("healthcheck-down");
    assert!(!healthcheck(&home, "127.0.0.1", free_port("127.0.0.1")));
}

#[test]
fn serves_on_ipv4_loopback_and_exits_cleanly_on_sigterm() {
    serve_then_shutdown("127.0.0.1");
}

#[test]
fn serves_on_ipv6_loopback() {
    if TcpListener::bind(("::1", 0)).is_err() {
        eprintln!("skipping: IPv6 loopback is unavailable on this host");
        return;
    }
    serve_then_shutdown("::1");
}

#[test]
fn serves_on_localhost_hostname() {
    serve_then_shutdown("localhost");
}

fn write_e2e_plugin(home: &TempHome, pid_file: &std::path::Path, stop_file: &std::path::Path) {
    let plug_dir = home.0.join("plugins").join("e2e_plug");
    std::fs::create_dir_all(&plug_dir).expect("create plugin dir");
    std::fs::write(
        plug_dir.join("plugin.json"),
        r#"{"name":"E2ePlug","author":"Tester","api_version":1}"#,
    )
    .expect("write plugin.json");
    std::fs::write(
        plug_dir.join("main.py"),
        format!(
            r#"import os, decky
from pathlib import Path

class Plugin:
    async def _main(self):
        Path({pid:?}).write_text(str(os.getpid()), encoding="utf-8")

    async def _unload(self):
        Path({stop:?}).write_text("clean", encoding="utf-8")

    async def echo_and_emit(self, msg):
        await decky.emit("e2e_event", msg)
        return f"echo:{{msg}}"
"#,
            pid = pid_file.display().to_string(),
            stop = stop_file.display().to_string(),
        ),
    )
    .expect("write main.py");
}

#[tokio::test]
async fn daemon_runs_python_plugin_over_ws_and_shuts_down_worker_on_sigterm() {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use tokio_tungstenite::tungstenite::Message;

    let home = TempHome::new("plugin-e2e");
    let pid_file = home.0.join("worker.pid");
    let stop_file = home.0.join("worker.stopped");
    write_e2e_plugin(&home, &pid_file, &stop_file);

    let py_host = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../hosts/python")
        .canonicalize()
        .expect("resolve hosts/python");
    let port = free_port("127.0.0.1");
    let mut daemon = Daemon(
        daemon_command(&home, "127.0.0.1", port)
            .env("PYTHONPATH", py_host)
            .spawn()
            .expect("spawn zerodeckd"),
    );

    wait_until_healthy(&home, "127.0.0.1", port);

    let mut http = TcpStream::connect(("127.0.0.1", port)).expect("connect http");
    http.write_all(b"GET /auth/token HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .expect("send /auth/token");
    let mut resp = String::new();
    http.read_to_string(&mut resp).expect("read token");
    let token = resp.rsplit("\r\n\r\n").next().expect("body").trim();
    assert_ne!(token, "");

    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws?auth={token}"))
            .await
            .expect("connect ws");
    ws.send(Message::Text(
        json!({
            "type": 0,
            "id": 1,
            "route": "loader/call_plugin_method",
            "args": ["E2ePlug", "echo_and_emit", "hello"]
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send ws call");

    let mut got_reply = false;
    let mut got_event = false;
    for _ in 0..2 {
        let frame = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("ws frame timeout")
            .expect("ws open")
            .expect("ws frame");
        let parsed: Value = serde_json::from_str(frame.to_text().expect("text")).expect("json");
        if parsed["type"] == json!(1) && parsed["id"] == json!(1) {
            assert_eq!(parsed["result"], json!("echo:hello"));
            got_reply = true;
        } else if parsed["type"] == json!(5) && parsed["event"] == json!("loader/plugin_event") {
            assert_eq!(
                parsed["args"],
                json!([{"plugin": "E2ePlug", "event": "e2e_event", "args": ["hello"]}])
            );
            got_event = true;
        }
    }
    assert!(
        got_reply && got_event,
        "missing reply={got_reply} or event={got_event}"
    );
    assert!(pid_file.is_file(), "worker did not write pid file");

    sigterm(&daemon);
    let status = wait_for_exit(&mut daemon, Duration::from_secs(10));
    assert!(status.success(), "daemon exited with {status}");
    assert_eq!(
        std::fs::read_to_string(&stop_file).expect("read stop marker"),
        "clean"
    );
}

/// Kills a worker that outlived its daemon, so a failing test does not leak it.
#[cfg(target_os = "linux")]
struct Worker(u32);

#[cfg(target_os = "linux")]
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-KILL", &self.0.to_string()])
            .stderr(Stdio::null())
            .status();
    }
}

/// `kill -0` also succeeds on a zombie that is still waiting to be reaped, which already exited.
#[cfg(target_os = "linux")]
fn process_running(pid: u32) -> bool {
    let signalable = Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .expect("run kill -0")
        .success();
    signalable
        && std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
            stat.rsplit_once(')')
                .is_some_and(|(_, rest)| !rest.trim_start().starts_with('Z'))
        })
}

#[cfg(target_os = "linux")]
fn wait_for_worker_pid(pid_file: &std::path::Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(pid) = std::fs::read_to_string(pid_file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "worker never wrote its pid file");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A plugin whose `_main` records the worker pid, then blocks the worker's event loop for good.
/// The worker then never sees EOF on its IPC socket when the daemon dies, so only the parent-death
/// signal (default SIGTERM action) can end it: exactly what the tests below observe.
#[cfg(target_os = "linux")]
fn write_blocking_plugin(home: &TempHome, pid_file: &std::path::Path) {
    let plug_dir = home.0.join("plugins").join("blocking_plug");
    std::fs::create_dir_all(&plug_dir).expect("create plugin dir");
    std::fs::write(
        plug_dir.join("plugin.json"),
        r#"{"name":"BlockingPlug","author":"Tester","api_version":1}"#,
    )
    .expect("write plugin.json");
    std::fs::write(
        plug_dir.join("main.py"),
        format!(
            r#"import os, signal, time
from pathlib import Path

class Plugin:
    async def _main(self):
        signal.signal(signal.SIGTERM, signal.SIG_DFL)
        Path({pid:?}).write_text(str(os.getpid()), encoding="utf-8")
        time.sleep(3600)
"#,
            pid = pid_file.display().to_string(),
        ),
    )
    .expect("write main.py");
}

/// Starts the daemon with the blocking plugin, SIGKILLs the daemon (no graceful shutdown) and
/// asserts the worker follows it within 5 s. `run_dir` must be writable by the worker's user.
#[cfg(target_os = "linux")]
fn assert_worker_exits_when_daemon_is_killed(
    home: &TempHome,
    run_dir: &std::path::Path,
    configure: impl FnOnce(&mut Command),
    inspect_worker: impl FnOnce(u32),
) {
    let pid_file = run_dir.join("worker.pid");
    write_blocking_plugin(home, &pid_file);

    let py_host = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../hosts/python")
        .canonicalize()
        .expect("resolve hosts/python");
    let port = free_port("127.0.0.1");
    let mut cmd = daemon_command(home, "127.0.0.1", port);
    cmd.env("PYTHONPATH", py_host);
    configure(&mut cmd);
    let mut daemon = Daemon(cmd.spawn().expect("spawn zerodeckd"));

    wait_until_healthy(home, "127.0.0.1", port);
    let worker = Worker(wait_for_worker_pid(&pid_file));
    assert!(process_running(worker.0), "worker is not running");
    inspect_worker(worker.0);

    let status = Command::new("kill")
        .args(["-KILL", &daemon.0.id().to_string()])
        .status()
        .expect("send SIGKILL");
    assert!(status.success());
    wait_for_exit(&mut daemon, Duration::from_secs(5));

    let deadline = Instant::now() + Duration::from_secs(5);
    while process_running(worker.0) {
        assert!(
            Instant::now() < deadline,
            "worker {} still alive 5 s after the daemon was killed",
            worker.0
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn worker_exits_when_daemon_is_killed() {
    let home = TempHome::new("pdeathsig");
    assert_worker_exits_when_daemon_is_killed(&home, &home.0, |_| {}, |_| {});
}

#[cfg(target_os = "linux")]
fn id_of(flag: &str, user: &str) -> u32 {
    let out = Command::new("id")
        .args([flag, user])
        .output()
        .expect("run id");
    assert!(out.status.success(), "unknown host user {user}");
    String::from_utf8(out.stdout)
        .expect("utf-8 id output")
        .trim()
        .parse()
        .expect("numeric id")
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires root; run with just test-privileged"]
fn privileged_worker_exits_when_root_daemon_is_killed() {
    assert_eq!(rustix::process::geteuid().as_raw(), 0);
    let host_user = std::env::var("ZERODECK_TEST_HOST_USER")
        .expect("ZERODECK_TEST_HOST_USER names the unprivileged host user");

    let home = TempHome::new("pdeathsig-root");
    // The worker drops to the host user, so it writes its pid where that user owns the directory.
    let run_dir = home.0.join("run");
    std::fs::create_dir_all(&run_dir).expect("create run dir");
    std::os::unix::fs::chown(
        &run_dir,
        Some(id_of("-u", &host_user)),
        Some(id_of("-g", &host_user)),
    )
    .expect("chown run dir to the host user");

    assert_worker_exits_when_daemon_is_killed(
        &home,
        &run_dir,
        |cmd| {
            cmd.env("DECKY_USER", &host_user);
        },
        |pid| {
            let status =
                std::fs::read_to_string(format!("/proc/{pid}/status")).expect("read worker status");
            let uids = status
                .lines()
                .find_map(|line| line.strip_prefix("Uid:"))
                .expect("Uid: line in /proc/<pid>/status");
            assert!(
                uids.split_whitespace().all(|uid| uid != "0"),
                "worker kept root ids after the drop: Uid:{uids}"
            );
            let gids = status
                .lines()
                .find_map(|line| line.strip_prefix("Gid:"))
                .expect("Gid: line in /proc/<pid>/status");
            assert!(
                gids.split_whitespace().all(|gid| gid != "0"),
                "worker kept root group ids after the drop: Gid:{gids}"
            );
        },
    );
}

fn build_sideload_zip(uninstall_marker: &std::path::Path) -> Vec<u8> {
    use std::io::{Cursor, Write};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    let mut buf = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default();

        writer
            .start_file("plugin.json", opts)
            .expect("start plugin.json");
        writer
            .write_all(br#"{"name":"SideloadPlug","author":"Tester","api_version":1}"#)
            .expect("write plugin.json");

        writer
            .start_file("package.json", opts)
            .expect("start package.json");
        writer
            .write_all(br#"{"version":"1.2.3","type":"module"}"#)
            .expect("write package.json");

        writer
            .start_file("assets/hello.txt", opts)
            .expect("start assets/hello.txt");
        writer
            .write_all(b"hello from plugin asset")
            .expect("write assets/hello.txt");

        writer.start_file("main.py", opts).expect("start main.py");
        let main_py = format!(
            r#"from pathlib import Path

class Plugin:
    async def _main(self):
        pass

    async def _unload(self):
        pass

    async def _uninstall(self):
        Path({marker:?}).write_text("uninstalled", encoding="utf-8")

    async def greet(self, who):
        return f"hi {{who}}"
"#,
            marker = uninstall_marker.display().to_string(),
        );
        writer.write_all(main_py.as_bytes()).expect("write main.py");

        writer.finish().expect("finish zip");
    }
    buf.into_inner()
}

async fn ws_next_json<S>(ws: &mut S, timeout: Duration) -> serde_json::Value
where
    S: futures_util::Stream<
            Item = Result<
                tokio_tungstenite::tungstenite::Message,
                tokio_tungstenite::tungstenite::Error,
            >,
        > + Unpin,
{
    use futures_util::StreamExt;
    let frame = tokio::time::timeout(timeout, ws.next())
        .await
        .expect("ws frame timeout")
        .expect("ws open")
        .expect("ws frame");
    serde_json::from_str(frame.to_text().expect("text")).expect("json")
}

async fn ws_call_reply<S>(
    ws: &mut S,
    id: u64,
    route: &str,
    args: serde_json::Value,
    timeout: Duration,
) -> serde_json::Value
where
    S: futures_util::Sink<
            tokio_tungstenite::tungstenite::Message,
            Error = tokio_tungstenite::tungstenite::Error,
        > + futures_util::Stream<
            Item = Result<
                tokio_tungstenite::tungstenite::Message,
                tokio_tungstenite::tungstenite::Error,
            >,
        > + Unpin,
{
    use futures_util::SinkExt;
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;

    ws.send(Message::Text(
        json!({ "type": 0, "id": id, "route": route, "args": args })
            .to_string()
            .into(),
    ))
    .await
    .expect("send ws call");

    loop {
        let parsed = ws_next_json(ws, timeout).await;
        if parsed["type"] == json!(1) && parsed["id"] == json!(id) {
            return parsed;
        }
    }
}

async fn fetch_auth_token(client: &reqwest::Client, port: u16) -> String {
    client
        .get(format!("http://127.0.0.1:{port}/auth/token"))
        .send()
        .await
        .expect("GET /auth/token")
        .text()
        .await
        .expect("token text")
        .trim()
        .to_owned()
}

async fn ws_install_zip<S>(
    ws: &mut S,
    zip_path: &std::path::Path,
    timeout: Duration,
) -> serde_json::Value
where
    S: futures_util::Sink<
            tokio_tungstenite::tungstenite::Message,
            Error = tokio_tungstenite::tungstenite::Error,
        > + futures_util::Stream<
            Item = Result<
                tokio_tungstenite::tungstenite::Message,
                tokio_tungstenite::tungstenite::Error,
            >,
        > + Unpin,
{
    use futures_util::SinkExt;
    use serde_json::{Value, json};
    use tokio_tungstenite::tungstenite::Message;

    let file_uri = format!("file://{}", zip_path.display());
    ws.send(Message::Text(
        json!({
            "type": 0,
            "id": 1,
            "route": "loader/install_plugin",
            "args": [{ "url_or_path": file_uri, "user_confirmed": true }]
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send loader/install_plugin");

    let (mut install_reply, mut saw_plugins_changed): (Option<Value>, bool) = (None, false);
    while install_reply.is_none() || !saw_plugins_changed {
        let parsed = ws_next_json(ws, timeout).await;
        if parsed["type"] == json!(1) && parsed["id"] == json!(1) {
            install_reply = Some(parsed["result"].clone());
        } else if parsed["type"] == json!(5) && parsed["event"] == json!("loader/plugins_changed") {
            saw_plugins_changed = true;
        }
    }
    install_reply.expect("install reply")
}

#[tokio::test]
async fn daemon_serves_frontend_sideloads_plugin_assets_and_uninstalls() {
    use serde_json::json;

    let home = TempHome::new("full-e2e");
    let frontend_dir = home.0.join("frontend-dist");
    std::fs::create_dir_all(&frontend_dir).expect("create frontend dir");
    std::fs::write(
        frontend_dir.join("index.js"),
        "console.log('zerodeck-frontend');\n",
    )
    .expect("write frontend index.js");

    let uninstall_marker = home.0.join("plugin.uninstalled");
    let zip_path = home.0.join("sideload-plug.zip");
    std::fs::write(&zip_path, build_sideload_zip(&uninstall_marker)).expect("write sideload zip");

    let py_host = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../hosts/python")
        .canonicalize()
        .expect("resolve hosts/python");
    let port = free_port("127.0.0.1");
    let mut daemon = Daemon(
        daemon_command(&home, "127.0.0.1", port)
            .env("PYTHONPATH", py_host)
            .env("ZERODECK_FRONTEND_DIR", &frontend_dir)
            .spawn()
            .expect("spawn zerodeckd"),
    );

    wait_until_healthy(&home, "127.0.0.1", port);

    let client = reqwest::Client::new();
    let fe_resp = client
        .get(format!("http://127.0.0.1:{port}/frontend/index.js"))
        .send()
        .await
        .expect("GET /frontend/index.js");
    assert_eq!(fe_resp.status(), reqwest::StatusCode::OK);
    let ct = fe_resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/javascript"), "unexpected ct: {ct}");
    assert_eq!(
        fe_resp.text().await.expect("frontend body"),
        "console.log('zerodeck-frontend');\n"
    );

    let token = fetch_auth_token(&client, port).await;
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws?auth={token}"))
            .await
            .expect("connect ws");

    let outcome = ws_install_zip(&mut ws, &zip_path, Duration::from_secs(10)).await;
    assert_eq!(outcome["name"], json!("SideloadPlug"));
    assert_eq!(outcome["version"], json!("1.2.3"));
    assert_eq!(outcome["replaced_existing"], json!(false));

    let asset_url = format!("http://127.0.0.1:{port}/plugins/SideloadPlug/assets/hello.txt");
    let asset_resp = client.get(&asset_url).send().await.expect("GET asset");
    assert_eq!(asset_resp.status(), reqwest::StatusCode::OK);
    assert_eq!(
        asset_resp.text().await.expect("asset text"),
        "hello from plugin asset"
    );

    let call = ws_call_reply(
        &mut ws,
        2,
        "loader/call_plugin_method",
        json!(["SideloadPlug", "greet", "ZeroDeck"]),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(call["result"], json!("hi ZeroDeck"));

    let uninstall = ws_call_reply(
        &mut ws,
        3,
        "loader/uninstall_plugin",
        json!(["SideloadPlug"]),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(uninstall["result"], json!(true));
    assert_eq!(
        std::fs::read_to_string(&uninstall_marker).expect("marker"),
        "uninstalled"
    );
    assert_eq!(
        client.get(&asset_url).send().await.expect("404").status(),
        reqwest::StatusCode::NOT_FOUND
    );

    sigterm(&daemon);
    assert!(
        wait_for_exit(&mut daemon, Duration::from_secs(10)).success(),
        "daemon must exit cleanly"
    );
}

#[test]
fn refuses_non_loopback_bind_without_opt_in() {
    let home = TempHome::new("non-loopback");
    let port = free_port("127.0.0.1");
    let mut cmd = daemon_command(&home, "127.0.0.1", port);
    cmd.args(["--host", "0.0.0.0", "--port", &port.to_string()])
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn zerodeckd");
    let stderr = child.stderr.take().expect("piped stderr");
    let mut daemon = Daemon(child);

    let status = wait_for_exit(&mut daemon, Duration::from_secs(5));
    assert!(!status.success(), "daemon must refuse, got {status}");

    let mut output = String::new();
    std::io::Read::read_to_string(&mut { stderr }, &mut output).expect("read stderr");
    assert!(output.contains("--allow-non-loopback"), "stderr: {output}");
}

#[test]
fn check_config_accepts_env_opt_in_for_non_loopback_host() {
    let home = TempHome::new("opt-in-env");
    let status = daemon_command(&home, "0.0.0.0", 1)
        .env("ZERODECK_ALLOW_NON_LOOPBACK", "1")
        .arg("--check-config")
        .status()
        .expect("run --check-config");
    assert!(
        status.success(),
        "ZERODECK_ALLOW_NON_LOOPBACK=1 must be accepted"
    );

    let refused = daemon_command(&home, "0.0.0.0", 1)
        .arg("--check-config")
        .status()
        .expect("run --check-config");
    assert!(
        !refused.success(),
        "--check-config must report the bind policy"
    );
}

#[test]
fn check_config_refuses_non_loopback_host_when_env_opt_in_is_falsy() {
    let home = TempHome::new("opt-in-env-falsy");
    let output = daemon_command(&home, "127.0.0.1", 1)
        .env("ZERODECK_ALLOW_NON_LOOPBACK", "0")
        .args(["--check-config", "--host", "0.0.0.0"])
        .stderr(Stdio::piped())
        .output()
        .expect("run --check-config");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "ZERODECK_ALLOW_NON_LOOPBACK=0 must not opt in"
    );
    assert!(stderr.contains("refusing to bind"), "stderr: {stderr}");
}

/// Copies `zerodeck_py_host` (without `__pycache__`) under `home`: a root worker importing it from
/// the bind-mounted checkout would leave root-owned bytecode there.
#[cfg(target_os = "linux")]
fn copy_python_host(home: &TempHome) -> PathBuf {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../hosts/python/zerodeck_py_host");
    let root = home.0.join("python");
    let dest = root.join("zerodeck_py_host");
    std::fs::create_dir_all(&dest).expect("create python host copy");
    for entry in std::fs::read_dir(&src).expect("read hosts/python/zerodeck_py_host") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|ext| ext == "py") {
            std::fs::copy(&path, dest.join(path.file_name().expect("file name")))
                .expect("copy python host module");
        }
    }
    root
}

/// Reads the `loader/get_plugins` entry for `name` over a fresh WebSocket session.
async fn get_plugin_entry(port: u16, name: &str) -> serde_json::Value {
    let token = fetch_auth_token(&reqwest::Client::new(), port).await;
    let session = NEXT_PLUGIN_QUERY.fetch_add(1, Ordering::Relaxed);
    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://127.0.0.1:{port}/ws?auth={token}&session=plugin-query-{session}"
    ))
    .await
    .expect("connect ws");
    let reply = ws_call_reply(
        &mut ws,
        1,
        "loader/get_plugins",
        serde_json::json!([]),
        Duration::from_secs(5),
    )
    .await;
    reply["result"]
        .as_array()
        .expect("get_plugins returns an array")
        .iter()
        .find(|entry| entry["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("plugin {name} missing from {reply}"))
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires root; run with just test-privileged"]
async fn privileged_restart_revalidates_tree() {
    assert_eq!(rustix::process::geteuid().as_raw(), 0);
    let host_user = std::env::var("ZERODECK_TEST_HOST_USER").expect("unprivileged host user");
    let home = TempHome::under(Path::new("/var/lib"), "guarded-restart");
    let plugin = home.0.join("plugins/guarded");
    std::fs::create_dir_all(&plugin).expect("create root-owned plugin directory");
    std::fs::write(
        plugin.join("plugin.json"),
        r#"{"name":"Guarded","author":"Tester","flags":["root"],"api_version":1}"#,
    )
    .expect("write plugin manifest");
    let entrypoint = plugin.join("main.py");
    std::fs::write(
        &entrypoint,
        r"import asyncio, os
from pathlib import Path

class Plugin:
    async def _main(self):
        while Path(__file__).exists():
            await asyncio.sleep(0.01)
        os._exit(1)
",
    )
    .expect("write worker fixture");
    let port = free_port("127.0.0.1");
    let py_host = copy_python_host(&home);
    let mut daemon = Daemon(
        daemon_command(&home, "127.0.0.1", port)
            .env("PYTHONPATH", py_host)
            .env("DECKY_USER", host_user)
            .spawn()
            .expect("start daemon"),
    );
    wait_until_healthy(&home, "127.0.0.1", port);
    tokio::time::timeout(Duration::from_secs(5), async {
        while get_plugin_entry(port, "Guarded").await["state"] != "Running" {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("trusted worker reached Running");
    // Running is published after the first IPC round trip; wait through the two-second observation
    // so this exercises a restart of a confirmed worker, not a startup retry.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(get_plugin_entry(port, "Guarded").await["state"], "Running");

    std::fs::remove_file(&entrypoint).expect("remove the installed entrypoint");
    let failed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let worker = get_plugin_entry(port, "Guarded").await;
            if worker["state"] == "Failed" {
                break worker;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("restart refuses missing code without entering a crash loop");
    assert!(
        failed["failure_reason"]
            .as_str()
            .is_some_and(|reason| reason.contains(&entrypoint.display().to_string())),
        "{failed}"
    );
    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires root; run with just test-privileged"]
async fn privileged_root_plugin_in_user_owned_dir_is_blocked() {
    assert_eq!(rustix::process::geteuid().as_raw(), 0);
    let host_user = std::env::var("ZERODECK_TEST_HOST_USER")
        .expect("ZERODECK_TEST_HOST_USER names the unprivileged host user");

    let home = TempHome::under(Path::new("/var/lib"), "root-plugin-owner");
    let plug_dir = home.0.join("plugins").join("root_plug");
    std::fs::create_dir_all(&plug_dir).expect("create plugin dir");
    std::fs::write(
        plug_dir.join("plugin.json"),
        r#"{"name":"RootPlug","author":"Tester","flags":["root"],"api_version":1}"#,
    )
    .expect("write plugin.json");
    std::fs::write(
        plug_dir.join("main.py"),
        "class Plugin:\n    async def _main(self):\n        pass\n",
    )
    .expect("write main.py");
    let chown = Command::new("chown")
        .args(["-R", &host_user])
        .arg(&plug_dir)
        .status()
        .expect("run chown");
    assert!(chown.success(), "chown the plugin to the host user");

    let py_host = copy_python_host(&home);
    let start = |port: u16, opt_in: bool| {
        let mut cmd = daemon_command(&home, "127.0.0.1", port);
        cmd.env("PYTHONPATH", &py_host)
            .env("DECKY_USER", &host_user);
        if opt_in {
            cmd.env("ZERODECK_ALLOW_UNSAFE_ROOT_PLUGINS", "1");
        }
        Daemon(cmd.spawn().expect("spawn zerodeckd"))
    };
    let assert_blocked = |entry: &serde_json::Value| {
        assert_eq!(entry["state"], "Failed", "{entry}");
        let reason = entry["failure_reason"].as_str().unwrap_or_default();
        assert!(
            reason.contains(&plug_dir.display().to_string()) && reason.contains("not root"),
            "failure_reason must name the plugin path: {entry}"
        );
    };

    let port = free_port("127.0.0.1");
    let mut daemon = start(port, false);
    wait_until_healthy(&home, "127.0.0.1", port);
    assert_blocked(&get_plugin_entry(port, "RootPlug").await);
    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());

    // settings/ belongs to the host user, so loader.json must not be able to grant root.
    std::fs::create_dir_all(home.0.join("settings")).expect("create settings dir");
    std::fs::write(
        home.0.join("settings").join("loader.json"),
        r#"{"developer":{"allow_unsafe_root_plugins":true}}"#,
    )
    .expect("write loader.json");
    let port = free_port("127.0.0.1");
    let mut daemon = start(port, false);
    wait_until_healthy(&home, "127.0.0.1", port);
    assert_blocked(&get_plugin_entry(port, "RootPlug").await);
    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());

    let port = free_port("127.0.0.1");
    let mut daemon = start(port, true);
    wait_until_healthy(&home, "127.0.0.1", port);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let entry = get_plugin_entry(port, "RootPlug").await;
        if entry["state"] == "Running" {
            assert_eq!(entry["failure_reason"], serde_json::Value::Null, "{entry}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "opted-in root plugin never reached Running: {entry}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires root; run with just test-privileged"]
async fn privileged_root_plugin_rejects_user_writable_python_path() {
    assert_eq!(rustix::process::geteuid().as_raw(), 0);
    let host_user = std::env::var("ZERODECK_TEST_HOST_USER").expect("unprivileged host user");
    let home = TempHome::under(Path::new("/var/lib"), "unsafe-python-path");
    let plugin = home.0.join("plugins/guarded");
    std::fs::create_dir_all(&plugin).expect("create root-owned plugin directory");
    std::fs::write(
        plugin.join("plugin.json"),
        r#"{"name":"Guarded","author":"Tester","flags":["root"],"api_version":1}"#,
    )
    .expect("write plugin manifest");
    std::fs::write(
        plugin.join("main.py"),
        "class Plugin:\n    async def ping(self):\n        return 'pong'\n",
    )
    .expect("write plugin entrypoint");

    let py_host = copy_python_host(&home);
    let chown = Command::new("chown")
        .args(["-R", &host_user])
        .arg(&py_host)
        .status()
        .expect("run chown");
    assert!(chown.success(), "make the host tree user-owned");

    let port = free_port("127.0.0.1");
    let mut daemon = Daemon(
        daemon_command(&home, "127.0.0.1", port)
            .env("PYTHONPATH", &py_host)
            .env("DECKY_USER", host_user)
            .spawn()
            .expect("start daemon"),
    );
    wait_until_healthy(&home, "127.0.0.1", port);
    let blocked = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let worker = get_plugin_entry(port, "Guarded").await;
            if worker["state"] == "Failed" {
                break worker;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("an unsafe Python host path must block a root worker");
    assert!(
        blocked["failure_reason"]
            .as_str()
            .is_some_and(|reason| reason.contains(&py_host.display().to_string())),
        "{blocked}"
    );
    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("create copied directory");
    for entry in std::fs::read_dir(src).expect("read directory to copy") {
        let entry = entry.expect("directory entry");
        let target = dst.join(entry.file_name());
        let file_type = entry.file_type().expect("entry file type");
        if file_type.is_dir() {
            if entry.file_name() == "__pycache__" {
                continue;
            }
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

fn write_python_host(destination: &Path) {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../hosts/python/zerodeck_py_host")
        .canonicalize()
        .expect("resolve hosts/python/zerodeck_py_host");
    copy_tree(&source, &destination.join("zerodeck_py_host"));
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("mark file executable");
}

fn embedded_build_id() -> &'static str {
    option_env!("ZERODECK_BUILD_ID")
        .filter(|build_id| !build_id.is_empty())
        .unwrap_or("dev")
}

fn install_generation_binary(generation: &Path) {
    let binary = generation.join("bin/zerodeckd");
    std::fs::copy(BIN, &binary).expect("copy the real daemon binary into the generation");
    make_executable(&binary);
}

fn write_managed_generation(
    root: &Path,
    build_id: &str,
    release_version: &str,
    script: &str,
    css: &str,
) {
    std::fs::create_dir_all(root.join("bin")).expect("create generation bin");
    std::fs::create_dir_all(root.join("frontend/static")).expect("create generation frontend");
    std::fs::create_dir_all(root.join("python")).expect("create generation python");

    let binary = root.join("bin/zerodeckd");
    std::fs::write(&binary, b"generation daemon placeholder").expect("write generation binary");
    make_executable(&binary);
    write_python_host(&root.join("python"));
    std::fs::write(root.join("frontend/index.js"), script).expect("write generation frontend");
    std::fs::write(root.join("frontend/static/app.css"), css).expect("write generation static");
    std::fs::write(
        root.join("release.json"),
        format!(r#"{{"schema":1,"build_id":"{build_id}","version":"{release_version}"}}"#),
    )
    .expect("write release.json");
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn managed_daemon_uses_one_generation() {
    let home = TempHome::new("managed-generation");

    // A failed, unrelated plugin must not gate loader readiness.
    let failed_plugin = home.0.join("plugins/broken_plugin");
    std::fs::create_dir_all(&failed_plugin).expect("create failed plugin directory");
    std::fs::write(
        failed_plugin.join("plugin.json"),
        r#"{"name":"BrokenPlugin","author":"Tester","api_version":1}"#,
    )
    .expect("write failed plugin manifest");
    std::fs::write(
        failed_plugin.join("main.py"),
        "raise RuntimeError('broken unrelated plugin')\n",
    )
    .expect("write failed plugin entrypoint");
    // A file where the supervisor needs its per-plugin settings directory makes every worker
    // spawn fail immediately, so the crash-loop breaker trips instead of waiting on Python.
    std::fs::create_dir_all(home.0.join("settings")).expect("create settings directory");
    std::fs::write(home.0.join("settings/broken_plugin"), b"not a directory")
        .expect("block the broken plugin settings directory");

    // Stale legacy assets remain available, but the managed process must not serve them.
    let legacy = home.0.join("legacy");
    std::fs::create_dir_all(legacy.join("frontend")).expect("create legacy frontend");
    std::fs::create_dir_all(legacy.join("python")).expect("create legacy python");
    let stale_python = legacy.join("python/zerodeck_py_host");
    std::fs::create_dir_all(&stale_python).expect("create stale legacy python module");
    std::fs::write(
        stale_python.join("__init__.py"),
        "raise ImportError('stale legacy python host')\n",
    )
    .expect("write stale legacy python module");
    std::fs::write(
        legacy.join("frontend/index.js"),
        "console.log('stale legacy frontend');\n",
    )
    .expect("write legacy frontend");
    std::fs::create_dir_all(legacy.join("frontend/static")).expect("create legacy static dir");
    std::fs::write(
        legacy.join("frontend/static/app.css"),
        ".stale-legacy-static{}",
    )
    .expect("write stale legacy static asset");

    let update_root = home.0.join("update");
    let generation_one = update_root.join("generations").join("a".repeat(64));
    let generation_two = update_root.join("generations").join("b".repeat(64));
    write_managed_generation(
        &generation_one,
        embedded_build_id(),
        env!("CARGO_PKG_VERSION"),
        "console.log('generation one frontend');\n",
        ".generation-one{}",
    );
    write_managed_generation(
        &generation_two,
        embedded_build_id(),
        env!("CARGO_PKG_VERSION"),
        "console.log('generation two frontend');\n",
        ".generation-two{}",
    );
    install_generation_binary(&generation_one);
    std::fs::write(update_root.join("current"), format!("{}\n", "a".repeat(64)))
        .expect("write active generation reference");

    let port = free_port("127.0.0.1");
    let generation_binary = generation_one.join("bin/zerodeckd");
    let mut command = daemon_command_at(&generation_binary, &home, "127.0.0.1", port);
    command.arg("--managed-generation").arg(&generation_one);
    let mut daemon = Daemon(spawn_generation(&mut command));
    wait_until_healthy(&home, "127.0.0.1", port);

    let plugin_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let entry = get_plugin_entry(port, "BrokenPlugin").await;
        let state = entry["state"].as_str().unwrap_or_default();
        // The supervisor reports BackingOff while it retries the failing worker and Failed when
        // its crash-loop breaker trips; both are the plugin's own failure state, not Running.
        if matches!(state, "BackingOff" | "Failed") {
            break;
        }
        assert!(
            Instant::now() < plugin_deadline,
            "broken plugin never entered its own failure state: {entry}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let client = reqwest::Client::new();
    let ready_url = format!("http://127.0.0.1:{port}/readyz");
    assert_eq!(
        client
            .get(&ready_url)
            .send()
            .await
            .expect("GET unauthenticated /readyz")
            .status(),
        reqwest::StatusCode::FORBIDDEN
    );

    let token = fetch_auth_token(&client, port).await;
    let assert_generation_one = |body: String, script: &str, css: &str| {
        let ready: serde_json::Value = serde_json::from_str(&body).expect("parse /readyz");
        assert_eq!(
            ready,
            serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "build_id": embedded_build_id(),
                "python_host_ready": true,
                "safe_mode": false,
                "invocation_id": "",
            })
        );
        assert!(!body.contains("generations"), "{body}");
        assert!(!body.contains("frontend"), "{body}");
        assert_eq!(
            script,
            std::fs::read_to_string(generation_one.join("frontend/index.js"))
                .expect("read generation frontend")
        );
        assert_eq!(
            css,
            std::fs::read_to_string(generation_one.join("frontend/static/app.css"))
                .expect("read generation static")
        );
    };

    let ready = client
        .get(&ready_url)
        .header("X-Decky-Auth", &token)
        .send()
        .await
        .expect("GET authenticated /readyz")
        .error_for_status()
        .expect("authenticated /readyz succeeds")
        .text()
        .await
        .expect("readyz body");
    let script = client
        .get(format!("http://127.0.0.1:{port}/frontend/index.js"))
        .send()
        .await
        .expect("GET generation frontend")
        .text()
        .await
        .expect("frontend body");
    let css = client
        .get(format!("http://127.0.0.1:{port}/static/app.css"))
        .send()
        .await
        .expect("GET generation static asset")
        .text()
        .await
        .expect("static body");
    assert_generation_one(ready, &script, &css);

    // The active reference moving to another generation must not affect the running process.
    std::fs::write(update_root.join("current"), format!("{}\n", "b".repeat(64)))
        .expect("switch active generation reference");

    let ready = client
        .get(&ready_url)
        .header("X-Decky-Auth", &token)
        .send()
        .await
        .expect("GET /readyz after current changed")
        .error_for_status()
        .expect("/readyz still succeeds")
        .text()
        .await
        .expect("readyz body");
    let script = client
        .get(format!("http://127.0.0.1:{port}/frontend/index.js"))
        .send()
        .await
        .expect("GET frontend after current changed")
        .text()
        .await
        .expect("frontend body");
    let css = client
        .get(format!("http://127.0.0.1:{port}/static/app.css"))
        .send()
        .await
        .expect("GET static after current changed")
        .text()
        .await
        .expect("static body");
    assert_generation_one(ready, &script, &css);

    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());
}

#[test]
fn managed_daemon_rejects_conflicting_overrides() {
    let home = TempHome::new("managed-override");
    let generation = home.0.join("update/generations").join("c".repeat(64));
    write_managed_generation(
        &generation,
        embedded_build_id(),
        env!("CARGO_PKG_VERSION"),
        "console.log('managed');\n",
        "body{}",
    );
    let legacy_frontend = home.0.join("legacy/frontend");
    let legacy_python = home.0.join("legacy/python");
    std::fs::create_dir_all(&legacy_frontend).expect("create legacy frontend");
    std::fs::create_dir_all(&legacy_python).expect("create legacy python");

    for (variable, value) in [
        ("ZERODECK_FRONTEND_DIR", legacy_frontend.as_path()),
        ("PYTHONPATH", legacy_python.as_path()),
    ] {
        let output = daemon_command(&home, "127.0.0.1", 1)
            .arg("--managed-generation")
            .arg(&generation)
            .arg("--check-config")
            .env(variable, value)
            .stderr(Stdio::piped())
            .output()
            .expect("run --check-config");
        assert!(
            !output.status.success(),
            "{variable} selecting a different generation must be rejected"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(variable), "stderr: {stderr}");
        assert!(stderr.contains("--managed-generation"), "stderr: {stderr}");
    }
}

#[test]
fn managed_daemon_rejects_a_stale_running_binary() {
    let home = TempHome::new("managed-stale-binary");
    let generation = home.0.join("update/generations").join("d".repeat(64));
    write_managed_generation(
        &generation,
        embedded_build_id(),
        env!("CARGO_PKG_VERSION"),
        "console.log('managed');\n",
        "body{}",
    );
    let output = daemon_command(&home, "127.0.0.1", 1)
        .arg("--managed-generation")
        .arg(&generation)
        .arg("--check-config")
        .stderr(Stdio::piped())
        .output()
        .expect("run a stale daemon against the managed generation");
    assert!(
        !output.status.success(),
        "a daemon that is not the generation binary must fail closed"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("running daemon"), "stderr: {stderr}");
    assert!(stderr.contains("managed generation"), "stderr: {stderr}");
}

#[test]
fn managed_daemon_rejects_a_release_version_that_differs_from_the_binary() {
    let home = TempHome::new("managed-stale-version");
    let generation = home.0.join("update/generations").join("e".repeat(64));
    write_managed_generation(
        &generation,
        embedded_build_id(),
        "999.999.999",
        "console.log('managed');\n",
        "body{}",
    );
    let output = daemon_command(&home, "127.0.0.1", 1)
        .arg("--managed-generation")
        .arg(&generation)
        .arg("--check-config")
        .stderr(Stdio::piped())
        .output()
        .expect("run a mismatched managed version");
    assert!(
        !output.status.success(),
        "a release version that differs from the binary must fail closed"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("version"), "stderr: {stderr}");
    assert!(stderr.contains("does not match"), "stderr: {stderr}");
}

#[test]
fn daemon_notifies_systemd_ready_after_listening() {
    use std::os::unix::net::UnixDatagram;

    let home = TempHome::new("notify");
    let socket_path = home.0.join("notify.sock");
    let socket = UnixDatagram::bind(&socket_path).expect("bind NOTIFY_SOCKET");
    socket
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("set notification read timeout");

    let port = free_port("127.0.0.1");
    let mut daemon = Daemon(
        daemon_command(&home, "127.0.0.1", port)
            .env("NOTIFY_SOCKET", &socket_path)
            .spawn()
            .expect("spawn zerodeckd"),
    );

    let mut buffer = [0u8; 64];
    let length = socket
        .recv(&mut buffer)
        .expect("receive READY notification");
    assert_eq!(&buffer[..length], b"READY=1\n");

    wait_until_healthy(&home, "127.0.0.1", port);
    sigterm(&daemon);
    assert!(wait_for_exit(&mut daemon, Duration::from_secs(10)).success());
}

#[tokio::test]
async fn safe_mode_lists_plugins_without_running_them() {
    use serde_json::json;

    let home = TempHome::new("safe-mode");
    let marker = home.0.join("plugin-ran");
    let plugin = home.0.join("plugins").join("safe_demo");
    std::fs::create_dir_all(&plugin).expect("create plugin dir");
    std::fs::write(
        plugin.join("plugin.json"),
        r#"{"name":"SafeDemo","author":"Tester","api_version":1}"#,
    )
    .expect("plugin.json");
    std::fs::write(
        plugin.join("main.py"),
        format!(
            "from pathlib import Path\nPath({:?}).write_text('ran', encoding='utf-8')\nclass Plugin:\n    async def ping(self):\n        return 'pong'\n",
            marker.display().to_string()
        ),
    )
    .expect("main.py");

    let port = free_port("127.0.0.1");
    let mut daemon = Daemon(
        daemon_command(&home, "127.0.0.1", port)
            .arg("--safe-mode")
            .spawn()
            .expect("spawn zerodeckd"),
    );
    wait_until_healthy(&home, "127.0.0.1", port);

    let client = reqwest::Client::new();
    let token = fetch_auth_token(&client, port).await;
    let ready: serde_json::Value = client
        .get(format!("http://127.0.0.1:{port}/readyz"))
        .header("X-Decky-Auth", &token)
        .send()
        .await
        .expect("GET /readyz")
        .error_for_status()
        .expect("authenticated /readyz succeeds")
        .json()
        .await
        .expect("readyz json");
    assert_eq!(ready["safe_mode"], json!(true));

    let entry = get_plugin_entry(port, "SafeDemo").await;
    assert_eq!(entry["state"], json!("Stopped"));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://127.0.0.1:{port}/ws?auth={token}&session=safe-mode-test"
    ))
    .await
    .expect("connect ws");
    {
        use futures_util::SinkExt;
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({"type": 0, "id": 2, "route": "loader/enable_plugin", "args": ["SafeDemo"]})
                .to_string()
                .into(),
        ))
        .await
        .expect("send loader/enable_plugin");
    }
    let reply = ws_next_json(&mut ws, Duration::from_secs(5)).await;
    assert_eq!(reply["type"], json!(-1));
    assert_eq!(reply["error"]["name"], json!("SafeModeError"));
    assert!(
        !marker.exists(),
        "safe mode must not execute a plugin backend"
    );

    sigterm(&daemon);
    let status = wait_for_exit(&mut daemon, Duration::from_secs(10));
    assert!(status.success(), "daemon exited with {status}");
}

// ── Safe-mode frontend-loading validation (finding 02) ─────────────────────────────────────────

// A real `PluginLoader` from the frontend package runs in Node against the exact summaries the
// daemon serves over WebSocket. The probe reports how many ESM imports, legacy fetches, factories
// and dismounts happened, so the tests assert the daemon -> wire -> loader contract rather than a
// single field name.
//
// The probe imports frontend source files directly, so bare package imports like `react` must
// resolve even when `frontend/node_modules` is absent (the `rust` CI job does not install pnpm).
// Register a hook that serves minimal stubs for those packages; the loader code paths exercised
// here never execute React, they only need the module graph to load.
const LOADER_PROBE: &str = r#"
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { registerHooks } from 'node:module';

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === 'react' || specifier === 'react/jsx-runtime' || specifier === 'react-dom') {
      return { url: 'zerodeck-test:stub:' + specifier, shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    if (url.startsWith('zerodeck-test:stub:')) {
      const name = url.slice('zerodeck-test:stub:'.length);
      const source = name === 'react/jsx-runtime'
        ? "export const jsx=(t,p)=>({type:t,props:p});export const jsxs=jsx;export const Fragment='fragment';"
        : name === 'react-dom'
        ? "export const createPortal=(n)=>n;export default {};"
        : "export const useState=(v)=>[typeof v==='function'?v():v,()=>{}];export const useEffect=()=>{};export const useRef=(v)=>({current:v});export const useCallback=(f)=>f;export const useMemo=(f)=>f();export const createElement=(t,p,...c)=>({type:t,props:{...p,children:c}});export const Component=class Component{constructor(p){this.props=p;this.state={};}setState(s){this.state={...this.state,...(typeof s==='function'?s(this.state):s)};}};export default {useState,useEffect,useRef,useCallback,useMemo,createElement,Component};";
      return { format: 'module', source, shortCircuit: true };
    }
    return nextLoad(url, context);
  },
});

const config = JSON.parse(await readFile('/dev/stdin', 'utf8'));
const root = process.cwd();
const { parsePluginSummaries } = await import(
  pathToFileURL(path.join(root, 'frontend/src/protocol/validation.ts')).href
);
const { PluginLoader } = await import(
  pathToFileURL(path.join(root, 'frontend/src/decky/plugin-loader.ts')).href
);
const router = {
  calls: [],
  async call() {
    return undefined;
  },
  addEventListener() {},
  removeEventListener() {},
};
let imports = 0;
let factories = 0;
let dismounts = 0;
let legacyFetches = 0;
globalThis.__zdLegacyDismounts = 0;
const loader = new PluginLoader({
  origin: 'http://127.0.0.1:1337',
  router,
  getToken: () => 'tok',
  importModule: async () => {
    imports += 1;
    return {
      default: () => {
        factories += 1;
        return {
          content: 'panel',
          onDismount: () => {
            dismounts += 1;
          },
        };
      },
    };
  },
  fetchText: async () => {
    legacyFetches += 1;
    return '((api) => ({ content: "panel", onDismount: () => { globalThis.__zdLegacyDismounts += 1; } }))';
  },
  openPicker: async () => ({ cancelled: true }),
});
for (const inventory of config.inventories) {
  await loader.applyInventory(parsePluginSummaries(inventory));
}
if (config.reload) {
  await loader.reload(config.reload);
}
console.log(
  JSON.stringify({
    loaded: loader.plugins().map((plugin) => plugin.name),
    summaries: loader.pluginSummaries(),
    imports,
    factories,
    dismounts,
    legacyFetches,
    legacyDismounts: globalThis.__zdLegacyDismounts,
    errors: loader.loadErrors(),
  }),
);
"#;

fn write_frontend_plugin(
    home: &TempHome,
    directory: &str,
    name: &str,
    esm: bool,
    flags: &[&str],
    backend_marker: Option<&Path>,
) {
    let plugin = home.0.join("plugins").join(directory);
    std::fs::create_dir_all(plugin.join("dist")).expect("create plugin dist");
    let flags_json = serde_json::json!(flags);
    std::fs::write(
        plugin.join("plugin.json"),
        format!(r#"{{"name":"{name}","author":"Tester","flags":{flags_json},"api_version":1}}"#),
    )
    .expect("write plugin.json");
    if esm {
        std::fs::write(
            plugin.join("package.json"),
            r#"{"version":"1.0.0","type":"module"}"#,
        )
        .expect("write package.json");
    }
    if let Some(marker) = backend_marker {
        std::fs::write(
            plugin.join("main.py"),
            format!(
                "from pathlib import Path\nPath({:?}).write_text('ran', encoding='utf-8')\nclass Plugin:\n    async def ping(self):\n        return 'pong'\n",
                marker.display().to_string()
            ),
        )
        .expect("write main.py");
    }
    std::fs::write(
        plugin.join("dist/index.js"),
        "export default () => ({ content: 'panel' });\n",
    )
    .expect("write dist/index.js");
}

fn run_loader_probe(inventories: &[serde_json::Value], reload: Option<&str>) -> serde_json::Value {
    use std::io::Write as _;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repository root");
    let mut child = Command::new("node")
        .args(["--input-type=module", "--eval", LOADER_PROBE])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn node loader probe");
    let payload = serde_json::json!({ "inventories": inventories, "reload": reload });
    child
        .stdin
        .take()
        .expect("node stdin")
        .write_all(payload.to_string().as_bytes())
        .expect("write probe payload");
    let output = child.wait_with_output().expect("run node loader probe");
    assert!(
        output.status.success(),
        "node loader probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("parse loader probe result")
}

async fn get_plugin_list(port: u16) -> Vec<serde_json::Value> {
    let token = fetch_auth_token(&reqwest::Client::new(), port).await;
    let session = NEXT_PLUGIN_QUERY.fetch_add(1, Ordering::Relaxed);
    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://127.0.0.1:{port}/ws?auth={token}&session=plugin-list-{session}"
    ))
    .await
    .expect("connect ws");
    let reply = ws_call_reply(
        &mut ws,
        1,
        "loader/get_plugins",
        serde_json::json!([]),
        Duration::from_secs(5),
    )
    .await;
    reply["result"]
        .as_array()
        .expect("get_plugins returns an array")
        .clone()
}

async fn loader_probe_after_daemon_start(
    home: &TempHome,
    port: u16,
    extra_args: &[&str],
) -> (Daemon, Vec<serde_json::Value>) {
    let mut command = daemon_command(home, "127.0.0.1", port);
    command.args(extra_args);
    let daemon = Daemon(command.spawn().expect("spawn zerodeckd"));
    wait_until_healthy(home, "127.0.0.1", port);
    let list = get_plugin_list(port).await;
    (daemon, list)
}

#[tokio::test]
async fn safe_mode_refuses_executable_frontend_bundles() {
    use serde_json::json;

    let home = TempHome::new("safe-bundles");
    write_frontend_plugin(&home, "ci_echo_ui", "CI Echo UI", true, &[], None);
    write_frontend_plugin(&home, "ci_legacy_ui", "CI Legacy UI", false, &[], None);
    let port = free_port("127.0.0.1");
    let (mut daemon, _) = loader_probe_after_daemon_start(&home, port, &["--safe-mode"]).await;

    let client = reqwest::Client::new();
    let token = fetch_auth_token(&client, port).await;
    let ready: serde_json::Value = client
        .get(format!("http://127.0.0.1:{port}/readyz"))
        .header("X-Decky-Auth", &token)
        .send()
        .await
        .expect("GET /readyz")
        .json()
        .await
        .expect("readyz json");
    assert_eq!(ready["safe_mode"], json!(true));

    let uris = [
        "/plugins/CI%20Echo%20UI/frontend_bundle",
        "/plugins/load_main/CI%20Echo%20UI",
        "/plugins/CI%20Echo%20UI/dist/index.js",
        "/plugins/CI%20Legacy%20UI/frontend_bundle",
        "/plugins/load_main/CI%20Legacy%20UI",
        "/plugins/CI%20Legacy%20UI/dist/index.js",
    ];
    let mut served = Vec::new();
    for uri in uris {
        let response = client
            .get(format!("http://127.0.0.1:{port}{uri}"))
            .header("X-Decky-Auth", &token)
            .send()
            .await
            .expect("GET plugin bundle");
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        served.push((uri, status, body));
    }
    let exposed: Vec<String> = served
        .iter()
        .filter(|(_, status, _)| status.is_success())
        .map(|(uri, status, body)| format!("{uri} -> {status} ({body:?})"))
        .collect();
    assert!(
        exposed.is_empty(),
        "safe mode must not serve executable plugin frontends, but served: {exposed:#?}"
    );

    sigterm(&daemon);
    let status = wait_for_exit(&mut daemon, Duration::from_secs(10));
    assert!(status.success(), "daemon exited with {status}");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn safe_mode_inventory_events_reconnect_and_reload_never_initialize_frontends() {
    use serde_json::json;

    let home = TempHome::new("safe-loader-contract");
    let backend_marker = home.0.join("ci-echo-ran");
    write_frontend_plugin(
        &home,
        "ci_echo_ui",
        "CI Echo UI",
        true,
        &[],
        Some(&backend_marker),
    );
    write_frontend_plugin(&home, "ci_legacy_ui", "CI Legacy UI", false, &[], None);
    let port = free_port("127.0.0.1");
    let (mut daemon, initial) =
        loader_probe_after_daemon_start(&home, port, &["--safe-mode"]).await;
    assert_eq!(
        initial.len(),
        2,
        "safe mode must keep the diagnostic inventory"
    );
    for entry in &initial {
        assert_eq!(entry["state"], json!("Stopped"));
    }

    // Trigger a `loader/plugins_changed` event without changing disabled state.
    let token = fetch_auth_token(&reqwest::Client::new(), port).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://127.0.0.1:{port}/ws?auth={token}&session=safe-loader-events"
    ))
    .await
    .expect("connect ws");
    let pong = ws_call_reply(
        &mut ws,
        1,
        "utilities/ping",
        json!([]),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(pong["result"], json!("pong"));
    {
        use futures_util::SinkExt;
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "type": 0,
                "id": 2,
                "route": "loader/set_plugin_order",
                "args": [["CI Legacy UI", "CI Echo UI"]],
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("send loader/set_plugin_order");
    }
    let mut reply_seen = false;
    let mut event_inventory = None;
    for _ in 0..12 {
        let frame = ws_next_json(&mut ws, Duration::from_secs(5)).await;
        if frame["type"] == json!(1) && frame["id"] == json!(2) {
            reply_seen = true;
        }
        if frame["type"] == json!(5) && frame["event"] == json!("loader/plugins_changed") {
            event_inventory = Some(frame["args"][0].clone());
        }
        if reply_seen && event_inventory.is_some() {
            break;
        }
    }
    assert!(
        reply_seen,
        "set_plugin_order did not reply: {event_inventory:?}"
    );
    let event_inventory = event_inventory.expect("loader/plugins_changed event payload");
    assert_eq!(event_inventory.as_array().map(Vec::len), Some(2));

    let cases = [
        (
            "initial inventory",
            vec![serde_json::Value::Array(initial.clone())],
            None,
        ),
        (
            "reconnect inventory",
            vec![
                serde_json::Value::Array(initial.clone()),
                serde_json::Value::Array(initial.clone()),
            ],
            None,
        ),
        (
            "plugins_changed event",
            vec![
                serde_json::Value::Array(Vec::new()),
                event_inventory.clone(),
            ],
            None,
        ),
        (
            "reload event",
            vec![serde_json::Value::Array(initial.clone())],
            Some("CI Echo UI"),
        ),
    ];
    let mut failures = Vec::new();
    for (label, inventories, reload) in cases {
        let result = run_loader_probe(&inventories, reload);
        let loaded = result["loaded"].as_array().cloned().unwrap_or_default();
        let summaries = result["summaries"].as_array().cloned().unwrap_or_default();
        let initialized =
            result["imports"].as_u64().unwrap_or(0) + result["legacyFetches"].as_u64().unwrap_or(0);
        if !loaded.is_empty()
            || initialized != 0
            || result["factories"].as_u64().unwrap_or(0) != 0
            || summaries.len() != 2
        {
            failures.push(format!("{label}: {result}"));
        }
    }
    assert!(
        failures.is_empty(),
        "safe mode must not initialize frontend code from inventory, events, reconnect or reload; failures: {failures:#?}"
    );
    assert!(
        !backend_marker.exists(),
        "safe mode must not execute the plugin backend"
    );

    sigterm(&daemon);
    let status = wait_for_exit(&mut daemon, Duration::from_secs(10));
    assert!(status.success(), "daemon exited with {status}");
}

#[tokio::test]
async fn safe_mode_recovery_unloads_frontends_loaded_before_restart() {
    // Passive plugins keep `state=Stopped` even when legitimately running in normal mode: a safe-mode
    // fix must gate effective load permission, not treat `Stopped` as the signal.
    let home = TempHome::new("safe-recovery-unmount");
    write_frontend_plugin(&home, "ci_echo_ui", "CI Echo UI", true, &[], None);

    let normal_port = free_port("127.0.0.1");
    let (mut normal, normal_inventory) =
        loader_probe_after_daemon_start(&home, normal_port, &[]).await;
    assert_eq!(normal_inventory.len(), 1);
    assert_eq!(normal_inventory[0]["passive"], serde_json::json!(true));
    assert_eq!(normal_inventory[0]["state"], serde_json::json!("Stopped"));
    sigterm(&normal);
    let status = wait_for_exit(&mut normal, Duration::from_secs(10));
    assert!(status.success(), "normal daemon exited with {status}");

    let safe_port = free_port("127.0.0.1");
    let (mut safe, safe_inventory) =
        loader_probe_after_daemon_start(&home, safe_port, &["--safe-mode"]).await;
    assert_eq!(safe_inventory.len(), 1);

    let after_safe = run_loader_probe(
        &[
            serde_json::Value::Array(normal_inventory.clone()),
            serde_json::Value::Array(safe_inventory.clone()),
        ],
        None,
    );
    let after_reload = run_loader_probe(
        &[
            serde_json::Value::Array(normal_inventory.clone()),
            serde_json::Value::Array(safe_inventory.clone()),
        ],
        Some("CI Echo UI"),
    );
    let failures = [
        ("apply safe inventory", &after_safe),
        ("reload while in safe mode", &after_reload),
    ]
    .into_iter()
    .filter_map(|(label, result)| {
        let loaded = result["loaded"].as_array().cloned().unwrap_or_default();
        let imports = result["imports"].as_u64().unwrap_or(0);
        let dismounts = result["dismounts"].as_u64().unwrap_or(0);
        let summaries = result["summaries"].as_array().cloned().unwrap_or_default();
        (!loaded.is_empty() || imports != 1 || dismounts != 1 || summaries.len() != 1)
            .then(|| format!("{label}: {result}"))
    })
    .collect::<Vec<_>>();
    assert!(
        failures.is_empty(),
        "entering safe mode must unload already-loaded frontends and reject reloads; failures: {failures:#?}"
    );

    sigterm(&safe);
    let status = wait_for_exit(&mut safe, Duration::from_secs(10));
    assert!(status.success(), "safe daemon exited with {status}");
}

#[tokio::test]
async fn safe_mode_preserves_persisted_disabled_preference_across_restart() {
    let home = TempHome::new("safe-preference");
    let enabled_marker = home.0.join("enabled-ran");
    let disabled_marker = home.0.join("disabled-ran");
    write_frontend_plugin(
        &home,
        "enabled_ui",
        "EnabledUI",
        true,
        &[],
        Some(&enabled_marker),
    );
    write_frontend_plugin(
        &home,
        "disabled_ui",
        "DisabledUI",
        true,
        &[],
        Some(&disabled_marker),
    );
    std::fs::create_dir_all(home.0.join("settings")).expect("create settings dir");
    std::fs::write(
        home.0.join("settings/loader.json"),
        r#"{"disabledPlugins":["DisabledUI"]}"#,
    )
    .expect("seed loader.json");

    let safe_port = free_port("127.0.0.1");
    let (mut safe, safe_inventory) =
        loader_probe_after_daemon_start(&home, safe_port, &["--safe-mode"]).await;
    let disabled = safe_inventory
        .iter()
        .find(|entry| entry["name"] == "DisabledUI")
        .expect("disabled plugin listed");
    assert_eq!(disabled["disabled"], serde_json::json!(true));
    assert_eq!(disabled["state"], serde_json::json!("Stopped"));
    assert!(!enabled_marker.exists());
    assert!(!disabled_marker.exists());
    sigterm(&safe);
    let status = wait_for_exit(&mut safe, Duration::from_secs(10));
    assert!(status.success(), "safe daemon exited with {status}");

    let persisted: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.0.join("settings/loader.json"))
            .expect("read loader.json after safe mode"),
    )
    .expect("parse loader.json");
    assert_eq!(
        persisted["disabledPlugins"],
        serde_json::json!(["DisabledUI"]),
        "safe mode must not rewrite the user's disabled preference"
    );

    let normal_port = free_port("127.0.0.1");
    let (mut normal, normal_inventory) =
        loader_probe_after_daemon_start(&home, normal_port, &[]).await;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !enabled_marker.exists() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        enabled_marker.exists(),
        "restarting without --safe-mode must run the enabled backend"
    );
    assert!(
        !disabled_marker.exists(),
        "the originally disabled plugin must stay disabled after leaving safe mode"
    );
    let disabled = normal_inventory
        .iter()
        .find(|entry| entry["name"] == "DisabledUI")
        .expect("disabled plugin listed");
    assert_eq!(disabled["disabled"], serde_json::json!(true));
    assert_eq!(disabled["state"], serde_json::json!("Stopped"));
    let enabled = normal_inventory
        .iter()
        .find(|entry| entry["name"] == "EnabledUI")
        .expect("enabled plugin listed");
    assert_eq!(enabled["disabled"], serde_json::json!(false));

    sigterm(&normal);
    let status = wait_for_exit(&mut normal, Duration::from_secs(10));
    assert!(status.success(), "normal daemon exited with {status}");
}
