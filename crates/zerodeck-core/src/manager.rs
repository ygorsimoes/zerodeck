use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use tokio::sync::{Notify, broadcast};
use tracing::warn;
use uuid::Uuid;
use zerodeck_platform::{PlatformError, PlatformPaths, PrivilegeTarget, SafePath, lock_unpoisoned};
use zerodeck_plugin_host::{
    HostError, PluginEvent, PluginSpawnSpec, PluginState, PluginSupervisor, SupervisorConfig,
};
use zerodeck_protocol::{PluginLoadType, PluginManifest};

use crate::blocking::run_blocking;
use crate::discovery::discover_single_plugin;
use crate::settings::insert_dotted;
use crate::{
    CheckedHttpClient, CoreError, DiscoveredPlugin, FilePicker, FilePickerListing, FilePickerQuery,
    InstallOutcome, InstallPluginRequest, InstallerLimits, OutboundHttpPolicy, PendingReplacement,
    SettingsManager, StagedPluginInstall, commit_staged_plugin_keeping_previous, discover_plugins,
    prepare_staged_plugin,
};

const DISABLED_PLUGINS_KEY: &str = "disabledPlugins";
const LEGACY_DISABLED_PLUGINS_KEY: &str = "disabled_plugins";
const PLUGIN_ORDER_KEY: &str = "pluginOrder";

/// Public snapshot of a discovered plugin and its runtime state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSummary {
    pub name: String,
    pub directory: String,
    pub version: Option<String>,
    pub load_type: PluginLoadType,
    /// User preference persisted in `loader.json`.
    pub disabled: bool,
    /// Effective permission to load frontend/backend code now. False in safe mode even when the
    /// persisted `disabled` preference is false.
    pub loadable: bool,
    pub passive: bool,
    pub state: PluginState,
    /// Why the plugin's worker was refused at spawn; `state` is `Failed` while this is set.
    pub failure_reason: Option<String>,
    /// Artifact identity recorded at install time, used to bust the frontend bundle cache.
    pub revision: Option<String>,
}

/// Target subdirectory scope when resolving static files inside an installed plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginFileScope {
    Dist,
    Assets,
    Data,
    FrontendBundle,
}

/// Top-level lifecycle and hot-reload events broadcast by [`PluginManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoaderEvent {
    PluginsChanged {
        revision: u64,
        summaries: Vec<PluginSummary>,
    },
    PluginReloaded {
        plugin: String,
        directory: String,
    },
    FrontendReloaded {
        plugin: String,
        directory: String,
    },
}

/// Kind of tracked administrative plugin operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminOperationKind {
    Install,
    Uninstall,
    Reload,
}

/// Snapshot of an in-flight administrative operation tracked by [`PluginManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminOperationInfo {
    pub id: Uuid,
    pub kind: AdminOperationKind,
    pub target: String,
    pub started_at: Instant,
}

#[derive(Debug, Default)]
struct OperationRegistry {
    active: Mutex<HashMap<String, AdminOperationInfo>>,
    idle: Notify,
}

/// RAII guard holding an active administrative operation slot for a plugin target.
#[derive(Debug)]
#[must_use = "dropping the operation guard releases the target lock"]
pub struct OperationGuard {
    registry: Arc<OperationRegistry>,
    target: String,
    id: Uuid,
}

impl OperationGuard {
    /// Returns the unique identifier assigned to this operation.
    #[must_use]
    pub fn id(&self) -> Uuid {
        self.id
    }
}

impl Drop for OperationGuard {
    fn drop(&mut self) {
        let empty = {
            let mut guard = lock_unpoisoned(&self.registry.active);
            if guard
                .get(&self.target)
                .is_some_and(|info| info.id == self.id)
            {
                guard.remove(&self.target);
            }
            guard.is_empty()
        };
        if empty {
            self.registry.idle.notify_waiters();
        }
    }
}

/// Coordinates discovered plugins, `loader.json` settings, plugin installation, and worker
/// supervision.
#[derive(Debug)]
pub struct PluginManager {
    paths: PlatformPaths,
    settings: Arc<Mutex<SettingsManager>>,
    plugins: Mutex<Vec<DiscoveredPlugin>>,
    supervisor: PluginSupervisor,
    loader_version: String,
    http_client: CheckedHttpClient,
    installer_limits: InstallerLimits,
    lifecycle_lock: tokio::sync::Mutex<()>,
    /// Serializes `loader.json` writes so they reach disk in order; never held by readers.
    settings_writer: Arc<tokio::sync::Mutex<()>>,
    loader_events_tx: broadcast::Sender<LoaderEvent>,
    python_host_missing: Mutex<Option<String>>,
    /// Spawn preflight refusals by `manifest.name`, cleared when a later preflight passes.
    failure_reasons: Mutex<HashMap<String, String>>,
    /// In-flight administrative mutations keyed by plugin target.
    operations: Arc<OperationRegistry>,
    /// Monotonic inventory revision. Incremented together with the emitted snapshot under
    /// `lifecycle_lock` so `(revision, snapshot)` is an ordered, consistent pair.
    inventory_revision: std::sync::atomic::AtomicU64,
    /// Last emitted inventory snapshot, paired with its revision for consistent resync reads.
    last_inventory_snapshot: Mutex<(u64, Vec<PluginSummary>)>,
    /// Recovery mode: discovered plugins are listed but never executed.
    safe_mode: bool,
}

/// Builds a [`PluginManager`]; everything except paths and settings has a default (no plugins,
/// default supervisor config, this crate's version, the production HTTP policy, default limits).
#[derive(Debug)]
pub struct PluginManagerBuilder {
    paths: PlatformPaths,
    settings: SettingsManager,
    plugins: Vec<DiscoveredPlugin>,
    supervisor_config: SupervisorConfig,
    loader_version: String,
    http_client: Option<CheckedHttpClient>,
    installer_limits: InstallerLimits,
    safe_mode: bool,
}

impl PluginManagerBuilder {
    /// Recovery mode: list discovered plugins without executing any of them.
    #[must_use]
    pub fn safe_mode(mut self, safe_mode: bool) -> Self {
        self.safe_mode = safe_mode;
        self
    }
    /// Plugins already discovered under `plugins_dir`.
    #[must_use]
    pub fn plugins(mut self, plugins: Vec<DiscoveredPlugin>) -> Self {
        self.plugins = plugins;
        self
    }

    /// Worker supervision settings (Python host, timeouts, restart policy).
    #[must_use]
    pub fn supervisor_config(mut self, config: SupervisorConfig) -> Self {
        self.supervisor_config = config;
        self
    }

    /// Loader version reported to plugins as `DECKY_VERSION`.
    #[must_use]
    pub fn loader_version(mut self, version: impl Into<String>) -> Self {
        self.loader_version = version.into();
        self
    }

    /// Outbound HTTP client used by the installer (defaults to the production SSRF policy).
    #[must_use]
    pub fn http_client(mut self, client: CheckedHttpClient) -> Self {
        self.http_client = Some(client);
        self
    }

    /// Installer size and redirect limits.
    #[must_use]
    pub fn installer_limits(mut self, limits: InstallerLimits) -> Self {
        self.installer_limits = limits;
        self
    }

    /// Creates the manager and its supervisor.
    pub fn build(self) -> Result<PluginManager, CoreError> {
        PluginManager::from_builder(self)
    }
}

impl PluginManager {
    /// Opens `settings/loader.json`, discovers plugins under `paths.plugins_dir()`, and initializes
    /// the [`PluginSupervisor`] with the production HTTP policy and default installer limits.
    pub fn open(
        paths: PlatformPaths,
        config: SupervisorConfig,
        loader_version: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let settings = SettingsManager::open(paths.settings_dir().join("loader.json"))?;
        let plugins = discover_plugins(&paths.plugins_dir())?;
        Self::builder(paths, settings)
            .plugins(plugins)
            .supervisor_config(config)
            .loader_version(loader_version)
            .build()
    }

    /// Starts a [`PluginManagerBuilder`] from already-loaded settings.
    #[must_use]
    pub fn builder(paths: PlatformPaths, settings: SettingsManager) -> PluginManagerBuilder {
        PluginManagerBuilder {
            paths,
            settings,
            plugins: Vec::new(),
            supervisor_config: SupervisorConfig::default(),
            loader_version: env!("CARGO_PKG_VERSION").to_owned(),
            http_client: None,
            installer_limits: InstallerLimits::default(),
            safe_mode: false,
        }
    }

    fn from_builder(builder: PluginManagerBuilder) -> Result<Self, CoreError> {
        let PluginManagerBuilder {
            paths,
            settings,
            plugins,
            supervisor_config: config,
            loader_version,
            http_client,
            installer_limits,
            safe_mode,
        } = builder;
        let http_client = match http_client {
            Some(client) => client,
            None => CheckedHttpClient::new(OutboundHttpPolicy::production())?,
        };
        let supervisor = PluginSupervisor::new(paths.clone(), config)?;
        // Large enough to absorb a slow WebSocket client's event burst without dropping
        // intermediate inventory transitions; lagged receivers resynchronize via snapshot.
        let (loader_events_tx, _) = broadcast::channel(1024);
        Ok(Self {
            paths,
            settings: Arc::new(Mutex::new(settings)),
            plugins: Mutex::new(plugins),
            supervisor,
            loader_version,
            http_client,
            installer_limits,
            lifecycle_lock: tokio::sync::Mutex::new(()),
            settings_writer: Arc::new(tokio::sync::Mutex::new(())),
            loader_events_tx,
            python_host_missing: Mutex::new(None),
            failure_reasons: Mutex::new(HashMap::new()),
            operations: Arc::new(OperationRegistry::default()),
            inventory_revision: std::sync::atomic::AtomicU64::new(0),
            last_inventory_snapshot: Mutex::new((0, Vec::new())),
            safe_mode,
        })
    }

    /// Registers an in-flight administrative operation for `target`, failing with
    /// [`CoreError::OperationConflict`] if another operation is already running for it.
    pub fn begin_operation(
        &self,
        kind: AdminOperationKind,
        target: impl Into<String>,
    ) -> Result<OperationGuard, CoreError> {
        let target = target.into();
        let id = Uuid::new_v4();
        let mut active = lock_unpoisoned(&self.operations.active);
        if let Some(existing) = active.get(&target) {
            return Err(CoreError::OperationConflict {
                target,
                operation_id: existing.id,
            });
        }
        active.insert(
            target.clone(),
            AdminOperationInfo {
                id,
                kind,
                target: target.clone(),
                started_at: Instant::now(),
            },
        );
        Ok(OperationGuard {
            registry: Arc::clone(&self.operations),
            target,
            id,
        })
    }

    /// Lists currently active administrative operations.
    #[must_use]
    pub fn active_operations(&self) -> Vec<AdminOperationInfo> {
        lock_unpoisoned(&self.operations.active)
            .values()
            .cloned()
            .collect()
    }

    /// Waits up to `timeout` for all active administrative operations to finish.
    pub async fn wait_for_operations(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.operations.idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if lock_unpoisoned(&self.operations.active).is_empty() {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return lock_unpoisoned(&self.operations.active).is_empty();
            }
        }
    }

    /// Returns the resolved [`PlatformPaths`] hierarchy used by this manager.
    #[must_use]
    pub fn paths(&self) -> &PlatformPaths {
        &self.paths
    }

    /// Returns the shared SSRF-guarded [`CheckedHttpClient`] configured on this manager.
    #[must_use]
    pub fn http_client(&self) -> &CheckedHttpClient {
        &self.http_client
    }

    /// Returns the configured installer size and redirect limits.
    #[must_use]
    pub fn installer_limits(&self) -> &InstallerLimits {
        &self.installer_limits
    }

    /// Returns `true` only when `developer.allow_unverified_installs` is explicitly `true` in
    /// `loader.json`.
    #[must_use]
    pub fn allow_unverified_installs(&self) -> bool {
        let guard = lock_unpoisoned(&self.settings);
        matches!(
            guard.get_path("developer.allow_unverified_installs"),
            Some(Value::Bool(true))
        )
    }

    /// Records why the Python worker host cannot run; while set, every backend plugin spawn fails
    /// with that reason instead of retrying.
    pub fn set_python_host_missing(&self, reason: Option<String>) {
        *lock_unpoisoned(&self.python_host_missing) = reason;
    }

    /// Lets `"root"` plugins start from trees a non-root user can modify (logged on each spawn).
    /// Only the daemon's own command line or environment may turn this on: anything the
    /// unprivileged user can write, such as `loader.json`, must never grant root.
    pub fn set_allow_unsafe_root_plugins(&self, allow: bool) {
        self.supervisor.set_allow_unsafe_root_plugins(allow);
    }

    /// Starts workers for all enabled, non-passive plugins in configured order.
    pub async fn start_all(&self) -> Result<(), CoreError> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        if self.safe_mode {
            warn!("safe mode is active; third-party plugins are not started");
            return Ok(());
        }
        let disabled = self.disabled_set();
        let ordered = self.ordered_plugins();
        for plugin in ordered {
            if plugin.passive || disabled.contains(&plugin.manifest.name) {
                continue;
            }
            match self.spawn_checked(&plugin).await {
                Err(err @ CoreError::PluginBlocked { .. }) => {
                    warn!(error = %err, "plugin not started");
                }
                other => other?,
            }
        }
        Ok(())
    }

    /// Invokes a backend RPC method on an enabled, active plugin.
    pub async fn call_plugin_method(
        &self,
        plugin_name: &str,
        method: &str,
        args: Value,
        legacy: bool,
    ) -> Result<Value, CoreError> {
        let plugin = self
            .find_plugin(plugin_name)
            .ok_or_else(|| CoreError::Host(HostError::PluginNotFound(plugin_name.to_owned())))?;

        if self.disabled_set().contains(&plugin.manifest.name) {
            return Err(CoreError::PluginDisabled(plugin.manifest.name));
        }
        if plugin.passive {
            return Err(CoreError::Host(HostError::PassivePlugin(
                plugin.manifest.name,
            )));
        }
        if let Some(reason) = self.failure_reason(&plugin.manifest.name) {
            return Err(CoreError::PluginBlocked {
                name: plugin.manifest.name,
                reason,
            });
        }

        let res = self
            .supervisor
            .call_method(plugin_name, method, args, legacy)
            .await?;
        Ok(res)
    }

    /// Restarts an enabled, active plugin worker cleanly after refreshing its on-disk manifests.
    pub async fn reload_plugin(&self, plugin_name: &str) -> Result<(), CoreError> {
        let _op = self.begin_operation(AdminOperationKind::Reload, plugin_name)?;
        let _lifecycle = self.lifecycle_lock.lock().await;
        if self.safe_mode {
            return Err(CoreError::SafeMode);
        }
        let existing = self
            .find_plugin(plugin_name)
            .ok_or_else(|| CoreError::Host(HostError::PluginNotFound(plugin_name.to_owned())))?;

        if self.disabled_set().contains(&existing.manifest.name) {
            return Err(CoreError::PluginDisabled(existing.manifest.name));
        }

        let plugin_dir = self.paths.plugins_dir().join(&existing.directory);
        if !plugin_dir.is_dir() {
            return Err(CoreError::Host(HostError::PluginNotFound(
                plugin_name.to_owned(),
            )));
        }
        let refreshed = discover_single_plugin(&plugin_dir, existing.directory.clone())?;
        // Workers are keyed by manifest name: refuse a rename onto a name another directory owns
        // (as discovery does), leaving both plugins as they were.
        if let Some(owner) = lock_unpoisoned(&self.plugins).iter().find(|p| {
            p.directory != existing.directory && p.manifest.name == refreshed.manifest.name
        }) {
            return Err(CoreError::DuplicatePluginName {
                name: refreshed.manifest.name,
                directory: owner.directory.clone(),
            });
        }
        let metadata_changed = refreshed != existing;

        if existing.manifest.name != refreshed.manifest.name
            && self
                .supervisor
                .plugin_state(&existing.manifest.name)
                .is_some()
        {
            shutdown_worker_if_present(&self.supervisor, &existing.manifest.name, false).await?;
        }

        if metadata_changed {
            self.replace_plugin_entry(&existing.directory, refreshed.clone());
        }

        let is_disabled = self.disabled_set().contains(&refreshed.manifest.name);
        if refreshed.passive || is_disabled {
            if self
                .supervisor
                .plugin_state(&refreshed.manifest.name)
                .is_some()
            {
                shutdown_worker_if_present(&self.supervisor, &refreshed.manifest.name, false)
                    .await?;
            }
            self.clear_failure_reason(&refreshed.manifest.name);
            if metadata_changed {
                self.emit_plugins_changed();
            }
            if is_disabled {
                return Err(CoreError::PluginDisabled(refreshed.manifest.name));
            }
            return Err(CoreError::Host(HostError::PassivePlugin(
                refreshed.manifest.name,
            )));
        }

        let cleared_failure = match self.preflight_plugin(&refreshed) {
            Ok(cleared) => cleared,
            Err(err) => {
                shutdown_worker_if_present(&self.supervisor, &refreshed.manifest.name, false)
                    .await?;
                self.emit_plugins_changed();
                return Err(err);
            }
        };

        let launch = if metadata_changed
            || self
                .supervisor
                .plugin_state(&refreshed.manifest.name)
                .is_none()
        {
            self.supervisor
                .spawn_plugin(self.spawn_spec_for(&refreshed))
                .await
        } else {
            self.supervisor
                .reload_plugin(&refreshed.manifest.name)
                .await
        };
        if let Err(err) = launch {
            let err = self.launch_error(&refreshed.manifest.name, err);
            self.emit_plugins_changed();
            return Err(err);
        }

        if metadata_changed || cleared_failure {
            self.emit_plugins_changed();
        }
        let _ = self.loader_events_tx.send(LoaderEvent::PluginReloaded {
            plugin: refreshed.manifest.name,
            directory: refreshed.directory,
        });
        Ok(())
    }

    /// Stages and atomically installs (or upgrades) a plugin from a remote or local ZIP archive.
    ///
    /// Download, SHA-256 verification, ZIP extraction, and `remote_binary` staging run before
    /// acquiring the lifecycle lock, leaving any running worker untouched if staging fails.
    #[allow(clippy::needless_pass_by_value)]
    pub async fn install_plugin(
        &self,
        req: InstallPluginRequest,
    ) -> Result<InstallOutcome, CoreError> {
        if self.safe_mode {
            return Err(CoreError::SafeMode);
        }
        let early_op = req
            .expected_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| self.begin_operation(AdminOperationKind::Install, name))
            .transpose()?;
        let allow_unverified = self.allow_unverified_installs();
        let staged = prepare_staged_plugin(
            &self.paths,
            &self.http_client,
            &self.installer_limits,
            &req,
            allow_unverified,
        )
        .await?;
        let _late_op = match &early_op {
            Some(_) => None,
            None => {
                Some(self.begin_operation(AdminOperationKind::Install, &staged.manifest().name)?)
            }
        };

        let _lifecycle = self.lifecycle_lock.lock().await;
        let existing = self.find_plugin(&staged.manifest().name);
        if let Some(error) = privileged_administration_error(
            Self::process_is_root(),
            existing.as_ref().map(|plugin| &plugin.manifest),
            staged.manifest(),
        ) {
            return Err(error);
        }
        let plugins_dir = self.paths.plugins_dir();
        let target_dir_name = match &existing {
            Some(plugin) => plugin.directory.clone(),
            None => self.disambiguate_directory(&plugins_dir, &staged.suggested_directory()),
        };
        let target_path = plugins_dir.join(&target_dir_name);

        let had_running_worker = if let Some(prev) = &existing {
            let was_active = self.supervisor.plugin_state(&prev.manifest.name).is_some();
            if was_active {
                shutdown_worker_if_present(&self.supervisor, &prev.manifest.name, false).await?;
            }
            was_active
        } else {
            false
        };

        let (outcome, pending, discovered) = self
            .commit_and_discover(staged, target_path, existing.as_ref(), had_running_worker)
            .await?;
        self.upsert_plugin_entry(discovered.clone());

        let is_disabled = self.disabled_set().contains(&discovered.manifest.name);
        let spawn_result = if !discovered.passive && !is_disabled {
            // Confirm the new backend before discarding the version it replaced.
            self.spawn_checked_ready(&discovered).await
        } else {
            Ok(())
        };

        match spawn_result {
            Ok(()) => {
                if let Err(err) = run_blocking(move || pending.confirm()).await {
                    // `confirm` rolls the candidate back if it cannot durably record confirmation.
                    // Stop the candidate worker and restore the previous inventory entry instead
                    // of telling the caller the install succeeded.
                    self.restore_after_failed_confirmation(
                        &discovered,
                        existing.as_ref(),
                        had_running_worker,
                    )
                    .await;
                    self.emit_plugins_changed();
                    return Err(err);
                }
                self.emit_plugins_changed();
                Ok(outcome)
            }
            Err(err) => {
                self.restore_replaced_plugin(&discovered, pending, had_running_worker)
                    .await;
                self.emit_plugins_changed();
                Err(err)
            }
        }
    }

    /// Commits a staged plugin and discovers the installed tree, restoring the previous tree if
    /// either step fails after the old worker was stopped.
    async fn commit_and_discover(
        &self,
        staged: StagedPluginInstall,
        target_path: PathBuf,
        existing: Option<&DiscoveredPlugin>,
        had_running_worker: bool,
    ) -> Result<(InstallOutcome, PendingReplacement, DiscoveredPlugin), CoreError> {
        let commit_target = target_path.clone();
        let committed = run_blocking(move || {
            Ok(commit_staged_plugin_keeping_previous(
                staged,
                &commit_target,
            ))
        })
        .await?;
        let (outcome, pending) = match committed {
            Ok(committed) => committed,
            Err(err) => {
                self.restart_after_install_failure(existing, had_running_worker)
                    .await;
                return Err(err);
            }
        };

        let discover_path = target_path;
        let discover_dir = outcome.directory.clone();
        let discovered = match run_blocking(move || {
            discover_single_plugin(&discover_path, discover_dir)
        })
        .await
        {
            Ok(discovered) => discovered,
            Err(err) => {
                // The swap happened but the new tree cannot be discovered. Restore the parked
                // tree and restart the worker this install stopped before returning.
                if let Err(rollback_err) = run_blocking(move || pending.rollback()).await {
                    warn!(error = %rollback_err, "failed to restore a plugin after discovery failed");
                }
                self.restart_after_install_failure(existing, had_running_worker)
                    .await;
                self.emit_plugins_changed();
                return Err(err);
            }
        };
        Ok((outcome, pending, discovered))
    }

    async fn restart_after_install_failure(
        &self,
        existing: Option<&DiscoveredPlugin>,
        had_running_worker: bool,
    ) {
        if had_running_worker
            && let Some(prev) = existing
            && !prev.passive
            && !self.disabled_set().contains(&prev.manifest.name)
        {
            let _ = self.spawn_checked(prev).await;
        }
    }

    /// Restores the tree a failed replacement displaced and restarts its worker.
    async fn restore_replaced_plugin(
        &self,
        failed: &DiscoveredPlugin,
        pending: PendingReplacement,
        had_running_worker: bool,
    ) {
        let _ = shutdown_worker_if_present(&self.supervisor, &failed.manifest.name, false).await;
        let replaced = pending.previous().is_some();
        if let Err(err) = run_blocking(move || pending.rollback()).await {
            warn!(error = %err, "failed to restore the plugin replaced by a failed install");
            return;
        }
        if !replaced {
            self.remove_plugin_entry(&failed.directory);
            return;
        }

        let directory = failed.directory.clone();
        let path = self.paths.plugins_dir().join(&directory);
        let restored = match run_blocking(move || discover_single_plugin(&path, directory)).await {
            Ok(plugin) => plugin,
            Err(err) => {
                warn!(error = %err, "failed to rediscover the restored plugin");
                self.remove_plugin_entry(&failed.directory);
                return;
            }
        };
        self.upsert_plugin_entry(restored.clone());
        if had_running_worker
            && !restored.passive
            && !self.disabled_set().contains(&restored.manifest.name)
            && let Err(err) = self.spawn_checked(&restored).await
        {
            warn!(error = %err, "failed to restart the restored plugin");
        }
    }

    /// Restores the inventory and worker after a candidate could not be durably confirmed.
    async fn restore_after_failed_confirmation(
        &self,
        failed: &DiscoveredPlugin,
        previous: Option<&DiscoveredPlugin>,
        had_running_worker: bool,
    ) {
        let _ = shutdown_worker_if_present(&self.supervisor, &failed.manifest.name, false).await;
        self.remove_plugin_entry(&failed.directory);
        let Some(previous) = previous else {
            return;
        };
        let path = self.paths.plugins_dir().join(&previous.directory);
        let directory = previous.directory.clone();
        match run_blocking(move || discover_single_plugin(&path, directory)).await {
            Ok(restored) => {
                self.upsert_plugin_entry(restored.clone());
                if had_running_worker
                    && !restored.passive
                    && !self.disabled_set().contains(&restored.manifest.name)
                    && let Err(err) = self.spawn_checked(&restored).await
                {
                    warn!(error = %err, "failed to restart a plugin after confirmation failed");
                }
            }
            Err(err) => {
                warn!(error = %err, "failed to rediscover a plugin after confirmation failed");
                self.remove_plugin_entry(&previous.directory);
            }
        }
    }

    /// Stops and removes an installed plugin, optionally deleting its settings and runtime data.
    pub async fn uninstall_plugin(
        &self,
        plugin_name: &str,
        purge_data: bool,
    ) -> Result<(), CoreError> {
        let _op = self.begin_operation(AdminOperationKind::Uninstall, plugin_name)?;
        let _lifecycle = self.lifecycle_lock.lock().await;
        let plugin = self
            .find_plugin(plugin_name)
            .ok_or_else(|| CoreError::Host(HostError::PluginNotFound(plugin_name.to_owned())))?;
        if let Some(error) = privileged_administration_error(
            Self::process_is_root(),
            Some(&plugin.manifest),
            &plugin.manifest,
        ) {
            return Err(error);
        }

        shutdown_worker_if_present(&self.supervisor, &plugin.manifest.name, true).await?;

        let plugins_root = self.paths.plugins_dir();
        let settings_root = self.paths.settings_dir().clone();
        let data_root = self.paths.data_dir().clone();
        let dir_name = plugin.directory.clone();
        crate::blocking::run_blocking(move || {
            crate::installer::remove_plugin_install_state(&plugins_root, &dir_name)?;
            remove_path_if_exists(&plugins_root.join(&dir_name))?;
            if purge_data {
                remove_path_if_exists(&settings_root.join(&dir_name))?;
                remove_path_if_exists(&data_root.join(&dir_name))?;
            }
            Ok(())
        })
        .await?;

        self.remove_plugin_entry(&plugin.directory);
        self.clear_failure_reason(&plugin.manifest.name);
        self.strip_plugin_from_loader_settings(&plugin.manifest.name)
            .await?;
        self.emit_plugins_changed();
        Ok(())
    }

    /// Enables a plugin in `loader.json` and starts its worker when non-passive.
    pub async fn enable_plugin(&self, plugin_name: &str) -> Result<(), CoreError> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        if self.safe_mode {
            return Err(CoreError::SafeMode);
        }
        let plugin = self
            .find_plugin(plugin_name)
            .ok_or_else(|| CoreError::Host(HostError::PluginNotFound(plugin_name.to_owned())))?;

        let plugin_name = plugin.manifest.name.clone();
        self.mutate_disabled_plugins(move |list| {
            let before = list.len();
            list.retain(|entry| entry != &plugin_name);
            list.len() != before
        })
        .await?;

        let needs_spawn = !plugin.passive
            && !matches!(
                self.supervisor.plugin_state(&plugin.manifest.name),
                Some(PluginState::Running | PluginState::Starting)
            );
        let spawn_result = if needs_spawn {
            self.spawn_checked(&plugin).await
        } else {
            Ok(())
        };

        self.emit_plugins_changed();
        spawn_result
    }

    /// Persists a plugin's disabled state in `loader.json` and stops any active worker.
    pub async fn disable_plugin(&self, plugin_name: &str) -> Result<(), CoreError> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        let plugin = self
            .find_plugin(plugin_name)
            .ok_or_else(|| CoreError::Host(HostError::PluginNotFound(plugin_name.to_owned())))?;

        let plugin_name = plugin.manifest.name.clone();
        self.mutate_disabled_plugins(move |list| {
            if list.iter().any(|entry| entry == &plugin_name) {
                false
            } else {
                list.push(plugin_name);
                true
            }
        })
        .await?;

        shutdown_worker_if_present(&self.supervisor, &plugin.manifest.name, false).await?;
        self.clear_failure_reason(&plugin.manifest.name);
        self.emit_plugins_changed();
        Ok(())
    }

    /// Persists `pluginOrder` in `loader.json` and notifies subscribers.
    pub async fn set_plugin_order(&self, order: Vec<String>) -> Result<(), CoreError> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        let encoded = serde_json::to_value(order)?;
        self.persist_settings(move |map| {
            map.insert(PLUGIN_ORDER_KEY.to_owned(), encoded);
            Ok(true)
        })
        .await?;
        self.emit_plugins_changed();
        Ok(())
    }

    /// Reads either the full `loader.json` map (`None`) or a dotted setting key (`Some(key)`).
    #[must_use]
    pub fn get_setting(&self, dotted_key: Option<&str>) -> Value {
        let guard = lock_unpoisoned(&self.settings);
        match dotted_key {
            None => Value::Object(guard.values().clone()),
            Some(key) => guard.get_path(key).unwrap_or(Value::Null),
        }
    }

    /// Atomically updates a dotted setting key in `loader.json`, rejecting lifecycle-managed keys.
    pub async fn set_setting(&self, dotted_key: &str, value: Value) -> Result<(), CoreError> {
        let root_key = dotted_key.split('.').next().unwrap_or("");
        if matches!(
            root_key,
            PLUGIN_ORDER_KEY | DISABLED_PLUGINS_KEY | LEGACY_DISABLED_PLUGINS_KEY
        ) {
            return Err(CoreError::InvalidSetting(format!(
                "setting `{dotted_key}` is managed by loader lifecycle methods; use set_plugin_order / enable_plugin / disable_plugin"
            )));
        }
        let dotted_key = dotted_key.to_owned();
        self.persist_settings(move |map| {
            insert_dotted(map, &dotted_key, value)?;
            Ok(true)
        })
        .await
    }

    /// Lists files inside the path-jailed filepicker roots, on the blocking pool.
    pub async fn list_files(&self, query: FilePickerQuery) -> Result<FilePickerListing, CoreError> {
        let paths = self.paths.clone();
        run_blocking(move || FilePicker::list(&paths, query)).await
    }

    /// Resolves a plugin-scoped static file (`dist/`, `assets/`, `data/`, or `dist/index.js`),
    /// matching `plugin_id` by `manifest.name` first and falling back to `directory`.
    pub fn resolve_plugin_file(
        &self,
        plugin_id: &str,
        scope: PluginFileScope,
        rel_path: &str,
    ) -> Result<PathBuf, CoreError> {
        let (base_root, scope_root, effective_rel) =
            self.plugin_file_scope(plugin_id, scope, rel_path)?;
        let base_jail = SafePath::new(&base_root)?;
        let scope_jail = SafePath::new(&scope_root)?;
        if !scope_jail.root().starts_with(base_jail.root()) {
            return Err(CoreError::Platform(PlatformError::PathEscape {
                candidate: scope_jail.root().to_path_buf(),
                root: base_jail.root().to_path_buf(),
            }));
        }

        resolve_static_file(&scope_root, &effective_rel)
    }

    /// Opens a plugin-scoped file through [`SafePath`] and returns the validated object.
    ///
    /// Unlike [`Self::resolve_plugin_file`], the file is opened while walking the jail, so a
    /// symlink or directory swapped after validation cannot redirect the bytes served.
    pub fn open_plugin_file(
        &self,
        plugin_id: &str,
        scope: PluginFileScope,
        rel_path: &str,
    ) -> Result<zerodeck_platform::OpenedPath, CoreError> {
        let (base_root, scope_root, effective_rel) =
            self.plugin_file_scope(plugin_id, scope, rel_path)?;
        let base_jail = SafePath::new(&base_root)?;
        let scope_jail = SafePath::new(&scope_root)?;
        if !scope_jail.root().starts_with(base_jail.root()) {
            return Err(CoreError::Platform(PlatformError::PathEscape {
                candidate: scope_jail.root().to_path_buf(),
                root: base_jail.root().to_path_buf(),
            }));
        }
        scope_jail.open(&effective_rel).map_err(CoreError::Platform)
    }

    fn plugin_file_scope(
        &self,
        plugin_id: &str,
        scope: PluginFileScope,
        rel_path: &str,
    ) -> Result<(PathBuf, PathBuf, String), CoreError> {
        let plugin = self
            .find_plugin_by_id(plugin_id)
            .ok_or_else(|| CoreError::Host(HostError::PluginNotFound(plugin_id.to_owned())))?;
        if scope != PluginFileScope::Data {
            if self.safe_mode {
                return Err(CoreError::SafeMode);
            }
            if self.disabled_set().contains(&plugin.manifest.name) {
                return Err(CoreError::PluginDisabled(plugin.manifest.name));
            }
        }

        let (base_root, scope_root, effective_rel) = match scope {
            PluginFileScope::Dist => {
                let plugin_root = self.paths.plugins_dir().join(&plugin.directory);
                (plugin_root.clone(), plugin_root.join("dist"), rel_path)
            }
            PluginFileScope::Assets => {
                let plugin_root = self.paths.plugins_dir().join(&plugin.directory);
                (plugin_root.clone(), plugin_root.join("assets"), rel_path)
            }
            PluginFileScope::Data => (
                self.paths.data_dir(),
                self.paths.data_dir().join(&plugin.directory),
                rel_path,
            ),
            PluginFileScope::FrontendBundle => {
                let plugin_root = self.paths.plugins_dir().join(&plugin.directory);
                (plugin_root.clone(), plugin_root.join("dist"), "index.js")
            }
        };
        validate_rel_path_components(&scope_root, effective_rel)?;
        Ok((base_root, scope_root, effective_rel.to_owned()))
    }

    /// Resolves a relative file path inside `root` through [`SafePath`] and ensures it points to a
    /// regular file.
    pub fn resolve_static_file(root: &Path, rel_path: &str) -> Result<PathBuf, CoreError> {
        resolve_static_file(root, rel_path)
    }

    /// Returns plugins ordered by `loader.json`'s `pluginOrder` with unlisted plugins appended
    /// in deterministic directory order.
    #[must_use]
    pub fn list_plugins(&self) -> Vec<PluginSummary> {
        let disabled = self.disabled_set();
        self.ordered_plugins()
            .into_iter()
            .map(|plugin| {
                let is_disabled = disabled.contains(&plugin.manifest.name);
                let loadable = !is_disabled && !self.safe_mode;
                let (state, failure_reason) = match self.failure_reason(&plugin.manifest.name) {
                    Some(reason) => (PluginState::Failed, Some(reason)),
                    None => self
                        .supervisor
                        .plugin_status(&plugin.manifest.name)
                        .unwrap_or((PluginState::Stopped, None)),
                };
                PluginSummary {
                    name: plugin.manifest.name,
                    directory: plugin.directory,
                    version: plugin.package.and_then(|pkg| pkg.version),
                    load_type: plugin.load_type,
                    disabled: is_disabled,
                    loadable,
                    passive: plugin.passive,
                    state,
                    failure_reason,
                    revision: plugin.revision,
                }
            })
            .collect()
    }

    /// Returns the declared `api_version` for a discovered plugin.
    #[must_use]
    pub fn plugin_api_version(&self, plugin_name: &str) -> Option<u32> {
        self.find_plugin(plugin_name)
            .map(|plugin| plugin.manifest.api_version)
    }

    /// Subscribes to asynchronous [`PluginEvent`] broadcasts emitted by all workers.
    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<PluginEvent> {
        self.supervisor.subscribe_events()
    }

    /// Resource samples for running plugin workers, ordered by plugin name.
    #[must_use]
    pub fn worker_resources(&self) -> Vec<(String, zerodeck_plugin_host::WorkerResources)> {
        self.supervisor.plugin_resources()
    }

    /// Subscribes to top-level [`LoaderEvent`] notifications (`PluginsChanged`, `PluginReloaded`,
    /// `FrontendReloaded`).
    #[must_use]
    pub fn subscribe_loader_events(&self) -> broadcast::Receiver<LoaderEvent> {
        self.loader_events_tx.subscribe()
    }

    /// Shuts down all running plugin workers gracefully.
    pub async fn shutdown_all(&self) {
        self.supervisor.shutdown_all().await;
    }

    pub(crate) fn debug_plugins_snapshot(&self) -> Vec<DiscoveredPlugin> {
        if self.safe_mode {
            return Vec::new();
        }
        let disabled = self.disabled_set();
        let guard = lock_unpoisoned(&self.plugins);
        guard
            .iter()
            .filter(|plugin| {
                plugin.manifest.is_debug() && !disabled.contains(&plugin.manifest.name)
            })
            .cloned()
            .collect()
    }

    pub(crate) fn emit_frontend_reloaded(&self, plugin: &str, directory: &str) {
        if self.safe_mode {
            return;
        }
        let _ = self.loader_events_tx.send(LoaderEvent::FrontendReloaded {
            plugin: plugin.to_owned(),
            directory: directory.to_owned(),
        });
    }

    fn emit_plugins_changed(&self) {
        let (revision, summaries) = self.inventory_snapshot_locked();
        let _ = self.loader_events_tx.send(LoaderEvent::PluginsChanged {
            revision,
            summaries,
        });
    }

    /// Captures the current inventory revision and snapshot as a consistent pair.
    ///
    /// The revision is incremented before reading the snapshot so every emitted inventory is
    /// strictly newer than the previous one. Callers that mutate inventory hold `lifecycle_lock`,
    /// which serializes the (increment, snapshot, emit) sequence.
    fn inventory_snapshot_locked(&self) -> (u64, Vec<PluginSummary>) {
        let revision = self
            .inventory_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let summaries = self.list_plugins();
        *lock_unpoisoned(&self.last_inventory_snapshot) = (revision, summaries.clone());
        (revision, summaries)
    }

    /// Returns the current inventory revision and snapshot.
    ///
    /// Used by resync paths to publish a revisioned snapshot that clients can compare
    /// monotonically against the last applied revision.
    #[must_use]
    pub fn inventory_snapshot(&self) -> (u64, Vec<PluginSummary>) {
        let cached = lock_unpoisoned(&self.last_inventory_snapshot).clone();
        if cached.0 != 0 || !cached.1.is_empty() {
            return cached;
        }
        let revision = self
            .inventory_revision
            .load(std::sync::atomic::Ordering::Relaxed);
        (revision, self.list_plugins())
    }

    /// Runs the spawn preflight and, when it passes, starts the plugin's worker.
    async fn spawn_checked(&self, plugin: &DiscoveredPlugin) -> Result<(), CoreError> {
        self.preflight_plugin(plugin)?;
        self.supervisor
            .spawn_plugin(self.spawn_spec_for(plugin))
            .await
            .map_err(|err| self.launch_error(&plugin.manifest.name, err))?;
        Ok(())
    }

    /// Starts a plugin worker and waits until its generation reports ready.
    ///
    /// Used when an install must know whether the new code actually runs before it discards the
    /// version it replaced.
    async fn spawn_checked_ready(&self, plugin: &DiscoveredPlugin) -> Result<(), CoreError> {
        self.preflight_plugin(plugin)?;
        let spec = self.spawn_spec_for(plugin);
        let generation = spec.generation.clone();
        let managed = self
            .supervisor
            .spawn_plugin(spec)
            .await
            .map_err(|err| self.launch_error(&plugin.manifest.name, err))?;
        if plugin.passive {
            return Ok(());
        }
        managed
            .wait_ready(&generation, self.supervisor.startup_timeout())
            .await
            .map_err(|err| self.launch_error(&plugin.manifest.name, err))
    }

    /// Checks the Python host before handing off to the worker launch policy.
    fn preflight_plugin(&self, plugin: &DiscoveredPlugin) -> Result<bool, CoreError> {
        if self.safe_mode {
            return Err(CoreError::SafeMode);
        }
        let name = &plugin.manifest.name;
        // Compiled native backends do not use `zerodeck-py-host`, so a missing Python host must
        // not block them.
        let python_host_missing = if plugin.backend.is_some() {
            None
        } else {
            lock_unpoisoned(&self.python_host_missing).clone()
        };
        match python_host_missing {
            None => Ok(lock_unpoisoned(&self.failure_reasons)
                .remove(name)
                .is_some()),
            Some(reason) => Err(self.record_blocked_plugin(name, reason)),
        }
    }

    fn launch_error(&self, name: &str, err: HostError) -> CoreError {
        match err {
            HostError::UnsafeRootPlugin(violation) => {
                self.record_blocked_plugin(name, violation.to_string())
            }
            other => other.into(),
        }
    }

    fn record_blocked_plugin(&self, name: &str, reason: String) -> CoreError {
        let name = name.to_owned();
        lock_unpoisoned(&self.failure_reasons).insert(name.clone(), reason.clone());
        CoreError::PluginBlocked { name, reason }
    }

    fn failure_reason(&self, plugin_name: &str) -> Option<String> {
        lock_unpoisoned(&self.failure_reasons)
            .get(plugin_name)
            .cloned()
    }

    fn clear_failure_reason(&self, plugin_name: &str) {
        lock_unpoisoned(&self.failure_reasons).remove(plugin_name);
    }

    fn process_is_root() -> bool {
        #[cfg(unix)]
        {
            zerodeck_platform::current_process_identity().euid == 0
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    fn spawn_spec_for(&self, plugin: &DiscoveredPlugin) -> PluginSpawnSpec {
        PluginSpawnSpec {
            generation: uuid::Uuid::new_v4().to_string(),
            directory: plugin.directory.clone(),
            manifest: plugin.manifest.clone(),
            version: plugin.package.as_ref().and_then(|pkg| pkg.version.clone()),
            host_user: self.supervisor.host_username().to_owned(),
            host_user_home: self.supervisor.host_home_dir().to_path_buf(),
            loader_version: self.loader_version.clone(),
            entrypoint: self
                .paths
                .plugins_dir()
                .join(&plugin.directory)
                .join("main.py"),
            backend: plugin.backend.clone(),
        }
    }

    fn find_plugin(&self, plugin_name: &str) -> Option<DiscoveredPlugin> {
        let guard = lock_unpoisoned(&self.plugins);
        guard
            .iter()
            .find(|plugin| plugin.manifest.name == plugin_name)
            .cloned()
    }

    fn find_plugin_by_id(&self, plugin_id: &str) -> Option<DiscoveredPlugin> {
        let guard = lock_unpoisoned(&self.plugins);
        guard
            .iter()
            .find(|plugin| plugin.manifest.name == plugin_id)
            .or_else(|| guard.iter().find(|plugin| plugin.directory == plugin_id))
            .cloned()
    }

    fn upsert_plugin_entry(&self, plugin: DiscoveredPlugin) {
        let mut guard = lock_unpoisoned(&self.plugins);
        if let Some(slot) = guard
            .iter_mut()
            .find(|p| p.directory == plugin.directory || p.manifest.name == plugin.manifest.name)
        {
            *slot = plugin;
        } else {
            guard.push(plugin);
        }
        guard.sort_by(|a, b| a.directory.cmp(&b.directory));
    }

    fn replace_plugin_entry(&self, directory: &str, plugin: DiscoveredPlugin) {
        let mut guard = lock_unpoisoned(&self.plugins);
        if let Some(slot) = guard.iter_mut().find(|p| p.directory == directory) {
            *slot = plugin;
        } else {
            guard.push(plugin);
        }
        guard.sort_by(|a, b| a.directory.cmp(&b.directory));
    }

    fn remove_plugin_entry(&self, directory: &str) {
        let mut guard = lock_unpoisoned(&self.plugins);
        guard.retain(|p| p.directory != directory);
    }

    fn disambiguate_directory(&self, plugins_dir: &Path, base: &str) -> String {
        let known_dirs: HashSet<String> = {
            let guard = lock_unpoisoned(&self.plugins);
            guard.iter().map(|p| p.directory.clone()).collect()
        };
        let is_occupied = |candidate: &str| -> bool {
            known_dirs.contains(candidate)
                || fs::symlink_metadata(plugins_dir.join(candidate)).is_ok()
        };

        if !is_occupied(base) {
            return base.to_owned();
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{base}-{suffix}");
            if !is_occupied(&candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Applies `mutate` to a copy of the settings, writes it on the blocking pool, then makes it
    /// current. Writes are ordered by `settings_writer`; readers keep seeing the previous values
    /// until the write succeeds and never wait on `fsync`.
    ///
    /// The admitted write runs in its own task that owns `settings_writer` and applies the result
    /// to memory only after the disk write succeeds. Dropping the caller future (for example when
    /// a client deadline expires) cannot leave disk and memory divergent: the owner task keeps the
    /// serialization lock and finishes or reports the failure.
    async fn persist_settings<F>(&self, mutate: F) -> Result<(), CoreError>
    where
        F: FnOnce(&mut Map<String, Value>) -> Result<bool, CoreError> + Send + 'static,
    {
        let settings = Arc::clone(&self.settings);
        let settings_writer = Arc::clone(&self.settings_writer);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let result = async {
                let _writer = settings_writer.lock().await;
                let pending = lock_unpoisoned(&settings).prepare_update(mutate)?;
                let Some(pending) = pending else {
                    return Ok(());
                };
                let pending = run_blocking(move || {
                    pending.write()?;
                    Ok(pending)
                })
                .await?;
                lock_unpoisoned(&settings).apply(pending);
                Ok(())
            }
            .await;
            let _ = result_tx.send(result);
        });
        result_rx.await.unwrap_or_else(|_| {
            Err(CoreError::Io {
                path: PathBuf::from("loader.json"),
                source: std::io::Error::other("settings writer task failed"),
            })
        })
    }

    async fn mutate_disabled_plugins<F>(&self, update: F) -> Result<(), CoreError>
    where
        F: FnOnce(&mut Vec<String>) -> bool + Send + 'static,
    {
        self.persist_settings(move |map| {
            let mut list = read_disabled_list(map);
            let list_changed = update(&mut list);
            let had_legacy = map.remove(LEGACY_DISABLED_PLUGINS_KEY).is_some();
            if !list_changed && !had_legacy {
                return Ok(false);
            }
            let encoded = serde_json::to_value(list)?;
            map.insert(DISABLED_PLUGINS_KEY.to_owned(), encoded);
            Ok(true)
        })
        .await
    }

    async fn strip_plugin_from_loader_settings(
        &self,
        manifest_name: &str,
    ) -> Result<(), CoreError> {
        let manifest_name = manifest_name.to_owned();
        self.persist_settings(move |map| {
            let mut changed = false;
            changed |= strip_name_from_array_key(map, PLUGIN_ORDER_KEY, &manifest_name);
            changed |= strip_name_from_array_key(map, DISABLED_PLUGINS_KEY, &manifest_name);
            changed |= strip_name_from_array_key(map, LEGACY_DISABLED_PLUGINS_KEY, &manifest_name);
            Ok(changed)
        })
        .await
    }

    fn disabled_set(&self) -> HashSet<String> {
        let guard = lock_unpoisoned(&self.settings);
        let list = guard
            .get::<Vec<String>>(DISABLED_PLUGINS_KEY)
            .or_else(|| guard.get::<Vec<String>>(LEGACY_DISABLED_PLUGINS_KEY))
            .unwrap_or_default();
        list.into_iter().collect()
    }

    fn ordered_plugins(&self) -> Vec<DiscoveredPlugin> {
        let order = {
            let guard = lock_unpoisoned(&self.settings);
            guard
                .get::<Vec<String>>(PLUGIN_ORDER_KEY)
                .unwrap_or_default()
        };
        let plugins = lock_unpoisoned(&self.plugins).clone();

        if order.is_empty() {
            return plugins;
        }

        let mut by_name: HashMap<String, DiscoveredPlugin> = plugins
            .into_iter()
            .map(|p| (p.manifest.name.clone(), p))
            .collect();
        let mut sorted = Vec::with_capacity(by_name.len());

        for name in order {
            if let Some(plugin) = by_name.remove(&name) {
                sorted.push(plugin);
            }
        }

        let mut remaining: Vec<DiscoveredPlugin> = by_name.into_values().collect();
        remaining.sort_by(|a, b| a.directory.cmp(&b.directory));
        sorted.extend(remaining);
        sorted
    }
}

/// Resolves a relative file path inside `root` through [`SafePath`] and verifies it refers to a
/// regular file.
pub fn resolve_static_file(root: &Path, rel_path: &str) -> Result<PathBuf, CoreError> {
    validate_rel_path_components(root, rel_path)?;
    let jail = SafePath::new(root)?;
    if rel_path.is_empty() {
        return Err(CoreError::Io {
            path: jail.root().to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "requested static path is empty",
            ),
        });
    }

    let canonical = jail.resolve(rel_path)?;
    let meta = fs::metadata(&canonical).map_err(|source| CoreError::Io {
        path: canonical.clone(),
        source,
    })?;
    if !meta.is_file() {
        return Err(CoreError::Io {
            path: canonical,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "requested static path is not a regular file",
            ),
        });
    }
    Ok(canonical)
}

fn validate_rel_path_components(root: &Path, rel_path: &str) -> Result<(), CoreError> {
    if rel_path.contains('\0') || rel_path.contains('\\') {
        return Err(CoreError::Platform(PlatformError::PathEscape {
            candidate: PathBuf::from(rel_path),
            root: root.to_path_buf(),
        }));
    }
    for component in Path::new(rel_path).components() {
        if matches!(
            component,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir
        ) {
            return Err(CoreError::Platform(PlatformError::PathEscape {
                candidate: PathBuf::from(rel_path),
                root: root.to_path_buf(),
            }));
        }
    }
    Ok(())
}

async fn shutdown_worker_if_present(
    supervisor: &PluginSupervisor,
    plugin_name: &str,
    uninstall: bool,
) -> Result<(), CoreError> {
    match supervisor.shutdown_plugin(plugin_name, uninstall).await {
        Ok(()) | Err(HostError::PluginNotFound(_)) => Ok(()),
        Err(err) => Err(CoreError::Host(err)),
    }
}

fn remove_path_if_exists(path: &Path) -> Result<(), CoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => fs::remove_dir_all(path)
            .map_err(|source| CoreError::Io {
                path: path.to_path_buf(),
                source,
            }),
        Ok(_) => fs::remove_file(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn read_disabled_list(map: &Map<String, Value>) -> Vec<String> {
    let raw = map
        .get(DISABLED_PLUGINS_KEY)
        .or_else(|| map.get(LEGACY_DISABLED_PLUGINS_KEY));
    let Some(Value::Array(items)) = raw else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut list = Vec::with_capacity(items.len());
    for item in items {
        if let Some(name) = item.as_str()
            && seen.insert(name.to_owned())
        {
            list.push(name.to_owned());
        }
    }
    list
}

fn strip_name_from_array_key(map: &mut Map<String, Value>, key: &str, name: &str) -> bool {
    let Some(Value::Array(items)) = map.get_mut(key) else {
        return false;
    };
    let before = items.len();
    items.retain(|entry| entry.as_str() != Some(name));
    items.len() != before
}

/// Refuses privileged code changes through the authenticated interface when the daemon is root.
///
/// A `"root"` plugin is installed, replaced and removed only by the offline administrative command,
/// so a caller that already passed the CSRF/auth checks still cannot escalate plugin code.
fn privileged_administration_error(
    daemon_is_root: bool,
    existing: Option<&PluginManifest>,
    incoming: &PluginManifest,
) -> Option<CoreError> {
    if !daemon_is_root {
        return None;
    }
    let incoming_root = PrivilegeTarget::for_manifest(incoming) == PrivilegeTarget::Root;
    let existing_root = existing
        .is_some_and(|manifest| PrivilegeTarget::for_manifest(manifest) == PrivilegeTarget::Root);
    (incoming_root || existing_root).then(|| CoreError::PluginAdministrationRequired {
        name: incoming.name.clone(),
    })
}

#[cfg(test)]
mod administration_tests {
    use super::{CoreError, privileged_administration_error};
    use zerodeck_protocol::PluginManifest;

    fn manifest(name: &str, root: bool) -> PluginManifest {
        PluginManifest {
            name: name.to_owned(),
            author: "test".to_owned(),
            flags: if root {
                vec!["root".to_owned()]
            } else {
                Vec::new()
            },
            api_version: 1,
            backend: None,
        }
    }

    #[test]
    fn a_non_root_daemon_keeps_the_normal_install_flow() {
        assert!(privileged_administration_error(false, None, &manifest("P", true)).is_none());
    }

    #[test]
    fn a_root_daemon_refuses_to_install_root_code_through_the_ui() {
        let error = privileged_administration_error(true, None, &manifest("P", true))
            .expect("root install must be refused");
        assert!(matches!(
            error,
            CoreError::PluginAdministrationRequired { ref name } if name == "P"
        ));
    }

    #[test]
    fn a_root_daemon_refuses_to_replace_an_adopted_root_plugin() {
        let existing = manifest("P", true);
        assert!(
            privileged_administration_error(true, Some(&existing), &manifest("P", false)).is_some()
        );
    }

    #[test]
    fn regular_plugins_stay_installable_by_a_root_daemon() {
        assert!(privileged_administration_error(true, None, &manifest("P", false)).is_none());
    }
}
