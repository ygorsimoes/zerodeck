//! Regression tests proving independent validation findings 08, 09 and 10.
//!
//! These tests intentionally describe the required behaviour after the fixes.

#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zerodeck_core::{
    CoreError, InstallPluginRequest, InstallPluginSource, PluginManager,
    commit_staged_plugin_keeping_previous, stage_local_archive,
};
use zerodeck_platform::PlatformPaths;
use zerodeck_plugin_host::{HostError, PythonHostConfig, SupervisorConfig};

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
        let _ = restore_permissions(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn restore_permissions(root: &Path) -> std::io::Result<()> {
    if !root.exists() {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(root)?;
    if metadata.is_dir() {
        let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            if fs::symlink_metadata(&path)?.is_dir() {
                restore_permissions(&path)?;
            }
        }
    }
    Ok(())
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

fn supervisor_config(call_timeout: Duration) -> SupervisorConfig {
    SupervisorConfig {
        python_host: PythonHostConfig {
            python_bin: "python3".to_owned(),
            host_module_path: Some(python_host_module_path()),
        },
        call_timeout,
        ..SupervisorConfig::default()
    }
}

fn build_plugin_zip(
    prefix: &str,
    name: &str,
    version: &str,
    main_py: &[u8],
    extra: &[(&str, &[u8])],
) -> Vec<u8> {
    let plugin_json = format!(r#"{{"name":"{name}","author":"Alice","api_version":1}}"#);
    let package_json = format!(r#"{{"version":"{version}","type":"module"}}"#);
    let key = |rel: &str| {
        if prefix.is_empty() {
            rel.to_owned()
        } else {
            format!("{prefix}/{rel}")
        }
    };
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        (key("plugin.json"), plugin_json.into_bytes()),
        (key("package.json"), package_json.into_bytes()),
        (key("main.py"), main_py.to_vec()),
    ];
    for (rel, bytes) in extra {
        entries.push((key(rel), bytes.to_vec()));
    }

    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (path, bytes) in &entries {
            writer
                .start_file(path.clone(), options)
                .expect("start zip entry");
            writer.write_all(bytes).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    buffer.into_inner()
}

fn journal_state(plugins: &Path, directory: &str) -> Option<Value> {
    let path = plugins.join(format!(".zerodeck-install-{directory}.json"));
    let raw = fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&raw).ok()?;
    value.get("state").cloned()
}

/// Finding 08: non-finite results from the real Python worker must produce a serialization error
/// reply, not a silently dropped IPC line that turns into a call timeout.
#[tokio::test]
async fn non_finite_python_results_must_not_time_out_the_ipc_call() {
    let dir = TestDir::new("finding08");
    let paths = test_paths(dir.path());
    let plugin_dir = paths.plugins_dir().join("nonfinite");
    fs::create_dir_all(&plugin_dir).expect("create plugin dir");
    fs::write(
        plugin_dir.join("plugin.json"),
        r#"{"name":"NonFinitePlug","author":"Tester","api_version":1}"#,
    )
    .expect("write plugin.json");
    fs::write(
        plugin_dir.join("main.py"),
        [
            "class Plugin:",
            "    async def nan(self):",
            "        return float('nan')",
            "    async def pos_inf(self):",
            "        return float('inf')",
            "    async def neg_inf(self):",
            "        return float('-inf')",
            "    async def nested(self):",
            "        return {'items': [1, {'value': float('nan')}], 'inf': float('inf')}",
            "    async def echo(self, value):",
            "        return value",
        ]
        .join("\n"),
    )
    .expect("write main.py");

    let timeout = Duration::from_secs(2);
    let manager = Arc::new(
        PluginManager::open(paths, supervisor_config(timeout), "0.1.0").expect("open manager"),
    );
    manager.start_all().await.expect("start plugin worker");

    let started = Instant::now();
    let (nan, pos_inf, neg_inf, nested) = tokio::join!(
        manager.call_plugin_method("NonFinitePlug", "nan", json!([]), false),
        manager.call_plugin_method("NonFinitePlug", "pos_inf", json!([]), false),
        manager.call_plugin_method("NonFinitePlug", "neg_inf", json!([]), false),
        manager.call_plugin_method("NonFinitePlug", "nested", json!([]), false),
    );
    let elapsed = started.elapsed();
    let echo = manager
        .call_plugin_method("NonFinitePlug", "echo", json!(["still-alive"]), false)
        .await;
    manager.shutdown_all().await;

    let mut failures = Vec::new();
    for (method, result) in [
        ("nan", nan),
        ("pos_inf", pos_inf),
        ("neg_inf", neg_inf),
        ("nested", nested),
    ] {
        match result {
            Err(CoreError::Host(HostError::PluginCallFailed { name, message, .. })) => {
                if name != "ValueError" || !message.contains("JSON") {
                    failures.push(format!(
                        "{method}: expected ValueError JSON serialization error, got name={name:?} message={message:?}"
                    ));
                }
            }
            other => failures.push(format!(
                "{method}: expected immediate JSON serialization error, got {other:?}"
            )),
        }
    }
    if !matches!(&echo, Ok(Value::String(value)) if value == "still-alive") {
        failures.push(format!(
            "worker must remain usable after non-finite results; echo={echo:?}"
        ));
    }
    assert!(
        failures.is_empty(),
        "elapsed={elapsed:?}; timeout configured as {timeout:?}; echo={echo:?}; failures:\n{}",
        failures.join("\n")
    );
}

/// Finding 09: cancelling a settings future after the admitted write starts lets the blocking
/// task update `loader.json` while in-memory settings stay stale.
#[tokio::test(flavor = "current_thread")]
async fn cancelled_admitted_setting_write_must_keep_disk_and_memory_consistent() {
    let dir = TestDir::new("finding09-cancel");
    let paths = test_paths(dir.path());
    let settings_path = paths.settings_dir().join("loader.json");
    fs::create_dir_all(paths.settings_dir()).expect("create settings dir");
    // Make the blocking write long enough to deterministically cancel while it is in flight.
    let padding = "x".repeat(512 * 1024);
    fs::write(
        &settings_path,
        serde_json::to_vec(&json!({ "padding": padding })).expect("seed settings JSON"),
    )
    .expect("seed settings file");

    let manager = Arc::new(
        PluginManager::open(paths, supervisor_config(Duration::from_secs(1)), "0.1.0")
            .expect("open manager"),
    );

    let mut set_future = Box::pin(manager.set_setting("cancelled.write", json!("persisted")));
    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);
    let first_poll = set_future.as_mut().poll(&mut context);
    drop(set_future);
    assert!(
        matches!(first_poll, Poll::Pending),
        "set_setting must yield after admitting the blocking write, got {first_poll:?}"
    );

    let disk_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let on_disk = fs::read_to_string(&settings_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        if on_disk
            .as_ref()
            .and_then(|value| value.pointer("/cancelled/write"))
            == Some(&json!("persisted"))
        {
            break;
        }
        assert!(
            Instant::now() < disk_deadline,
            "the admitted blocking write never reached loader.json"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let memory_deadline = Instant::now() + Duration::from_secs(2);
    while manager.get_setting(Some("cancelled.write")) != json!("persisted")
        && Instant::now() < memory_deadline
    {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        manager.get_setting(Some("cancelled.write")),
        json!("persisted"),
        "loader.json was updated on disk after cancellation, but in-memory settings stayed stale"
    );
}

/// Finding 10: once the Confirmed journal is durable, a cleanup failure must not turn the
/// confirmed installation into an error (which makes callers treat it as a failed install).
#[test]
fn confirmation_cleanup_failure_after_confirmed_journal_must_not_fail_confirmation() {
    let dir = TestDir::new("finding10-confirm");
    let paths = test_paths(dir.path());
    let plugins = paths.plugins_dir();
    let target = plugins.join("demo");
    fs::create_dir_all(&target).expect("create v1 plugin");
    fs::write(
        target.join("plugin.json"),
        r#"{"name":"Demo","author":"Alice","api_version":1}"#,
    )
    .expect("write v1 plugin.json");
    fs::write(target.join("main.py"), "VERSION = 'v1'\n").expect("write v1 main.py");

    let zip_bytes = build_plugin_zip("", "Demo", "2.0.0", b"VERSION = 'v2'\n", &[]);
    let staged = stage_local_archive(&plugins, &zip_bytes, "Demo").expect("stage v2 archive");
    let (outcome, pending) =
        commit_staged_plugin_keeping_previous(staged, &target).expect("commit replacement");
    assert!(outcome.replaced_existing);
    let previous = pending
        .previous()
        .expect("parked previous tree")
        .to_path_buf();
    fs::set_permissions(&previous, fs::Permissions::from_mode(0o500))
        .expect("make parked previous tree read-only");

    let confirm_result = pending.confirm();
    let target_main = fs::read_to_string(target.join("main.py")).ok();
    let journal = journal_state(&plugins, "demo");
    let previous_still_parked = previous.exists();
    fs::set_permissions(&previous, fs::Permissions::from_mode(0o700))
        .expect("restore parked tree permissions for cleanup");

    assert!(
        confirm_result.is_ok(),
        "confirmed install with pending cleanup must succeed; confirm={confirm_result:?}, \
         target={target_main:?}, journal={journal:?}, previous_parked={previous_still_parked}"
    );
    assert_eq!(target_main.as_deref(), Some("VERSION = 'v2'\n"));
}

/// Finding 10 through `PluginManager`: the new backend becomes ready, Confirmed is written, then
/// deleting the parked previous tree fails. The install must still not be reported as failed.
#[tokio::test]
async fn manager_install_must_not_report_cleanup_failure_after_confirmed_commit_as_failure() {
    let dir = TestDir::new("finding10-manager");
    let paths = test_paths(dir.path());
    let plugins = paths.plugins_dir();
    let target = plugins.join("demo");
    fs::create_dir_all(&target).expect("create v1 plugin");
    fs::write(
        target.join("plugin.json"),
        r#"{"name":"Demo","author":"Alice","api_version":1}"#,
    )
    .expect("write v1 plugin.json");

    let v2_main = [
        "from pathlib import Path",
        "_here = Path(__file__).resolve().parent",
        "for _previous in _here.parent.glob('.demo.previous-*'):",
        "    _previous.chmod(0o500)",
        "class Plugin:",
        "    async def ping(self):",
        "        return 'v2'",
    ]
    .join("\n");
    let zip_bytes = build_plugin_zip("", "Demo", "2.0.0", v2_main.as_bytes(), &[]);
    let zip_path = paths.user_home().join("demo-v2.zip");
    fs::write(&zip_path, &zip_bytes).expect("write v2 zip");
    let sha256 = hex::encode(Sha256::digest(&zip_bytes));

    let manager = Arc::new(
        PluginManager::open(
            paths.clone(),
            supervisor_config(Duration::from_secs(5)),
            "0.1.0",
        )
        .expect("open manager"),
    );
    let install_result = manager
        .install_plugin(InstallPluginRequest {
            source: InstallPluginSource::LocalZip {
                path: zip_path,
                sha256: Some(sha256),
                user_confirmed: false,
            },
            directory_hint: None,
            expected_name: None,
            expected_version: None,
        })
        .await;

    let summaries = manager.list_plugins();
    let target_main = fs::read_to_string(target.join("main.py")).ok();
    let journal = journal_state(&plugins, "demo");
    let _ = restore_permissions(&plugins);
    manager.shutdown_all().await;

    assert!(
        install_result.is_ok(),
        "confirmed install must not be reported as failure when cleanup fails; \
         result={install_result:?}, summaries={summaries:?}, target={target_main:?}, journal={journal:?}"
    );
    let outcome = install_result.expect("checked ok");
    assert_eq!(outcome.version.as_deref(), Some("2.0.0"));
    assert_eq!(target_main.as_deref(), Some(v2_main.as_str()));
}
