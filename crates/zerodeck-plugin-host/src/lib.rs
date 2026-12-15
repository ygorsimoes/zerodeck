//! Out-of-process plugin runtime abstraction, `socketpair` IPC, and supervisor for `ZeroDeck`.

mod env;
mod error;
mod proc_stats;
mod runtime;
mod supervisor;

pub use env::{PluginSpawnSpec, build_plugin_env};
pub use error::HostError;
pub use proc_stats::WorkerResources;
pub use runtime::{BoxHostFuture, PluginRuntime, PythonHostConfig};
pub use supervisor::{ManagedPlugin, PluginEvent, PluginState, PluginSupervisor, SupervisorConfig};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use serde_json::json;
    use uuid::Uuid;
    use zerodeck_platform::PlatformPaths;
    use zerodeck_protocol::PluginManifest;

    use crate::{
        HostError, PluginRuntime, PluginSpawnSpec, PluginState, PluginSupervisor, PythonHostConfig,
        SupervisorConfig, build_plugin_env,
    };

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!("zerodeck-{label}-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self(path)
        }

        /// Short root for tests that bind a Unix socket: `sun_path` is limited to ~104 bytes on
        /// macOS, while the default per-user temp directory is already longer than that.
        #[cfg(unix)]
        fn short(_label: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};

            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "z{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create short temp test dir");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn python_host_dir() -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../hosts/python")
            .canonicalize()
            .expect("resolve hosts/python")
            .display()
            .to_string()
    }

    fn test_paths(root: &Path) -> PlatformPaths {
        let root_str = root.display().to_string();
        let home_str = root.join("home").display().to_string();
        fs::create_dir_all(&home_str).expect("create home dir");
        let lookup = HashMap::from([
            ("UNPRIVILEGED_PATH", root_str.as_str()),
            ("PRIVILEGED_PATH", root_str.as_str()),
            ("DECKY_USER_HOME", home_str.as_str()),
            ("HOME", home_str.as_str()),
        ]);
        PlatformPaths::from_lookup(|k| lookup.get(k).map(|v| (*v).to_owned()))
    }

    fn fast_supervisor_config() -> SupervisorConfig {
        SupervisorConfig {
            python_host: PythonHostConfig {
                python_bin: "python3".to_owned(),
                host_module_path: Some(python_host_dir()),
            },
            startup_timeout: Duration::from_secs(15),
            shutdown_timeout: Duration::from_millis(250),
            call_timeout: Duration::from_secs(60),
            max_concurrent_calls: 16,
            max_queued_call_bytes: 8 * 1024 * 1024,
            crash_window: Duration::from_secs(30),
            max_crashes_in_window: 3,
            stability_window: Duration::from_secs(30),
            initial_backoff: Duration::from_millis(30),
            max_backoff: Duration::from_millis(120),
        }
    }

    fn write_plugin(
        paths: &PlatformPaths,
        directory: &str,
        manifest: &PluginManifest,
        main_py: &str,
    ) -> PluginSpawnSpec {
        let plugin_dir = paths.plugins_dir().join(directory);
        fs::create_dir_all(&plugin_dir).expect("create plugin dir");
        let entrypoint = plugin_dir.join("main.py");
        fs::write(&entrypoint, main_py).expect("write main.py");
        PluginSpawnSpec {
            generation: format!("test-{directory}"),
            directory: directory.to_owned(),
            manifest: manifest.clone(),
            version: Some("1.0.0".to_owned()),
            host_user: "deck".to_owned(),
            host_user_home: paths.user_home().to_path_buf(),
            loader_version: "0.1.0".to_owned(),
            entrypoint,
            backend: None,
        }
    }

    #[cfg(unix)]
    fn write_native_plugin(
        paths: &PlatformPaths,
        directory: &str,
        manifest: &PluginManifest,
        script: &str,
    ) -> PluginSpawnSpec {
        use std::os::unix::fs::PermissionsExt;

        let plugin_dir = paths.plugins_dir().join(directory);
        let backend = plugin_dir.join("bin/backend");
        fs::create_dir_all(backend.parent().expect("backend parent")).expect("create bin dir");
        fs::write(&backend, script).expect("write native backend");
        let mut permissions = fs::metadata(&backend)
            .expect("stat native backend")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&backend, permissions).expect("chmod native backend");

        let mut manifest = manifest.clone();
        manifest.backend = Some("bin/backend".to_owned());
        PluginSpawnSpec {
            generation: format!("test-{directory}"),
            directory: directory.to_owned(),
            manifest,
            version: Some("1.0.0".to_owned()),
            host_user: "deck".to_owned(),
            host_user_home: paths.user_home().to_path_buf(),
            loader_version: "0.1.0".to_owned(),
            entrypoint: plugin_dir.join("main.py"),
            backend: Some(backend),
        }
    }

    #[test]
    fn python_worker_never_writes_bytecode_into_the_generation() {
        let dir = TestDir::new("bytecode");
        let paths = test_paths(&dir.0);
        let manifest = PluginManifest {
            name: "Bytecode".to_owned(),
            author: "test".to_owned(),
            flags: Vec::new(),
            api_version: 1,
            backend: None,
        };
        let spec = write_plugin(&paths, "bytecode", &manifest, "class Plugin:\n    pass\n");
        let command = fast_supervisor_config()
            .python_host
            .build_command(&spec, &paths);
        let command = command.as_std();
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args.first().map(String::as_str), Some("-B"));
        assert!(
            command.get_envs().any(|(key, value)| {
                key == "PYTHONDONTWRITEBYTECODE" && value.is_some_and(|value| value == "1")
            }),
            "the worker must inherit bytecode suppression even after env_clear"
        );
    }

    #[test]
    fn build_plugin_env_sets_all_decky_vars_and_respects_root_flag() {
        let lookup = HashMap::from([
            ("UNPRIVILEGED_PATH", "/home/deck/homebrew"),
            ("PRIVILEGED_PATH", "/home/deck/homebrew"),
            ("DECKY_USER_HOME", "/home/deck"),
        ]);
        let paths = PlatformPaths::from_lookup(|k| lookup.get(k).map(|v| (*v).to_owned()));

        let spec = PluginSpawnSpec {
            generation: "test-powertools".to_owned(),
            directory: "powertools".to_owned(),
            manifest: PluginManifest {
                name: "PowerTools".to_owned(),
                author: "NGnius".to_owned(),
                flags: vec!["root".to_owned()],
                api_version: 1,
                backend: None,
            },
            version: Some("1.5.0".to_owned()),
            host_user: "deck".to_owned(),
            host_user_home: PathBuf::from("/home/deck"),
            loader_version: "0.1.0".to_owned(),
            entrypoint: PathBuf::from("/home/deck/homebrew/plugins/powertools/main.py"),
            backend: None,
        };

        let env = build_plugin_env(&spec, &paths);
        assert_eq!(env.get("USER").map(String::as_str), Some("root"));
        assert_eq!(env.get("HOME").map(String::as_str), Some("/root"));
        assert_eq!(env.get("DECKY_USER").map(String::as_str), Some("deck"));
        assert_eq!(
            env.get("DECKY_HOME").map(String::as_str),
            Some("/home/deck/homebrew")
        );
        assert_eq!(
            env.get("DECKY_PLUGIN_SETTINGS_DIR").map(String::as_str),
            Some("/home/deck/homebrew/settings/powertools")
        );
        assert_eq!(
            env.get("DECKY_PLUGIN_RUNTIME_DIR").map(String::as_str),
            Some("/home/deck/homebrew/data/powertools")
        );
        assert_eq!(
            env.get("DECKY_PLUGIN_LOG_DIR").map(String::as_str),
            Some("/home/deck/homebrew/logs/powertools")
        );
        assert_eq!(
            env.get("DECKY_PLUGIN_DIR").map(String::as_str),
            Some("/home/deck/homebrew/plugins/powertools")
        );
        assert_eq!(
            env.get("DECKY_PLUGIN_NAME").map(String::as_str),
            Some("PowerTools")
        );
        assert_eq!(
            env.get("DECKY_PLUGIN_VERSION").map(String::as_str),
            Some("1.5.0")
        );
    }

    #[test]
    fn build_plugin_env_uses_host_user_home_even_when_paths_user_home_is_root() {
        let lookup = HashMap::from([
            ("UNPRIVILEGED_PATH", "/home/deck/homebrew"),
            ("PRIVILEGED_PATH", "/home/deck/homebrew"),
            ("HOME", "/root"),
        ]);
        let paths = PlatformPaths::from_lookup(|k| lookup.get(k).map(|v| (*v).to_owned()));

        let non_root_spec = PluginSpawnSpec {
            generation: "test-myplug".to_owned(),
            directory: "myplug".to_owned(),
            manifest: PluginManifest {
                name: "MyPlug".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            version: None,
            host_user: "deck".to_owned(),
            host_user_home: PathBuf::from("/home/deck"),
            loader_version: "0.1.0".to_owned(),
            entrypoint: PathBuf::from("/home/deck/homebrew/plugins/myplug/main.py"),
            backend: None,
        };
        let env = build_plugin_env(&non_root_spec, &paths);
        assert_eq!(env.get("HOME").map(String::as_str), Some("/home/deck"));
        assert_eq!(
            env.get("DECKY_USER_HOME").map(String::as_str),
            Some("/home/deck")
        );

        let root_spec = PluginSpawnSpec {
            manifest: PluginManifest {
                flags: vec!["root".to_owned()],
                ..non_root_spec.manifest.clone()
            },
            ..non_root_spec
        };
        let root_env = build_plugin_env(&root_spec, &paths);
        assert_eq!(root_env.get("HOME").map(String::as_str), Some("/root"));
        assert_eq!(
            root_env.get("DECKY_USER_HOME").map(String::as_str),
            Some("/home/deck")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_spawns_python_worker_over_socketpair_and_calls_v0_and_v1_methods() {
        let dir = TestDir::new("sup-v0-v1");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let mut events = supervisor.subscribe_events();

        let v0_spec = write_plugin(
            &paths,
            "legacy_plug",
            &PluginManifest {
                name: "LegacyPlug".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 0,
                backend: None,
            },
            r#"import os, decky_plugin
class Plugin:
    @classmethod
    async def cls_echo(cls, msg="hi"):
        return f"cls:{msg}:{decky_plugin.DECKY_PLUGIN_NAME}:{os.path.basename(os.getcwd())}"
    @staticmethod
    async def static_echo(msg="hi"):
        return f"static:{msg}"
    async def plain_echo(self, msg="hi"):
        return f"plain:{msg}"
"#,
        );

        let v1_spec = write_plugin(
            &paths,
            "modern_plug",
            &PluginManifest {
                name: "ModernPlug".to_owned(),
                author: "Bob".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"import decky, helper_mod
from settings import SettingsManager
from helpers import get_ssl_context

class Plugin:
    async def _main(self):
        self.cfg = SettingsManager("settings", default_settings={"count": 1})

    async def bump_and_emit(self, delta):
        ctx = get_ssl_context()
        new_val = self.cfg.getSetting("count", 0) + delta
        self.cfg.setSetting("count", new_val)
        await decky.emit("bumped", new_val, helper_mod.TAG, hasattr(ctx, "wrap_socket"))
        return new_val

    async def explode(self):
        raise ValueError("bad value")
"#,
        );
        let py_mods = paths.plugins_dir().join("modern_plug").join("py_modules");
        fs::create_dir_all(&py_mods).expect("create py_modules");
        fs::write(py_mods.join("helper_mod.py"), "TAG = 'vendored'\n").expect("write helper_mod");

        let v0 = supervisor.spawn_plugin(v0_spec).await.expect("spawn v0");
        let v1 = supervisor.spawn_plugin(v1_spec).await.expect("spawn v1");

        assert_eq!(
            v0.call_method("cls_echo", json!({"msg": "a"}), true)
                .await
                .expect("cls_echo"),
            json!("cls:a:LegacyPlug:legacy_plug")
        );
        assert_eq!(
            v0.call_method("static_echo", json!({"msg": "b"}), true)
                .await
                .expect("static_echo"),
            json!("static:b")
        );
        assert_eq!(
            v0.call_method("plain_echo", json!({"msg": "c"}), true)
                .await
                .expect("plain_echo"),
            json!("plain:c")
        );

        let bumped = v1
            .call_method("bump_and_emit", json!([4]), false)
            .await
            .expect("bump_and_emit");
        assert_eq!(bumped, json!(5));

        let ev = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("receive event")
            .expect("broadcast ok");
        assert_eq!(ev.plugin, "ModernPlug");
        assert_eq!(ev.event, "bumped");
        assert_eq!(ev.args, vec![json!(5), json!("vendored"), json!(true)]);

        let err = v1
            .call_method("explode", json!([]), false)
            .await
            .expect_err("explode must fail");
        assert!(matches!(
            err,
            HostError::PluginCallFailed { ref name, ref message, traceback: Some(_) }
                if name == "ValueError" && message == "bad value"
        ));

        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_runs_native_backend_over_private_socket() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TestDir::short("zdn");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let mut events = supervisor.subscribe_events();

        let spec = write_native_plugin(
            &paths,
            "native_plug",
            &PluginManifest {
                name: "NativePlug".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"#!/usr/bin/env python3
import json
import os
import socket

sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.connect(os.environ["DECKY_PLUGIN_SOCKET"])
sock.sendall(
    json.dumps(
        {
            "type": 2,
            "event": "native_started",
            "args": [
                os.environ["DECKY_PLUGIN_SOCKET"],
                os.getcwd(),
                os.environ["DECKY_PLUGIN_DIR"],
            ],
        }
    ).encode()
    + b"\n"
)
reader = sock.makefile("rb")
for line in reader:
    message = json.loads(line)
    if message.get("type") == 0:
        reply = {
            "type": 1,
            "id": message["id"],
            "success": True,
            "res": message.get("args"),
        }
        sock.sendall(json.dumps(reply).encode() + b"\n")
"#,
        );
        let socket_path = paths.data_dir().join("native_plug").join("plugin.sock");
        let socket_dir = paths.data_dir().join("native_plug");

        let worker = supervisor.spawn_plugin(spec).await.expect("spawn native");
        worker
            .wait_ready("test-native_plug", Duration::from_secs(5))
            .await
            .expect("native worker ready");
        assert_eq!(worker.state(), PluginState::Running);

        assert_eq!(
            worker
                .call_method("echo", json!({"msg": "hello"}), false)
                .await
                .expect("native call"),
            json!({"msg": "hello"})
        );

        let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("receive native event")
            .expect("broadcast ok");
        assert_eq!(event.plugin, "NativePlug");
        assert_eq!(event.event, "native_started");
        let plugin_dir = paths.plugins_dir().join("native_plug");
        let canonical_plugin_dir = fs::canonicalize(&plugin_dir).expect("canonical plugin dir");
        assert_eq!(
            event.args,
            vec![
                json!(socket_path.display().to_string()),
                json!(canonical_plugin_dir.display().to_string()),
                json!(plugin_dir.display().to_string()),
            ]
        );

        assert!(socket_path.starts_with(paths.data_dir()));
        assert_eq!(
            fs::metadata(&socket_dir)
                .expect("stat socket dir")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&socket_path)
                .expect("stat socket")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );

        worker.shutdown(false).await.expect("native shutdown");
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn native_backend_that_connects_then_exits_is_not_confirmed() {
        let dir = TestDir::short("zdnx");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let spec = write_native_plugin(
            &paths,
            "native_exit",
            &PluginManifest {
                name: "NativeExit".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"#!/usr/bin/env python3
import os
import socket

sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.connect(os.environ["DECKY_PLUGIN_SOCKET"])
sock.close()
"#,
        );
        let worker = supervisor.spawn_plugin(spec).await.expect("spawn native");
        let ready = worker
            .wait_ready("test-native_exit", Duration::from_secs(5))
            .await;
        assert!(
            matches!(ready, Err(HostError::StartupFailed(_))),
            "a backend that connects and exits must not be confirmed: {ready:?}"
        );
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_refuses_native_backend_for_root_plugin() {
        let dir = TestDir::short("zdnr");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let spec = write_native_plugin(
            &paths,
            "native_root",
            &PluginManifest {
                name: "NativeRoot".to_owned(),
                author: "Alice".to_owned(),
                flags: vec!["root".to_owned()],
                api_version: 1,
                backend: None,
            },
            "#!/bin/sh\nexit 0\n",
        );

        let err = supervisor
            .spawn_plugin(spec)
            .await
            .expect_err("root native backend must be refused");
        assert!(matches!(
            err,
            HostError::NativeRootPlugin(ref name) if name == "NativeRoot"
        ));
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_refuses_root_plugin_when_the_daemon_is_unprivileged() {
        if zerodeck_platform::current_process_identity().euid == 0 {
            // The privileged suite covers the root daemon; this assertion is for the default user.
            return;
        }
        let dir = TestDir::short("zdru");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "root_unprivileged",
            &PluginManifest {
                name: "RootUnprivileged".to_owned(),
                author: "Alice".to_owned(),
                flags: vec!["root".to_owned()],
                api_version: 1,
                backend: None,
            },
            "class Plugin:\n    async def _main(self):\n        pass\n",
        );

        let err = supervisor
            .spawn_plugin(spec)
            .await
            .expect_err("an unprivileged daemon cannot grant root");
        assert!(matches!(
            err,
            HostError::RootPluginRequiresPrivileges(ref name) if name == "RootUnprivileged"
        ));
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn worker_is_not_running_before_migration_finishes() {
        let dir = TestDir::new("sup-migration-ready");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let mut events = supervisor.subscribe_events();
        let release = dir.0.join("finish-migration");
        let spec = write_plugin(
            &paths,
            "migrating",
            &PluginManifest {
                name: "Migrating".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            &format!(
                r#"import asyncio, decky
from pathlib import Path

class Plugin:
    async def _migration(self):
        await decky.emit("migrating")
        while not Path({release:?}).exists():
            await asyncio.sleep(0.01)

    async def _main(self):
        await asyncio.Event().wait()

    async def ping(self):
        return "pong"
"#
            ),
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        let event = tokio::time::timeout(Duration::from_secs(3), events.recv())
            .await
            .expect("migration started before timeout")
            .expect("migration event");
        assert_eq!(event.event, "migrating");
        assert_eq!(worker.state(), PluginState::Starting);
        fs::write(release, "").expect("let the migration finish");
        assert_eq!(
            worker
                .call_method("ping", json!([]), false)
                .await
                .expect("RPC ready"),
            json!("pong")
        );
        assert!(matches!(
            worker
                .wait_ready("another-generation", Duration::from_secs(3))
                .await,
            Err(HostError::GenerationMismatch)
        ));
        worker
            .wait_ready("test-migrating", Duration::from_secs(20))
            .await
            .expect("long-running main must not block readiness");
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn worker_cannot_confirm_ready_after_early_main_failure() {
        let dir = TestDir::new("sup-main-failed");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(
            paths.clone(),
            SupervisorConfig {
                startup_timeout: Duration::from_secs(15),
                ..fast_supervisor_config()
            },
        )
        .expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "early_failure",
            &PluginManifest {
                name: "EarlyFailure".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "import asyncio\nclass Plugin:\n    async def _main(self):\n        await asyncio.sleep(0.1)\n        raise ValueError('startup failure')\n",
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        let result = worker
            .wait_ready("test-early_failure", Duration::from_secs(20))
            .await;
        assert!(
            matches!(result, Err(HostError::StartupFailed(reason)) if reason.contains("startup failure"))
        );
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn worker_must_answer_ipc_at_end_of_startup_observation() {
        let dir = TestDir::new("sup-main-blocks-ipc");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(
            paths.clone(),
            SupervisorConfig {
                startup_timeout: Duration::from_secs(15),
                ..fast_supervisor_config()
            },
        )
        .expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "stalled_ipc",
            &PluginManifest {
                name: "StalledIpc".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "import asyncio, threading\nclass Plugin:\n    async def _main(self):\n        await asyncio.sleep(0.2)\n        threading.Event().wait()\n",
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        let result = worker
            .wait_ready("test-stalled_ipc", Duration::from_secs(20))
            .await;
        assert!(matches!(result, Err(HostError::StartupFailed(_))));
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rpc_timeout_reports_without_killing_the_worker() {
        let dir = TestDir::new("sup-rpc-timeout");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(
            paths.clone(),
            SupervisorConfig {
                call_timeout: Duration::from_millis(500),
                ..fast_supervisor_config()
            },
        )
        .expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "slow_call",
            &PluginManifest {
                name: "SlowCall".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "import asyncio\nclass Plugin:\n    async def hang(self):\n        await asyncio.Event().wait()\n\n    async def echo(self, message):\n        return message\n",
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");

        let result = tokio::time::timeout(
            Duration::from_secs(5),
            worker.call_method("hang", json!([]), false),
        )
        .await
        .expect("the loader must time the call out itself");

        assert!(
            matches!(result, Err(HostError::CallTimeout { .. })),
            "expected a call timeout, got {result:?}"
        );
        assert_eq!(
            worker
                .call_method("echo", json!(["still alive"]), false)
                .await
                .expect("the worker must stay usable after a timed-out call"),
            json!("still alive")
        );
        assert_eq!(
            worker.pending_calls_for_tests(),
            0,
            "a timed-out call must not leak its waiter"
        );
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn per_plugin_call_slots_serialize_calls_beyond_the_limit() {
        let dir = TestDir::new("sup-call-slots");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(
            paths.clone(),
            SupervisorConfig {
                max_concurrent_calls: 1,
                call_timeout: Duration::from_secs(5),
                ..fast_supervisor_config()
            },
        )
        .expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "serialized",
            &PluginManifest {
                name: "Serialized".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "import asyncio\nclass Plugin:\n    async def wait_ms(self, ms):\n        await asyncio.sleep(ms / 1000.0)\n        return ms\n",
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        worker
            .wait_ready("test-serialized", Duration::from_secs(20))
            .await
            .expect("worker ready");

        let started = std::time::Instant::now();
        let (first, second) = tokio::join!(
            worker.call_method("wait_ms", json!([180]), false),
            worker.call_method("wait_ms", json!([180]), false),
        );
        first.expect("first call");
        second.expect("second call");
        assert!(
            started.elapsed() >= Duration::from_millis(340),
            "one call slot must serialize two 180 ms calls: {:?}",
            started.elapsed()
        );
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn oversized_calls_are_rejected_before_entering_the_ipc_queue() {
        let dir = TestDir::new("sup-call-too-large");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "large_args",
            &PluginManifest {
                name: "LargeArgs".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "class Plugin:\n    async def echo(self, value):\n        return len(value)\n",
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        worker
            .wait_ready("test-large_args", Duration::from_secs(20))
            .await
            .expect("worker ready");

        let result = worker
            .call_method("echo", json!(["x".repeat(5 * 1024 * 1024)]), false)
            .await;
        assert!(
            matches!(result, Err(HostError::CallTooLarge { .. })),
            "expected an oversized-call rejection, got {result:?}"
        );
        assert_eq!(worker.pending_calls_for_tests(), 0);
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_first_migration_cannot_be_confirmed_by_a_later_retry() {
        let dir = TestDir::new("sup-first-migration-fails");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");
        let marker = dir.0.join("migration-attempted");
        let mut events = supervisor.subscribe_events();
        let spec = write_plugin(
            &paths,
            "retry_migration",
            &PluginManifest {
                name: "RetryMigration".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            &format!(
                r#"import decky
from pathlib import Path

class Plugin:
    async def _migration(self):
        marker = Path({marker:?})
        if not marker.exists():
            marker.touch()
            raise ValueError("first migration failed")
        await decky.emit("retry")

    async def ping(self):
        return "pong"
"#
            ),
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("supervisor retries migration")
            .expect("migration event on retry");
        assert_eq!(event.event, "retry");
        assert_eq!(
            worker
                .call_method("ping", json!([]), false)
                .await
                .expect("retry can serve calls"),
            json!("pong")
        );
        let result = worker
            .wait_ready("test-retry_migration", Duration::from_secs(20))
            .await;
        assert!(matches!(result, Err(HostError::StartupFailed(_))));
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_stops_a_worker_that_never_finishes_migration() {
        let dir = TestDir::new("sup-migration-timeout");
        let paths = test_paths(&dir.0);
        let config = SupervisorConfig {
            startup_timeout: Duration::from_millis(500),
            max_crashes_in_window: 1,
            ..fast_supervisor_config()
        };
        let supervisor = PluginSupervisor::new(paths.clone(), config).expect("init supervisor");
        let spec = write_plugin(
            &paths,
            "stalled",
            &PluginManifest {
                name: "Stalled".to_owned(),
                author: "Tester".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "import asyncio\nclass Plugin:\n    async def _migration(self):\n        await asyncio.Event().wait()\n",
        );
        let worker = supervisor
            .spawn_plugin(spec)
            .await
            .expect("start supervisor");
        tokio::time::timeout(Duration::from_secs(3), async {
            while worker.state() != PluginState::Failed {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("supervisor should enforce its startup deadline");
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_cancels_in_flight_calls_with_worker_stopped_and_restarts_with_backoff() {
        let dir = TestDir::new("sup-crash-restart");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");

        let spec = write_plugin(
            &paths,
            "crashy",
            &PluginManifest {
                name: "Crashy".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"import os
class Plugin:
    async def crash_now(self):
        os._exit(1)

    async def ping(self):
        return "pong"
"#,
        );

        let handle = supervisor.spawn_plugin(spec).await.expect("spawn crashy");
        let err = handle
            .call_method("crash_now", json!([]), false)
            .await
            .expect_err("in-flight call must fail when worker dies");
        assert!(matches!(err, HostError::WorkerStopped));

        // Wait for backoff respawn and verify the plugin recovers cleanly.
        let mut recovered = false;
        for _ in 0..40 {
            if supervisor.plugin_state("Crashy") == Some(PluginState::Running)
                && handle.call_method("ping", json!([]), false).await.ok() == Some(json!("pong"))
            {
                recovered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(recovered, "worker did not recover after crash backoff");
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_trips_crash_loop_to_failed_after_repeated_crashes() {
        let dir = TestDir::new("sup-crash-loop");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");

        let spec = write_plugin(
            &paths,
            "broken_boot",
            &PluginManifest {
                name: "BrokenBoot".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            "raise RuntimeError('import failure')\n",
        );

        let _ = supervisor.spawn_plugin(spec).await;

        let mut tripped = false;
        for _ in 0..60 {
            if supervisor.plugin_state("BrokenBoot") == Some(PluginState::Failed) {
                tripped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(tripped, "crash loop never tripped to PluginState::Failed");
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_shutdown_runs_uninstall_lifecycle_and_kills_hung_worker() {
        let dir = TestDir::new("sup-shutdown");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");

        let flag_path = dir.0.join("uninstalled.flag");
        let uninstall_spec = write_plugin(
            &paths,
            "uninstall_plug",
            &PluginManifest {
                name: "UninstallPlug".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            &format!(
                r#"from pathlib import Path
class Plugin:
    async def _uninstall(self):
        Path({:?}).write_text("bye", encoding="utf-8")
    async def ping(self):
        return "ok"
"#,
                flag_path.display().to_string()
            ),
        );

        let hung_spec = write_plugin(
            &paths,
            "hung_plug",
            &PluginManifest {
                name: "HungPlug".to_owned(),
                author: "Bob".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"import signal, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
class Plugin:
    async def _unload(self):
        time.sleep(10)
    async def ping(self):
        return "ok"
"#,
        );

        let u = supervisor
            .spawn_plugin(uninstall_spec)
            .await
            .expect("spawn uninstall");
        assert_eq!(
            u.call_method("ping", json!([]), false).await.expect("ping"),
            json!("ok")
        );
        u.shutdown(true).await.expect("uninstall shutdown");
        assert_eq!(
            fs::read_to_string(&flag_path).expect("read uninstall flag"),
            "bye"
        );

        let h = supervisor
            .spawn_plugin(hung_spec)
            .await
            .expect("spawn hung");
        assert_eq!(
            h.call_method("ping", json!([]), false).await.expect("ping"),
            json!("ok")
        );
        let start = std::time::Instant::now();
        h.shutdown(false).await.expect("forced kill shutdown");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "hung worker shutdown took too long: {:?}",
            start.elapsed()
        );

        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_restarts_worker_after_oversized_ipc_frame() {
        let dir = TestDir::new("sup-oversized-ipc");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");

        let spec = write_plugin(
            &paths,
            "huge_ipc",
            &PluginManifest {
                name: "HugeIpc".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"class Plugin:
    async def huge(self):
        return "x" * (5 * 1024 * 1024)
    async def ping(self):
        return "ok"
"#,
        );

        let handle = supervisor.spawn_plugin(spec).await.expect("spawn");
        let err = tokio::time::timeout(
            Duration::from_secs(3),
            handle.call_method("huge", json!([]), false),
        )
        .await
        .expect("oversized frame must not hang caller")
        .expect_err("oversized frame must error");
        assert!(matches!(err, HostError::WorkerStopped));

        let mut recovered = false;
        for _ in 0..40 {
            if supervisor.plugin_state("HugeIpc") == Some(PluginState::Running)
                && supervisor
                    .call_method("HugeIpc", "ping", json!([]), false)
                    .await
                    .ok()
                    == Some(json!("ok"))
            {
                recovered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            recovered,
            "worker was not restarted after oversized IPC frame"
        );
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_drains_oversized_stdout_lines_without_breaking_pipe() {
        let dir = TestDir::new("sup-big-stdout");
        let paths = test_paths(&dir.0);
        let supervisor = PluginSupervisor::new(paths.clone(), fast_supervisor_config())
            .expect("init supervisor");

        let spec = write_plugin(
            &paths,
            "noisy_plug",
            &PluginManifest {
                name: "NoisyPlug".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            r#"class Plugin:
    async def shout(self):
        print("A" * 32768, flush=True)
        print("still alive", flush=True)
        return "ok"
"#,
        );

        let handle = supervisor.spawn_plugin(spec).await.expect("spawn");
        assert_eq!(
            handle
                .call_method("shout", json!([]), false)
                .await
                .expect("first shout"),
            json!("ok")
        );
        // Second call verifies stdout pipe did not break with BrokenPipeError.
        assert_eq!(
            handle
                .call_method("shout", json!([]), false)
                .await
                .expect("second shout"),
            json!("ok")
        );
        supervisor.shutdown_all().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_shutdown_all_terminates_multiple_hung_workers_concurrently() {
        let dir = TestDir::new("sup-concurrent-shutdown");
        let paths = test_paths(&dir.0);
        let mut cfg = fast_supervisor_config();
        cfg.shutdown_timeout = Duration::from_millis(300);
        let supervisor = PluginSupervisor::new(paths.clone(), cfg).expect("init supervisor");

        for idx in 0..3 {
            let name = format!("Hung{idx}");
            let folder = format!("hung_{idx}");
            let spec = write_plugin(
                &paths,
                &folder,
                &PluginManifest {
                    name: name.clone(),
                    author: "Bob".to_owned(),
                    flags: vec![],
                    api_version: 1,
                    backend: None,
                },
                r#"import signal, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
class Plugin:
    async def _unload(self):
        time.sleep(10)
    async def ping(self):
        return "ok"
"#,
            );
            let h = supervisor.spawn_plugin(spec).await.expect("spawn hung");
            assert_eq!(
                h.call_method("ping", json!([]), false).await.expect("ping"),
                json!("ok")
            );
        }

        let start = std::time::Instant::now();
        supervisor.shutdown_all().await;
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(750),
            "shutdown_all took {elapsed:?}; expected concurrent shutdown (< 750ms)"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn supervisor_concurrent_reloads_and_shutdown_do_not_leak_workers() {
        let dir = TestDir::new("sup-reload-race");
        let paths = test_paths(&dir.0);
        let supervisor = std::sync::Arc::new(
            PluginSupervisor::new(paths.clone(), fast_supervisor_config())
                .expect("init supervisor"),
        );

        let pid_log = dir.0.join("pids.txt");
        let spec = write_plugin(
            &paths,
            "race_plug",
            &PluginManifest {
                name: "RacePlug".to_owned(),
                author: "Alice".to_owned(),
                flags: vec![],
                api_version: 1,
                backend: None,
            },
            &format!(
                r#"import os
from pathlib import Path
class Plugin:
    async def _main(self):
        with open({:?}, "a", encoding="utf-8") as f:
            f.write(f"{{os.getpid()}}\n")
    async def ping(self):
        return "ok"
"#,
                pid_log.display().to_string()
            ),
        );

        supervisor.spawn_plugin(spec).await.expect("initial spawn");
        let s1 = supervisor.clone();
        let s2 = supervisor.clone();
        let t1 = tokio::spawn(async move { s1.reload_plugin("RacePlug").await });
        let t2 = tokio::spawn(async move { s2.reload_plugin("RacePlug").await });
        let _ = tokio::join!(t1, t2);
        supervisor.shutdown_all().await;

        assert_eq!(supervisor.plugin_state("RacePlug"), None);
        // Any spawned PIDs should exit cleanly; verify after brief settle none remain alive.
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Ok(contents) = fs::read_to_string(&pid_log) {
            for line in contents.lines().filter(|l| !l.trim().is_empty()) {
                let pid: i32 = line.trim().parse().expect("pid int");
                if let Some(p) = rustix::process::Pid::from_raw(pid) {
                    assert!(
                        rustix::process::test_kill_process(p).is_err(),
                        "leaked live worker PID {pid}"
                    );
                }
            }
        }
    }
}
