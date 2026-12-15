use std::future::Future;
use std::pin::Pin;

use serde_json::Value;
use tokio::process::Command;
use zerodeck_platform::PlatformPaths;

use crate::{HostError, PluginSpawnSpec, build_plugin_env};

/// Boxed async future used by [`PluginRuntime`] to remain object-safe across backends.
pub type BoxHostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, HostError>> + Send + 'a>>;

/// Abstraction over out-of-process plugin runtimes (Python host, future native/WASM hosts).
pub trait PluginRuntime: Send + Sync {
    /// Invokes a named RPC method on the plugin worker.
    fn call_method<'a>(
        &'a self,
        method: &'a str,
        args: Value,
        legacy: bool,
    ) -> BoxHostFuture<'a, Value>;

    /// Requests graceful shutdown of the plugin worker.
    fn shutdown(&self, uninstall: bool) -> BoxHostFuture<'_, ()>;
}

/// Configuration for launching the external `zerodeck-py-host` worker via system `python3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonHostConfig {
    pub python_bin: String,
    pub host_module_path: Option<String>,
}

impl Default for PythonHostConfig {
    fn default() -> Self {
        Self {
            python_bin: "python3".to_owned(),
            host_module_path: None,
        }
    }
}

const PRESERVED_BASE_ENV_VARS: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TZ",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// Applies the sanitized base environment shared by Python and native plugin backends.
pub(crate) fn apply_base_env(cmd: &mut Command, spec: &PluginSpawnSpec, paths: &PlatformPaths) {
    cmd.env_clear();
    for key in PRESERVED_BASE_ENV_VARS {
        if let Ok(value) = std::env::var(key) {
            cmd.env(key, value);
        }
    }
    cmd.envs(build_plugin_env(spec, paths));
}

impl PythonHostConfig {
    /// Builds a sanitized `tokio::process::Command` with `env_clear()`, `cwd`, and `DECKY_*` env.
    #[must_use]
    pub fn build_command(&self, spec: &PluginSpawnSpec, paths: &PlatformPaths) -> Command {
        let mut cmd = Command::new(&self.python_bin);
        cmd.arg("-B");
        cmd.arg("-m").arg("zerodeck_py_host");
        cmd.arg("--entrypoint").arg(&spec.entrypoint);
        cmd.arg("--plugin-name").arg(&spec.manifest.name);
        cmd.arg("--generation").arg(&spec.generation);
        cmd.arg("--api-version")
            .arg(spec.manifest.api_version.to_string());

        apply_base_env(&mut cmd, spec, paths);
        // The Python worker is spawned from an immutable generation; bytecode caches would mutate
        // that tree and invalidate the authenticated integrity inventory.
        cmd.env("PYTHONDONTWRITEBYTECODE", "1");

        let python_path = self
            .host_module_path
            .clone()
            .or_else(|| std::env::var("PYTHONPATH").ok().filter(|v| !v.is_empty()));
        if let Some(module_path) = python_path {
            cmd.env("PYTHONPATH", module_path);
        }

        if let Some(plugin_dir) = spec.entrypoint.parent()
            && plugin_dir.is_dir()
        {
            cmd.current_dir(plugin_dir);
        }

        cmd
    }
}
