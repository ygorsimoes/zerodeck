//! Regression probe for loader events lost when a WebSocket client lags its broadcast receiver.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt as _;
use serde_json::Value;
use tokio::net::{TcpListener, TcpSocket};
use tokio_tungstenite::tungstenite::Message;
use zerodeck_core::PluginManager;
use zerodeck_platform::PlatformPaths;
use zerodeck_plugin_host::SupervisorConfig;
use zerodeck_server::{AppState, ServerConfig, serve};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-validation-find13-events-{label}-{}",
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

fn test_paths(root: &Path) -> PlatformPaths {
    let root_str = root.display().to_string();
    let home_str = root.join("home").display().to_string();
    fs::create_dir_all(root.join("home")).expect("create home");
    fs::create_dir_all(root.join("settings")).expect("create settings");
    fs::create_dir_all(root.join("plugins")).expect("create plugins");
    let lookup = HashMap::from([
        ("UNPRIVILEGED_PATH", root_str.as_str()),
        ("PRIVILEGED_PATH", root_str.as_str()),
        ("DECKY_USER_HOME", home_str.as_str()),
        ("HOME", home_str.as_str()),
    ]);
    PlatformPaths::from_lookup(|key| lookup.get(key).map(|value| (*value).to_owned()))
}

fn write_plugin(root: &Path, directory: &str, name: &str, version: &str) {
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
    fs::write(
        plugin.join("package.json"),
        serde_json::json!({"version": version, "type": "module"}).to_string(),
    )
    .expect("write package.json");
    // No main.py: the plugin is passive, so no worker process is needed for inventory events.
}

async fn connect_with_tiny_receive_buffer(
    addr: SocketAddr,
    token: &str,
) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
    let socket = TcpSocket::new_v4().expect("create tcp socket");
    socket
        .set_recv_buffer_size(1024)
        .expect("shrink client receive buffer");
    let stream = socket.connect(addr).await.expect("connect ws tcp");
    let url = format!("ws://{addr}/ws?auth={token}&session=validation-lag");
    tokio_tungstenite::client_async(url, stream)
        .await
        .expect("ws handshake")
        .0
}

#[tokio::test]
async fn lagged_websocket_client_receives_every_inventory_event() {
    const SENT_EVENTS: usize = 400;
    let temp = TempDir::new("lag");
    let paths = test_paths(&temp.0);
    write_plugin(&temp.0, "a", "A", "1.0.0");
    // Large summaries fill the TCP send buffer quickly while the client is not reading.
    write_plugin(&temp.0, "b", "B", &"9".repeat(60_000));
    let manager = std::sync::Arc::new(
        PluginManager::open(paths, SupervisorConfig::default(), "validation")
            .expect("open plugin manager"),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let state = AppState::builder(ServerConfig {
        ws_ping_interval: Duration::from_secs(60),
        ..ServerConfig::default()
    })
    .manager(manager.clone())
    .build()
    .expect("build app state");
    let token = state.csrf_token().to_owned();
    tokio::spawn(serve(listener, state, std::future::pending()));

    let mut ws = connect_with_tiny_receive_buffer(addr, &token).await;
    // Do not poll the client while producing the events: the server's outbound socket blocks,
    // its broadcast receiver falls more than 256 events behind, and recv_loader_event observes
    // Err(Lagged).
    for index in 0..SENT_EVENTS {
        let order = if index % 2 == 0 {
            vec!["A".to_owned(), "B".to_owned()]
        } else {
            vec!["B".to_owned(), "A".to_owned()]
        };
        manager
            .set_plugin_order(order)
            .await
            .expect("emit plugins_changed");
    }

    let mut received = 0usize;
    let mut max_text_len = 0usize;
    let mut total_text_len = 0usize;
    loop {
        match tokio::time::timeout(Duration::from_millis(1500), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                max_text_len = max_text_len.max(text.len());
                total_text_len += text.len();
                let frame: Value = serde_json::from_str(&text).expect("valid json frame");
                if frame["type"] == 5 && frame["event"] == "loader/plugins_changed" {
                    received += 1;
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(error))) => panic!("websocket error after {received} events: {error}"),
            Ok(None) | Err(_) => break,
        }
    }
    eprintln!(
        "loader events: sent={SENT_EVENTS} received={received} missing={} max_text_len={max_text_len} total_text_len={total_text_len}",
        SENT_EVENTS.saturating_sub(received)
    );
    manager.shutdown_all().await;
    let _ = ws.close(None).await;
    assert_eq!(
        received,
        SENT_EVENTS,
        "lagged client lost {} of {SENT_EVENTS} loader/plugins_changed events (received {received})",
        SENT_EVENTS.saturating_sub(received)
    );
}

type TestWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ws_send_call(ws: &mut TestWs, id: u64, route: &str, args: Value) {
    use futures_util::SinkExt as _;

    let frame = serde_json::json!({
        "type": 0,
        "id": id,
        "route": route,
        "args": args,
    });
    ws.send(Message::Text(frame.to_string().into()))
        .await
        .expect("send ws call");
}

async fn ws_next_json(ws: &mut TestWs) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                return serde_json::from_str::<Value>(&text).expect("json frame");
            }
            Ok(Some(Ok(_))) => {}
            other => panic!("unexpected ws frame: {other:?}"),
        }
    }
}

#[tokio::test]
async fn get_plugins_can_return_a_revisioned_snapshot_and_events_advance_it() {
    let temp = TempDir::new("revision");
    let paths = test_paths(&temp.0);
    write_plugin(&temp.0, "a", "A", "1.0.0");
    write_plugin(&temp.0, "b", "B", "1.0.0");
    let manager = std::sync::Arc::new(
        PluginManager::open(paths, SupervisorConfig::default(), "validation")
            .expect("open plugin manager"),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let state = AppState::builder(ServerConfig {
        ws_ping_interval: Duration::from_secs(60),
        ..ServerConfig::default()
    })
    .manager(manager.clone())
    .build()
    .expect("build app state");
    let token = state.csrf_token().to_owned();
    tokio::spawn(serve(listener, state, std::future::pending()));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/ws?auth={token}&session=validation-revision"
    ))
    .await
    .expect("ws handshake");

    ws_send_call(
        &mut ws,
        1,
        "loader/get_plugins",
        serde_json::json!([{"include_revision": true}]),
    )
    .await;
    let mut revisioned = None;
    for _ in 0..8 {
        let frame = ws_next_json(&mut ws).await;
        if frame["type"] == serde_json::json!(1) && frame["id"] == serde_json::json!(1) {
            revisioned = Some(frame);
            break;
        }
    }
    let revisioned = revisioned.expect("get_plugins reply");
    let revision = revisioned["result"]["revision"]
        .as_u64()
        .expect("revisioned reply carries an integer revision");
    assert!(revision >= 1, "live snapshot revision must be positive");
    assert_eq!(
        revisioned["result"]["plugins"].as_array().map(Vec::len),
        Some(2)
    );

    ws_send_call(&mut ws, 2, "loader/get_plugins", serde_json::json!([])).await;
    let mut legacy = None;
    for _ in 0..8 {
        let frame = ws_next_json(&mut ws).await;
        if frame["type"] == serde_json::json!(1) && frame["id"] == serde_json::json!(2) {
            legacy = Some(frame);
            break;
        }
    }
    let legacy = legacy.expect("legacy get_plugins reply");
    assert_eq!(
        legacy["result"].as_array().map(Vec::len),
        Some(2),
        "default loader/get_plugins must remain a PluginSummary array"
    );

    ws_send_call(
        &mut ws,
        3,
        "loader/set_plugin_order",
        serde_json::json!([["B", "A"]]),
    )
    .await;
    let mut event_revision = None;
    for _ in 0..8 {
        let frame = ws_next_json(&mut ws).await;
        if frame["type"] == serde_json::json!(5)
            && frame["event"] == serde_json::json!("loader/plugins_changed")
        {
            event_revision = frame["args"][1]["revision"].as_u64();
            break;
        }
    }
    let event_revision = event_revision.expect("plugins_changed revision metadata");
    assert!(
        event_revision > revision,
        "event revision {event_revision} must advance past snapshot revision {revision}"
    );

    manager.shutdown_all().await;
    let _ = ws.close(None).await;
}
