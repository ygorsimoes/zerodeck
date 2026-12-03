//! Managed removal of a `ZeroDeck` installation.
//!
//! The command never edits `/home/deck/homebrew`, Decky's files or Steam's configuration. It stops
//! the managed units, removes only packaged systemd/config artifacts, and moves the update root to a
//! retained path. Every step is idempotent and a sidecar intent survives an interruption, so a rerun
//! finishes the same plan instead of guessing.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{
    ApplyRequestStore, GenerationStore, StateStore, UpdateError, acquire_maintenance_exclusive,
};

/// Units installed by the managed bootstrap. `zerodeck-check.service` is the timer's oneshot.
pub const MANAGED_UNITS: &[&str] = &[
    "zerodeck.service",
    "zerodeck-apply.service",
    "zerodeck-recovery.service",
    "zerodeck-check.service",
    "zerodeck-check.timer",
];

/// Inputs for one uninstall plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallOptions {
    pub root: PathBuf,
    pub retain: Option<PathBuf>,
    pub systemd_dir: PathBuf,
    pub config_dir: PathBuf,
    pub keep_list: PathBuf,
    pub homebrew: PathBuf,
    pub systemctl: PathBuf,
}

/// Validated, side-effect-free removal plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallPlan {
    pub root: PathBuf,
    pub retain: Option<PathBuf>,
    pub sidecar: PathBuf,
    pub systemd_dir: PathBuf,
    pub config_dir: PathBuf,
    pub keep_list: PathBuf,
    pub homebrew: PathBuf,
    pub systemctl: PathBuf,
    pub units: Vec<PathBuf>,
}

/// Result of executing a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallOutcome {
    pub retained: Option<PathBuf>,
    pub removed_units: usize,
    pub config_removed: bool,
}

/// Injectable systemd runner so the filesystem plan is testable without root or a unit manager.
pub trait CommandRunner {
    fn run(&self, program: &Path, args: &[&str]) -> Result<(), UpdateError>;

    /// Returns whether `unit` is active; an unknown or failed unit is not active.
    fn is_active(&self, program: &Path, unit: &str) -> Result<bool, UpdateError>;
}

/// Runs `systemctl` on the host.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, program: &Path, args: &[&str]) -> Result<(), UpdateError> {
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|source| UpdateError::Io {
                path: program.to_path_buf(),
                source,
            })?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(UpdateError::UninstallRefused(format!(
            "`{} {}` failed: {}",
            program.display(),
            args.join(" "),
            if stderr.is_empty() {
                output.status.to_string()
            } else {
                stderr
            }
        )))
    }

    fn is_active(&self, program: &Path, unit: &str) -> Result<bool, UpdateError> {
        let output = Command::new(program)
            .args(["is-active", "--quiet", unit])
            .output()
            .map_err(|source| UpdateError::Io {
                path: program.to_path_buf(),
                source,
            })?;
        Ok(output.status.success())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UninstallIntent {
    schema: u32,
    root: PathBuf,
    retain: Option<PathBuf>,
    created_at: u64,
}

/// Builds the validated plan, or `None` when nothing managed remains.
///
/// A pending activation or an unconsumed apply request blocks removal: finishing or discarding it
/// first keeps the generation store consistent.
pub fn plan_uninstall(options: &UninstallOptions) -> Result<Option<UninstallPlan>, UpdateError> {
    if options.root.is_symlink() {
        return Err(UpdateError::UninstallRefused(format!(
            "the update root must not be a symlink: {}",
            options.root.display()
        )));
    }
    let root_exists = options.root.is_dir();
    let homebrew =
        fs::canonicalize(&options.homebrew).unwrap_or_else(|_| absolute(&options.homebrew));
    if root_exists {
        let root = fs::canonicalize(&options.root).map_err(|source| UpdateError::Io {
            path: options.root.clone(),
            source,
        })?;
        if root == homebrew || root.starts_with(&homebrew) || homebrew.starts_with(&root) {
            return Err(UpdateError::UninstallRefused(format!(
                "the update root {} and the plugin home {} overlap; refusing to remove either",
                root.display(),
                homebrew.display()
            )));
        }
        let state = StateStore::new(root.join("state/update.json"));
        let persisted = state.read()?;
        if persisted.pending.is_some() {
            return Err(UpdateError::UninstallRefused(
                "a managed activation is pending; run `recover` before uninstalling".to_owned(),
            ));
        }
        if ApplyRequestStore::for_state(&state)
            .read_optional()?
            .is_some()
        {
            return Err(UpdateError::UninstallRefused(
                "an apply request is pending; finish it or run `recover --discard-request` first"
                    .to_owned(),
            ));
        }
    }

    let units: Vec<PathBuf> = MANAGED_UNITS
        .iter()
        .map(|unit| options.systemd_dir.join(unit))
        .collect();
    let has_units = units.iter().any(|unit| unit.exists());
    let has_config = options.config_dir.exists() || options.keep_list.exists();
    if !root_exists && !has_units && !has_config {
        return Ok(None);
    }

    let sidecar = sidecar_path(&options.root);
    let retain = if root_exists {
        Some(resolve_retain(options, &sidecar)?)
    } else {
        read_intent(&sidecar)?.and_then(|intent| intent.retain)
    };
    Ok(Some(UninstallPlan {
        root: options.root.clone(),
        retain,
        sidecar,
        systemd_dir: options.systemd_dir.clone(),
        config_dir: options.config_dir.clone(),
        keep_list: options.keep_list.clone(),
        homebrew,
        systemctl: options.systemctl.clone(),
        units,
    }))
}

fn resolve_retain(options: &UninstallOptions, sidecar: &Path) -> Result<PathBuf, UpdateError> {
    if let Some(retain) = &options.retain {
        let retain = absolute(retain);
        let homebrew =
            fs::canonicalize(&options.homebrew).unwrap_or_else(|_| absolute(&options.homebrew));
        if retain.starts_with(&homebrew) {
            return Err(UpdateError::UninstallRefused(format!(
                "the retained path {} is inside the plugin home {}",
                retain.display(),
                options.homebrew.display()
            )));
        }
        if retain.exists() {
            return Err(UpdateError::UninstallRefused(format!(
                "the retained path already exists: {}",
                retain.display()
            )));
        }
        return Ok(retain);
    }
    if let Some(intent) = read_intent(sidecar)?
        && let Some(retain) = intent.retain
    {
        if retain.exists() && options.root.is_dir() {
            return Err(UpdateError::UninstallRefused(format!(
                "the retained path from the previous attempt already exists: {}",
                retain.display()
            )));
        }
        return Ok(retain);
    }
    let base = options.root.display().to_string();
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut candidate = PathBuf::from(format!("{base}.removed-{timestamp}"));
    let mut suffix = 1;
    while candidate.exists() {
        candidate = PathBuf::from(format!("{base}.removed-{timestamp}-{suffix}"));
        suffix += 1;
    }
    Ok(candidate)
}

fn sidecar_path(root: &Path) -> PathBuf {
    let name = root
        .file_name()
        .map_or_else(|| "zerodeck".into(), std::ffi::OsStr::to_os_string);
    root.with_file_name(format!(".{}.uninstall.json", name.to_string_lossy()))
}

fn read_intent(sidecar: &Path) -> Result<Option<UninstallIntent>, UpdateError> {
    let contents = match fs::read(sidecar) {
        Ok(contents) => contents,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(UpdateError::Io {
                path: sidecar.to_path_buf(),
                source,
            });
        }
    };
    let intent: UninstallIntent = serde_json::from_slice(&contents).map_err(|error| {
        UpdateError::UninstallRefused(format!(
            "the uninstall intent at {} is unreadable: {error}",
            sidecar.display()
        ))
    })?;
    if intent.schema != 1 {
        return Err(UpdateError::UninstallRefused(format!(
            "unsupported uninstall intent schema {}",
            intent.schema
        )));
    }
    Ok(Some(intent))
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    }
}

/// Executes the plan. Safe to rerun after an interruption; every removal tolerates an absent path.
pub fn execute_uninstall(
    plan: &UninstallPlan,
    runner: &dyn CommandRunner,
) -> Result<UninstallOutcome, UpdateError> {
    execute_uninstall_with(plan, runner, Duration::from_secs(240))
}

fn execute_uninstall_with(
    plan: &UninstallPlan,
    runner: &dyn CommandRunner,
    apply_wait: Duration,
) -> Result<UninstallOutcome, UpdateError> {
    write_intent(plan)?;
    // Let an activation that is already running finish before the units disappear. Killing it
    // would leave exactly the recovery transaction this command is trying to avoid.
    let deadline = Instant::now() + apply_wait;
    while runner.is_active(&plan.systemctl, "zerodeck-apply.service")? {
        if Instant::now() >= deadline {
            return Err(UpdateError::UninstallRefused(
                "an activation is still running; wait for it to finish and rerun uninstall"
                    .to_owned(),
            ));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    // Stop new work first. A missing unit or a stopped timer is not an error.
    let _ = runner.run(&plan.systemctl, &["stop", "zerodeck-check.timer"]);
    let _ = runner.run(
        &plan.systemctl,
        &[
            "disable",
            "--now",
            "zerodeck.service",
            "zerodeck-recovery.service",
        ],
    );

    let mut removed_units = 0;
    for unit in &plan.units {
        if remove_file(unit)? {
            removed_units += 1;
        }
    }
    remove_file(&plan.keep_list)?;
    let config_removed = remove_tree(&plan.config_dir)?;
    // A daemon-reload failure must not leave the units half-removed without telling the operator.
    runner.run(&plan.systemctl, &["daemon-reload"])?;

    let retained = if let Some(retain) = &plan.retain {
        if plan.root.exists() {
            if let Some(parent) = retain.parent() {
                fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
                sync_dir(parent);
            }
            fs::rename(&plan.root, retain).map_err(|source| UpdateError::Io {
                path: plan.root.clone(),
                source,
            })?;
            if let Some(parent) = retain.parent() {
                sync_dir(parent);
            }
        }
        Some(retain.clone())
    } else {
        None
    };
    remove_file(&plan.sidecar)?;
    Ok(UninstallOutcome {
        retained,
        removed_units,
        config_removed,
    })
}

fn write_intent(plan: &UninstallPlan) -> Result<(), UpdateError> {
    if let Some(parent) = plan.sidecar.parent() {
        fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let intent = UninstallIntent {
        schema: 1,
        root: plan.root.clone(),
        retain: plan.retain.clone(),
        created_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    let bytes = serde_json::to_vec_pretty(&intent)?;
    zerodeck_platform::atomic_write(&plan.sidecar, &bytes)?;
    Ok(())
}

fn remove_file(path: &Path) -> Result<bool, UpdateError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                return Err(UpdateError::UninstallRefused(format!(
                    "refusing to remove a directory at {}",
                    path.display()
                )));
            }
            fs::remove_file(path).map_err(|source| UpdateError::Io {
                path: path.to_path_buf(),
                source,
            })?;
            Ok(true)
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(UpdateError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn remove_tree(path: &Path) -> Result<bool, UpdateError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(UpdateError::UninstallRefused(format!(
                    "refusing to recursively remove a non-directory at {}",
                    path.display()
                )));
            }
            fs::remove_dir_all(path).map_err(|source| UpdateError::Io {
                path: path.to_path_buf(),
                source,
            })?;
            Ok(true)
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(UpdateError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn sync_dir(path: &Path) {
    // Best effort: directory fsync is not available on every supported test host.
    if let Ok(handle) = fs::File::open(path) {
        let _ = handle.sync_all();
    }
}

/// Holds the maintenance lock for the whole removal so an update cannot start midway.
pub fn lock_for_uninstall(
    root: &Path,
) -> Result<Option<zerodeck_platform::MaintenanceLock>, UpdateError> {
    if !root.is_dir() {
        return Ok(None);
    }
    let store = GenerationStore::open_existing(root)?;
    Ok(Some(acquire_maintenance_exclusive(&store)?))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};

    use uuid::Uuid;

    use super::{
        CommandRunner, SystemCommandRunner, UninstallOptions, execute_uninstall, plan_uninstall,
    };
    use crate::{ApplyRequest, ApplyRequestStore, GenerationId, StateStore, UpdateError};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("zerodeck-uninstall-{label}-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Default)]
    struct RecordingRunner {
        calls: RefCell<Vec<String>>,
    }

    impl CommandRunner for RecordingRunner {
        fn run(&self, program: &Path, args: &[&str]) -> Result<(), UpdateError> {
            self.calls
                .borrow_mut()
                .push(format!("{} {}", program.display(), args.join(" ")));
            Ok(())
        }

        fn is_active(&self, _program: &Path, _unit: &str) -> Result<bool, UpdateError> {
            Ok(false)
        }
    }

    struct AlwaysActiveRunner;

    impl CommandRunner for AlwaysActiveRunner {
        fn run(&self, _program: &Path, _args: &[&str]) -> Result<(), UpdateError> {
            Ok(())
        }

        fn is_active(&self, _program: &Path, _unit: &str) -> Result<bool, UpdateError> {
            Ok(true)
        }
    }

    fn options(base: &Path, root: &Path, homebrew: &Path) -> UninstallOptions {
        UninstallOptions {
            root: root.to_path_buf(),
            retain: None,
            systemd_dir: base.join("systemd"),
            config_dir: base.join("config"),
            keep_list: base.join("keep-list.conf"),
            homebrew: homebrew.to_path_buf(),
            systemctl: PathBuf::from("/bin/fake-systemctl"),
        }
    }

    fn managed_fixture(label: &str) -> (TempDir, UninstallOptions, PathBuf, PathBuf) {
        let dir = TempDir::new(label);
        let root = dir.0.join("root");
        let homebrew = dir.0.join("homebrew");
        fs::create_dir_all(&root).expect("root");
        fs::create_dir_all(&homebrew).expect("homebrew");
        fs::create_dir_all(dir.0.join("systemd")).expect("systemd");
        fs::create_dir_all(dir.0.join("config")).expect("config");
        for unit in super::MANAGED_UNITS {
            fs::write(dir.0.join("systemd").join(unit), "").expect("unit");
        }
        fs::write(dir.0.join("config/trusted-root.json"), "{}").expect("config file");
        fs::write(dir.0.join("keep-list.conf"), "").expect("keep list");
        fs::write(homebrew.join("plugin.py"), "print('keep')\n").expect("homebrew file");
        let options = options(&dir.0, &root, &homebrew);
        (dir, options, root, homebrew)
    }

    #[test]
    fn refuses_an_update_root_that_overlaps_the_plugin_home() {
        let dir = TempDir::new("overlap");
        let root = dir.0.join("root");
        let homebrew = root.join("homebrew");
        fs::create_dir_all(&homebrew).expect("homebrew");
        let error = plan_uninstall(&options(&dir.0, &root, &homebrew))
            .expect_err("overlap must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn refuses_while_an_activation_is_still_running() {
        let (_dir, options, _root, _homebrew) = managed_fixture("active-apply");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        let error =
            super::execute_uninstall_with(&plan, &AlwaysActiveRunner, std::time::Duration::ZERO)
                .expect_err("an active apply must block uninstall");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
        assert!(plan.sidecar.exists(), "the intent must be resumable");
    }

    #[test]
    fn refuses_a_pending_apply_request() {
        let dir = TempDir::new("pending");
        let root = dir.0.join("root");
        fs::create_dir_all(root.join("state")).expect("state");
        let state = StateStore::new(root.join("state/update.json"));
        let requests = ApplyRequestStore::for_state(&state);
        let target = GenerationId::new("a".repeat(64)).expect("id");
        requests
            .enqueue(&ApplyRequest::rollback(target, None))
            .expect("enqueue");
        let error = plan_uninstall(&options(&dir.0, &root, &dir.0.join("homebrew")))
            .expect_err("pending request must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn executes_only_managed_artifacts_and_keeps_homebrew() {
        let (_dir, options, root, homebrew) = managed_fixture("execute");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        let retain = plan.retain.clone().expect("retain path");
        let runner = RecordingRunner::default();
        let outcome = execute_uninstall(&plan, &runner).expect("execute");

        assert!(!root.exists());
        assert!(retain.is_dir());
        assert!(outcome.config_removed);
        assert_eq!(outcome.removed_units, super::MANAGED_UNITS.len());
        for unit in &plan.units {
            assert!(!unit.exists(), "unit remains: {}", unit.display());
        }
        assert!(!plan.config_dir.exists());
        assert!(!plan.keep_list.exists());
        assert!(!plan.sidecar.exists());
        assert!(homebrew.join("plugin.py").is_file());
        let calls = runner.calls.borrow().join("\n");
        assert!(calls.contains("stop zerodeck-check.timer"));
        assert!(calls.contains("disable --now zerodeck.service zerodeck-recovery.service"));
        assert!(calls.contains("daemon-reload"));
    }

    #[test]
    fn resumes_after_the_update_root_was_already_moved() {
        let (_dir, options, root, _homebrew) = managed_fixture("resume-moved");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        let retain = plan.retain.clone().expect("retain path");
        let intent = serde_json::json!({
            "schema": 1,
            "root": root,
            "retain": retain,
            "created_at": 0,
        });
        fs::write(&plan.sidecar, intent.to_string()).expect("intent");
        fs::rename(&root, &retain).expect("move root");
        let resumed = plan_uninstall(&options)
            .expect("resume plan")
            .expect("resume installation");
        assert_eq!(resumed.retain, Some(retain));
        execute_uninstall(&resumed, &RecordingRunner::default()).expect("resume execute");
        assert!(!resumed.sidecar.exists());
    }

    #[test]
    fn a_rerun_after_an_interruption_finishes_the_same_plan() {
        let (_dir, options, _root, _homebrew) = managed_fixture("rerun");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        let runner = RecordingRunner::default();
        execute_uninstall(&plan, &runner).expect("first run");
        execute_uninstall(&plan, &runner).expect("second run");
    }

    #[test]
    fn nothing_to_remove_is_a_no_op() {
        let dir = TempDir::new("empty");
        let plan = plan_uninstall(&options(
            &dir.0,
            &dir.0.join("root"),
            &dir.0.join("homebrew"),
        ))
        .expect("plan");
        assert!(plan.is_none());
    }

    #[test]
    fn refuses_a_symlinked_update_root() {
        let dir = TempDir::new("symlink");
        let target = dir.0.join("target");
        let root = dir.0.join("root");
        fs::create_dir_all(&target).expect("target");
        std::os::unix::fs::symlink(&target, &root).expect("symlink");
        let error = plan_uninstall(&options(&dir.0, &root, &dir.0.join("homebrew")))
            .expect_err("symlink must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn refuses_a_retained_path_that_already_exists() {
        let (_dir, mut options, _root, _homebrew) = managed_fixture("retain-exists");
        options.retain = Some(options.root.with_extension("retained"));
        fs::create_dir_all(options.retain.as_ref().expect("retain")).expect("retained dir");
        let error = plan_uninstall(&options).expect_err("existing retain must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn system_runner_reports_a_missing_executable() {
        let error = SystemCommandRunner
            .run(
                Path::new("/nonexistent/zerodeck-systemctl"),
                &["daemon-reload"],
            )
            .expect_err("missing executable");
        assert!(matches!(error, UpdateError::Io { .. }));
    }
}
