//! Regression coverage for finding 12: the running daemon re-reads `qam-mode.json`, so a live
//! `zerodeck qam off|auto|on` change reaches the running CEF supervisor and its next page injection
//! without a restart.
//!
//! The test runs the real `zerodeckd` binary against a fake loopback CDP endpoint on the default
//! debugger port (127.0.0.1:8080). It changes the root-owned mode file between two injections and
//! asserts the second injected bootstrap carries the new mode while the runtime status names the
//! live daemon.

#![cfg(unix)]

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener as TokioTcpListener, TcpStream};
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

const BIN: &str = env!("CARGO_BIN_EXE_zerodeckd");
static NEXT_HOME: AtomicUsize = AtomicUsize::new(0);

struct TempHome(PathBuf);

impl TempHome {
    fn new(label: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "zerodeckd-qam-mode-{label}-{}-{}-{}",
            std::process::id(),
            NEXT_HOME.fetch_add(1, Ordering::Relaxed),
            unique
        ));
        fs::create_dir_all(&path).expect("create temp homebrew");
        Self(path)
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct FakeCdp {
    tab: Mutex<String>,
    scripts: Mutex<Vec<String>>,
}

impl FakeCdp {
    fn set_tab(&self, id: &str) {
        id.clone_into(&mut self.tab.lock().expect("tab lock"));
    }

    fn scripts(&self) -> Vec<String> {
        self.scripts.lock().expect("scripts lock").clone()
    }
}

async fn handle_cdp(stream: TcpStream, state: Arc<FakeCdp>) {
    let mut probe = [0_u8; 1024];
    let n = match stream.peek(&mut probe).await {
        Ok(0) | Err(_) => return,
        Ok(n) => n,
    };
    let head = String::from_utf8_lossy(&probe[..n]);
    if head.starts_with("GET /json") {
        let mut stream = stream;
        let mut discard = [0_u8; 4096];
        let _ = stream.read(&mut discard).await;
        let id = state.tab.lock().expect("tab lock").clone();
        let body = json!([{
            "id": id,
            "title": "SharedJSContext",
            "url": "https://steamloopback.host/index.html",
            "webSocketDebuggerUrl": format!("ws://127.0.0.1:8080/devtools/page/{id}"),
        }])
        .to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        return;
    }
    let Ok(mut socket) = accept_async(stream).await else {
        return;
    };
    while let Some(message) = socket.next().await {
        let Ok(Message::Text(text)) = message else {
            continue;
        };
        let Ok(command) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(expression) = command
            .pointer("/params/expression")
            .and_then(Value::as_str)
        {
            state
                .scripts
                .lock()
                .expect("scripts lock")
                .push(expression.to_owned());
        }
        let id = command.get("id").cloned().unwrap_or(json!(1));
        let reply = json!({"id": id, "result": {"result": {"type": "undefined"}}}).to_string();
        if socket.send(Message::Text(reply.into())).await.is_err() {
            return;
        }
    }
}

async fn start_fake_cdp(state: Arc<FakeCdp>) -> tokio::task::JoinHandle<()> {
    let listener = TokioTcpListener::bind("127.0.0.1:8080")
        .await
        .expect("bind fake Steam CDP endpoint on the default 127.0.0.1:8080");
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let state = Arc::clone(&state);
            tokio::spawn(handle_cdp(stream, state));
        }
    })
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .expect("bind ephemeral port")
        .local_addr()
        .expect("local addr")
        .port()
}

fn write_qam_mode(root: &Path, mode: &str) {
    let state = root.join("state");
    fs::create_dir_all(&state).expect("create state dir");
    fs::write(
        state.join("qam-mode.json"),
        serde_json::to_vec(mode).expect("serialize qam mode"),
    )
    .expect("write qam mode");
}

async fn wait_for_runtime(path: &Path) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(bytes) = fs::read(path)
            && let Ok(value) = serde_json::from_slice(&bytes)
        {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for QAM runtime status at {}",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_for_scripts(state: &FakeCdp, count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let scripts = state.scripts();
        if scripts.len() >= count {
            return scripts;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {count} CDP injections; captured {}",
            scripts.len()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn live_qam_mode_change_is_applied_to_the_running_supervisor() {
    let home = TempHome::new("live-mode");
    let root = home.0.join("update-root");
    write_qam_mode(&root, "auto");

    let cdp = Arc::new(FakeCdp::default());
    cdp.set_tab("ctx-1");
    let server = start_fake_cdp(Arc::clone(&cdp)).await;

    let port = free_port();
    let mut cmd = Command::new(BIN);
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home.0)
        .env("UNPRIVILEGED_PATH", &home.0)
        .env("PRIVILEGED_PATH", &home.0)
        .env("SERVER_HOST", "127.0.0.1")
        .env("SERVER_PORT", port.to_string())
        .env("RUST_LOG", "warn")
        .env("ZERODECK_UPDATE_ROOT", &root)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut daemon = Daemon(cmd.spawn().expect("spawn zerodeckd"));

    let runtime = wait_for_runtime(&root.join("state/qam-mode-runtime.json")).await;
    assert_eq!(
        runtime["pid"].as_u64(),
        Some(u64::from(daemon.0.id())),
        "runtime status must name the live daemon pid: {runtime}"
    );
    assert!(
        runtime["daemon_instance"]
            .as_str()
            .is_some_and(|instance| !instance.is_empty()),
        "runtime status must include the daemon instance: {runtime}"
    );
    assert!(
        runtime["updated_at"]
            .as_u64()
            .is_some_and(|timestamp| timestamp > 0),
        "runtime status must include a timestamp: {runtime}"
    );

    let first = wait_for_scripts(&cdp, 1).await;
    assert!(
        first[0].contains("window.__zerodeckQamMode = \"auto\";"),
        "initial injection should carry configured auto mode: {}",
        first[0]
    );

    // `zerodeck qam off` writes the root-owned mode file. No daemon restart or signaling occurs.
    write_qam_mode(&root, "off");
    // A context change forces a fresh bootstrap injection from the running supervisor.
    cdp.set_tab("ctx-2");

    let scripts = wait_for_scripts(&cdp, 2).await;
    assert!(
        scripts[1].contains("window.__zerodeckQamMode = \"off\";"),
        "running supervisor did not apply qam off: {}",
        scripts[1]
    );

    // auto -> off -> auto in the same running daemon: once the off mode is honored, returning to
    // auto must also be picked up without a daemon restart.
    write_qam_mode(&root, "auto");
    cdp.set_tab("ctx-3");
    let scripts = wait_for_scripts(&cdp, 3).await;
    assert!(
        scripts[2].contains("window.__zerodeckQamMode = \"auto\";"),
        "running supervisor did not apply auto after qam auto: {}",
        scripts[2]
    );

    let status = Command::new("kill")
        .args(["-TERM", &daemon.0.id().to_string()])
        .status()
        .expect("send SIGTERM");
    assert!(status.success());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = daemon.0.try_wait().expect("poll daemon") {
            assert!(status.success(), "daemon exited with {status}");
            break;
        }
        assert!(Instant::now() < deadline, "daemon did not stop in time");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    server.abort();
}
