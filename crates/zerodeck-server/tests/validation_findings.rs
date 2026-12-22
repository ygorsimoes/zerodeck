//! Regression test proving finding 09 through the real WebSocket deadline path.

#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use zerodeck_core::PluginManager;
use zerodeck_platform::PlatformPaths;
use zerodeck_plugin_host::{PythonHostConfig, SupervisorConfig};
use zerodeck_server::{AppState, ServerConfig, serve};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-validation-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_paths(root: &Path) -> PlatformPaths {
    let root_str = root.display().to_string();
    let home = root.join("home");
    fs::create_dir_all(&home).expect("create home");
    let home_str = home.display().to_string();
    let lookup = HashMap::from([
        ("UNPRIVILEGED_PATH", root_str.as_str()),
        ("PRIVILEGED_PATH", root_str.as_str()),
        ("DECKY_USER_HOME", home_str.as_str()),
        ("HOME", home_str.as_str()),
    ]);
    PlatformPaths::from_lookup(|key| lookup.get(key).map(|value| (*value).to_owned()))
}

fn python_host_module_path() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../hosts/python")
        .canonicalize()
        .expect("resolve hosts/python")
        .display()
        .to_string()
}

/// Finding 09 through the real server deadline: a WebSocket `loader/set_setting` call whose
/// write has already been admitted is cancelled by `rpc_timeout`; the blocking write still
/// updates disk while the in-memory manager value never applies it.
#[tokio::test]
async fn ws_set_setting_timeout_must_not_cancel_an_admitted_disk_mutation() {
    let dir = TestDir::new("finding09-ws");
    let paths = test_paths(dir.path());
    let settings_path = paths.settings_dir().join("loader.json");
    fs::create_dir_all(paths.settings_dir()).expect("create settings dir");
    let padding = "x".repeat(8 * 1024 * 1024);
    fs::write(
        &settings_path,
        serde_json::to_vec(&json!({ "padding": padding })).expect("seed settings"),
    )
    .expect("write seed settings");

    let manager = Arc::new(
        PluginManager::open(
            paths,
            SupervisorConfig {
                python_host: PythonHostConfig {
                    python_bin: "python3".to_owned(),
                    host_module_path: Some(python_host_module_path()),
                },
                ..SupervisorConfig::default()
            },
            "0.1.0",
        )
        .expect("open manager"),
    );
    let config = ServerConfig {
        rpc_timeout: Duration::from_millis(1),
        ..ServerConfig::default()
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let state = AppState::builder(config)
        .manager(Arc::clone(&manager))
        .build()
        .expect("build app state");
    let token = state.csrf_token().to_owned();
    tokio::spawn(serve(listener, state, std::future::pending()));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?auth={token}"))
        .await
        .expect("connect websocket");
    let call = json!({
        "type": 0,
        "id": 1,
        "route": "loader/set_setting",
        "args": ["cancelled.over.ws", "persisted"],
    });
    ws.send(Message::Text(call.to_string().into()))
        .await
        .expect("send set_setting");
    let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("reply within deadline")
        .expect("websocket open")
        .expect("websocket frame");
    let reply: Value =
        serde_json::from_str(frame.to_text().expect("text frame")).expect("reply JSON");

    let disk_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let on_disk = fs::read_to_string(&settings_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        if on_disk
            .as_ref()
            .and_then(|value| value.pointer("/cancelled/over/ws"))
            == Some(&json!("persisted"))
        {
            break;
        }
        assert!(
            Instant::now() < disk_deadline,
            "admitted settings write never reached disk; reply={reply}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let memory_deadline = Instant::now() + Duration::from_secs(2);
    while manager.get_setting(Some("cancelled.over.ws")) != json!("persisted")
        && Instant::now() < memory_deadline
    {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let memory_value = manager.get_setting(Some("cancelled.over.ws"));
    manager.shutdown_all().await;

    assert_eq!(
        memory_value,
        json!("persisted"),
        "WebSocket timeout cancelled the admitted mutation after its blocking write; \
         reply={reply}, disk was updated but memory stayed {memory_value}"
    );
}
