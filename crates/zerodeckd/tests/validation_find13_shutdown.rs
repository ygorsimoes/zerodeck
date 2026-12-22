//! Regression probes for the daemon shutdown budget vs systemd `TimeoutStopSec`.

#![forbid(unsafe_code)]

use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::net::{SocketAddr, TcpListener as StdTcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::SinkExt as _;
use tokio_tungstenite::tungstenite::Message;
use zerodeck_plugin_host::SupervisorConfig;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-validation-find13-shutdown-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("create temp root");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Daemon {
    child: Child,
    log: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn parse_seconds_after(source: &str, marker: &str) -> u64 {
    let start = source.find(marker).expect("shutdown marker present") + marker.len();
    let digits: String = source[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("integer seconds")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn systemd_timeout_stop_secs(root: &Path) -> u64 {
    let service = fs::read_to_string(root.join("deploy/systemd/zerodeck.service"))
        .expect("read service unit");
    service
        .lines()
        .find_map(|line| line.trim().strip_prefix("TimeoutStopSec="))
        .and_then(|value| value.parse::<u64>().ok())
        .expect("TimeoutStopSec in unit")
}

#[test]
fn daemon_shutdown_budget_fits_within_systemd_timeout_stop_sec() {
    let root = repo_root();
    let main_rs =
        fs::read_to_string(root.join("crates/zerodeckd/src/main.rs")).expect("read main.rs");
    let tasks_secs = parse_seconds_after(&main_rs, "state.wait_for_tasks(Duration::from_secs(");
    let operations_secs =
        parse_seconds_after(&main_rs, "manager.wait_for_operations(Duration::from_secs(");
    let timeout_stop_secs = systemd_timeout_stop_secs(&root);
    let worker_shutdown_secs = SupervisorConfig::default().shutdown_timeout.as_secs();
    let budget_secs = tasks_secs + operations_secs + worker_shutdown_secs;
    assert!(
        budget_secs <= timeout_stop_secs,
        "systemd TimeoutStopSec={timeout_stop_secs}s is smaller than the daemon shutdown budget \
         {budget_secs}s (wait_for_tasks={tasks_secs}s + wait_for_operations={operations_secs}s + \
         worker shutdown_timeout={worker_shutdown_secs}s); CEF/watcher/worker shutdown starts \
         only after both waits"
    );
}

fn free_port() -> u16 {
    StdTcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral")
        .local_addr()
        .expect("addr")
        .port()
}

fn write_plugin(root: &Path, directory: &str, name: &str, main_py: &str) {
    let plugin = root.join("plugins").join(directory);
    fs::create_dir_all(&plugin).expect("create plugin dir");
    fs::write(
        plugin.join("plugin.json"),
        serde_json::json!({
            "name": name,
            "author": "Validator",
            "api_version": 1,
        })
        .to_string(),
    )
    .expect("write plugin.json");
    fs::write(plugin.join("main.py"), main_py).expect("write main.py");
}

fn write_zip(path: &Path, marker: &Path) {
    let main_py = format!(
        "import asyncio\nfrom pathlib import Path\n\nclass Plugin:\n    async def _migration(self):\n        Path({:?}).write_text('1')\n        await asyncio.sleep(60)\n    async def ping(self):\n        return 'pong'\n",
        marker.display().to_string()
    );
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("plugin.json", options)
            .expect("start plugin.json");
        writer
            .write_all(br#"{"name":"MigrateHang","author":"Validator","api_version":1}"#)
            .expect("write plugin.json");
        writer
            .start_file("main.py", options)
            .expect("start main.py");
        writer.write_all(main_py.as_bytes()).expect("write main.py");
        writer.finish().expect("finish zip");
    }
    fs::write(path, buffer.into_inner()).expect("write plugin zip");
}

fn wait_for_file(path: &Path, timeout: Duration, log: &Path) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.is_file() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Ok(output) = fs::read_to_string(log) {
        eprintln!("daemon log while waiting for {}:\n{output}", path.display());
    }
    false
}

fn healthz_ok(addr: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let request = format!(
        "GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = [0u8; 256];
    let Ok(read) = std::io::Read::read(&mut stream, &mut response) else {
        return false;
    };
    String::from_utf8_lossy(&response[..read]).starts_with("HTTP/1.1 200")
}

fn wait_until_healthy(addr: SocketAddr, daemon: &mut Daemon) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Some(status) = daemon.child.try_wait().expect("poll daemon") {
            let log = fs::read_to_string(&daemon.log).unwrap_or_default();
            panic!("daemon exited early with {status}:\n{log}");
        }
        if healthz_ok(addr) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let log = fs::read_to_string(&daemon.log).unwrap_or_default();
    panic!("daemon never healthy on {addr}:\n{log}");
}

async fn auth_token(addr: SocketAddr) -> String {
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("http client");
    let response = client
        .get(format!("http://{addr}/auth/token"))
        .send()
        .await
        .expect("GET /auth/token");
    assert!(response.status().is_success(), "token status");
    response.text().await.expect("token body")
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one end-to-end scenario: start daemon, block a call and an install, send SIGTERM, time exit"
)]
async fn sigterm_shutdown_completes_within_systemd_timeout_stop_sec() {
    let root = TempDir::new("runtime");
    let home = root.0.join("homebrew");
    fs::create_dir_all(home.join("plugins")).expect("plugins dir");
    fs::create_dir_all(home.join("settings")).expect("settings dir");
    fs::create_dir_all(home.join("home")).expect("home dir");
    let sleep_marker = root.0.join("sleep.started");
    let migration_marker = root.0.join("migration.started");
    let hung_main = format!(
        "import asyncio\nfrom pathlib import Path\n\nclass Plugin:\n    async def _unload(self):\n        await asyncio.sleep(60)\n    async def sleep(self):\n        Path({:?}).write_text('1')\n        await asyncio.sleep(60)\n        return 'late'\n",
        sleep_marker.display().to_string()
    );
    write_plugin(&home, "hung", "Hung", &hung_main);
    let zip_path = home.join("migrate-hang.zip");
    write_zip(&zip_path, &migration_marker);

    let port = free_port();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("socket addr");
    let log_path = root.0.join("daemon.log");
    let log_file = File::create(&log_path).expect("create daemon log");
    let python_host = repo_root().join("hosts/python");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zerodeckd"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home.join("home"))
        .env("DECKY_USER_HOME", home.join("home"))
        .env("UNPRIVILEGED_PATH", &home)
        .env("PRIVILEGED_PATH", &home)
        .env("PYTHONPATH", &python_host)
        .env("SERVER_HOST", "127.0.0.1")
        .env("SERVER_PORT", port.to_string())
        .env("ZERODECK_DISABLE_CEF", "1")
        .env("RUST_LOG", "warn")
        .stdout(Stdio::from(log_file.try_clone().expect("clone log")))
        .stderr(Stdio::from(log_file));
    let mut daemon = Daemon {
        child: command.spawn().expect("spawn zerodeckd"),
        log: log_path.clone(),
    };
    wait_until_healthy(addr, &mut daemon);
    let token = auth_token(addr).await;

    let (mut ws_call, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/ws?auth={token}&session=shutdown-call"
    ))
    .await
    .expect("connect call ws");
    ws_call
        .send(Message::Text(
            serde_json::json!({
                "type": 0,
                "id": 1,
                "route": "loader/call_plugin_method",
                "args": ["Hung", "sleep"],
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("send plugin call");
    assert!(
        wait_for_file(&sleep_marker, Duration::from_secs(10), &log_path),
        "Hung.sleep never started"
    );

    let (mut ws_install, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/ws?auth={token}&session=shutdown-install"
    ))
    .await
    .expect("connect install ws");
    ws_install
        .send(Message::Text(
            serde_json::json!({
                "type": 0,
                "id": 1,
                "route": "loader/install_plugin",
                "args": [{ "url_or_path": zip_path, "user_confirmed": true }],
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("send install");
    assert!(
        wait_for_file(&migration_marker, Duration::from_secs(10), &log_path),
        "MigrateHang._migration never started"
    );
    // Keep the daemon's install task and operation guard active while it awaits readiness.
    let _ = ws_call.close(None).await;
    let _ = ws_install.close(None).await;
    drop(ws_call);
    drop(ws_install);
    tokio::time::sleep(Duration::from_millis(150)).await;

    let started = Instant::now();
    let status = Command::new("kill")
        .args(["-TERM", &daemon.child.id().to_string()])
        .status()
        .expect("send SIGTERM");
    assert!(status.success(), "kill -TERM failed");
    let mut exited = None;
    while started.elapsed() < Duration::from_secs(40) {
        if let Some(status) = daemon.child.try_wait().expect("poll daemon") {
            exited = Some(status);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let elapsed = started.elapsed();
    if exited.is_none() {
        let _ = daemon.child.kill();
        let _ = daemon.child.wait();
    }
    let log = fs::read_to_string(&log_path).unwrap_or_default();
    let timeout_stop_secs = systemd_timeout_stop_secs(&repo_root());
    eprintln!(
        "daemon SIGTERM shutdown took {:.2}s (status={exited:?}); log tail: {}",
        elapsed.as_secs_f64(),
        log.lines().rev().take(8).collect::<Vec<_>>().join(" | ")
    );
    assert!(
        elapsed <= Duration::from_secs(timeout_stop_secs),
        "daemon shutdown took {:.2}s, exceeding systemd TimeoutStopSec={timeout_stop_secs}s; \
         log:\n{log}",
        elapsed.as_secs_f64()
    );
}
