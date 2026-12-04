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
    pub user_home: PathBuf,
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
    pub user_home: PathBuf,
    pub systemctl: PathBuf,
    pub units: Vec<PathBuf>,
    pub dropin_dirs: Vec<PathBuf>,
    pub desktop_entries: Vec<PathBuf>,
    /// `~/.local/bin/zerodeck` when it still resolves to this installation's controller.
    ///
    /// The reminder is a convenience link, never a trust anchor: a user-created file or a link to
    /// something else is preserved.
    pub user_command: Option<PathBuf>,
    /// `~/.profile` when it still holds the marked PATH block written by the installer.
    pub path_snippet: Option<PathBuf>,
}

/// Result of executing a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallOutcome {
    pub retained: Option<PathBuf>,
    pub removed_units: usize,
    pub config_removed: bool,
    pub removed_path_snippet: bool,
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
#[allow(
    clippy::too_many_lines,
    reason = "the refusal checks are intentionally explicit"
)]
pub fn plan_uninstall(options: &UninstallOptions) -> Result<Option<UninstallPlan>, UpdateError> {
    if options.root.is_symlink() {
        return Err(UpdateError::UninstallRefused(format!(
            "the update root must not be a symlink: {}",
            options.root.display()
        )));
    }
    let root_exists = options.root.is_dir();
    let homebrew = canonical_or_absolute(&options.homebrew);
    let config_dir = canonical_or_absolute(&options.config_dir);
    let keep_list = canonical_or_absolute(&options.keep_list);
    let systemd_dir = canonical_or_absolute(&options.systemd_dir);
    let user_home = canonical_or_absolute(&options.user_home);
    let root = if root_exists {
        Some(
            fs::canonicalize(&options.root).map_err(|source| UpdateError::Io {
                path: options.root.clone(),
                source,
            })?,
        )
    } else {
        None
    };

    if let Some(root) = &root {
        if overlaps(root, &homebrew) {
            return Err(UpdateError::UninstallRefused(format!(
                "the update root {} and the plugin home {} overlap; refusing to remove either",
                root.display(),
                homebrew.display()
            )));
        }
        let managed = root.join("current").is_file()
            || root.join("state/update.json").is_file()
            || root.join("generations").is_dir();
        if !managed {
            return Err(UpdateError::UninstallRefused(format!(
                "{} is not a managed ZeroDeck update root; refusing to rename it",
                root.display()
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

    for (label, path) in [
        ("configuration directory", &config_dir),
        ("atomic-update keep-list", &keep_list),
        ("systemd directory", &systemd_dir),
    ] {
        if overlaps(path, &homebrew) {
            return Err(UpdateError::UninstallRefused(format!(
                "the {label} {} overlaps the plugin home {}; refusing to remove it",
                path.display(),
                homebrew.display()
            )));
        }
        if let Some(root) = &root
            && overlaps(path, root)
        {
            return Err(UpdateError::UninstallRefused(format!(
                "the {label} {} overlaps the update root {}",
                path.display(),
                root.display()
            )));
        }
    }

    let units: Vec<PathBuf> = MANAGED_UNITS
        .iter()
        .map(|unit| systemd_dir.join(unit))
        .collect();
    let dropin_dirs: Vec<PathBuf> = MANAGED_UNITS
        .iter()
        .map(|unit| systemd_dir.join(format!("{unit}.d")))
        .collect();
    let applications = user_home.join(".local/share/applications");
    let desktop_entries: Vec<PathBuf> = [
        "zerodeck-update.desktop",
        "zerodeck-doctor.desktop",
        "zerodeck-uninstall.desktop",
    ]
    .iter()
    .map(|name| applications.join(name))
    .collect();
    for entry in &desktop_entries {
        if overlaps(entry, &homebrew) || root.as_ref().is_some_and(|root| overlaps(entry, root)) {
            return Err(UpdateError::UninstallRefused(format!(
                "the Desktop entry {} overlaps a preserved path",
                entry.display()
            )));
        }
    }

    let user_command = user_home.join(".local/bin/zerodeck");
    let user_command_is_managed = || {
        let is_link = fs::symlink_metadata(&user_command)
            .is_ok_and(|metadata| metadata.file_type().is_symlink());
        match (&root, is_link) {
            (Some(root), true) => fs::canonicalize(&user_command)
                .is_ok_and(|target| target == root.join("bin/zerodeckctl")),
            _ => false,
        }
    };
    let user_command = user_command_is_managed().then_some(user_command);
    let path_snippet = removable_path_snippet(&user_home);

    let has_units = units.iter().any(|unit| unit.exists());
    let has_config = config_dir.exists() || keep_list.exists();
    let sidecar = sidecar_path(&options.root);
    if !root_exists && !has_units && !has_config && path_snippet.is_none() {
        if sidecar.exists() {
            remove_file(&sidecar)?;
        }
        return Ok(None);
    }

    // A sidecar whose retained tree already exists while the update root is present is left over
    // from an earlier uninstall followed by a reinstall. Do not reuse it for the new removal.
    if root_exists
        && sidecar.exists()
        && let Some(intent) = read_intent(&sidecar)?
        && intent.retain.as_ref().is_some_and(|retain| retain.exists())
    {
        remove_file(&sidecar)?;
    }

    let retain = if root_exists {
        Some(resolve_retain(options, &sidecar)?)
    } else {
        read_intent(&sidecar)?.and_then(|intent| intent.retain)
    };
    Ok(Some(UninstallPlan {
        root: options.root.clone(),
        retain,
        sidecar,
        systemd_dir,
        config_dir,
        keep_list,
        homebrew,
        user_home,
        systemctl: options.systemctl.clone(),
        units,
        dropin_dirs,
        desktop_entries,
        user_command,
        path_snippet,
    }))
}

fn overlaps(a: &Path, b: &Path) -> bool {
    a == b || a.starts_with(b) || b.starts_with(a)
}

fn canonical_or_absolute(path: &Path) -> PathBuf {
    let absolute = absolute(path);
    if let Ok(canonical) = fs::canonicalize(&absolute) {
        return canonical;
    }
    // Resolve the nearest existing ancestor so a not-yet-created child is compared against the
    // real path of the tree it would be created in (macOS `/var` -> `/private/var`, for example).
    let mut candidate = absolute.as_path();
    let mut remainder = Vec::new();
    while let Some(parent) = candidate.parent() {
        if let Some(name) = candidate.file_name() {
            remainder.push(name.to_os_string());
        }
        if let Ok(canonical) = fs::canonicalize(parent) {
            let mut resolved = canonical;
            for part in remainder.iter().rev() {
                resolved.push(part);
            }
            return resolved;
        }
        candidate = parent;
    }
    absolute
}

fn resolve_retain(options: &UninstallOptions, sidecar: &Path) -> Result<PathBuf, UpdateError> {
    if let Some(retain) = &options.retain {
        let retain = canonical_or_absolute(retain);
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

const PATH_BLOCK_BEGIN: &str = "# >>> zerodeck PATH >>>";
const PATH_BLOCK_END: &str = "# <<< zerodeck PATH <<<";

/// Returns `~/.profile` only when it still carries the installer's marked PATH block, so a
/// user-edited profile without the block is never rewritten.
fn removable_path_snippet(user_home: &Path) -> Option<PathBuf> {
    let profile = user_home.join(".profile");
    let metadata = fs::symlink_metadata(&profile).ok()?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return None;
    }
    let content = fs::read_to_string(&profile).ok()?;
    let mut inside = false;
    let mut managed = false;
    for line in content.lines() {
        if line == PATH_BLOCK_BEGIN {
            inside = true;
            managed = false;
        } else if line == PATH_BLOCK_END {
            if inside && managed {
                return Some(profile);
            }
            inside = false;
        } else if inside && line.contains("export PATH=") {
            managed = true;
        }
    }
    None
}

/// Removes only the first complete, managed block, preserving every other line, the mode and the
/// owner. An edited or incomplete block is left untouched.
fn remove_path_snippet(path: &Path) -> Result<bool, UpdateError> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(UpdateError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Ok(false);
    }
    let content = fs::read_to_string(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut start = None;
    let mut end = None;
    let mut managed = false;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if trimmed == PATH_BLOCK_BEGIN {
            start = Some(index);
            end = None;
            managed = false;
        } else if start.is_some() && trimmed == PATH_BLOCK_END {
            end = Some(index);
            break;
        } else if start.is_some() && line.contains("export PATH=") {
            managed = true;
        }
    }
    let (Some(start), Some(end)) = (start, end) else {
        return Ok(false);
    };
    if !managed {
        return Ok(false);
    }
    let mut output = String::with_capacity(content.len());
    for (index, line) in lines.iter().enumerate() {
        if index < start || index > end {
            output.push_str(line);
        }
    }
    let mode = metadata.permissions().mode() & 0o777;
    zerodeck_platform::atomic_write_mode(path, output.as_bytes(), mode)?;
    // The uninstaller runs as root; keep the desktop user's ownership of their own profile.
    std::os::unix::fs::chown(path, Some(metadata.uid()), Some(metadata.gid())).map_err(
        |source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        },
    )?;
    Ok(true)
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
    // Stop new work first. A missing unit or a stopped timer is not an error. `disable` also removes
    // the enablement symlink so the timer cannot come back after the unit file is deleted.
    let _ = runner.run(
        &plan.systemctl,
        &["disable", "--now", "zerodeck-check.timer"],
    );
    let _ = runner.run(
        &plan.systemctl,
        &[
            "disable",
            "--now",
            "zerodeck.service",
            "zerodeck-recovery.service",
        ],
    );
    if runner.is_active(&plan.systemctl, "zerodeck.service")? {
        return Err(UpdateError::UninstallRefused(
            "zerodeck.service is still active; stop it and rerun uninstall".to_owned(),
        ));
    }

    let mut removed_units = 0;
    for unit in &plan.units {
        if remove_file(unit)? {
            removed_units += 1;
        }
    }
    remove_file(&plan.keep_list)?;
    for directory in &plan.dropin_dirs {
        remove_tree(directory)?;
    }
    for entry in &plan.desktop_entries {
        remove_file(entry)?;
    }
    if let Some(user_command) = &plan.user_command {
        remove_file(user_command)?;
    }
    let removed_path_snippet = match &plan.path_snippet {
        Some(profile) => remove_path_snippet(profile)?,
        None => false,
    };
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
        removed_path_snippet,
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
            user_home: base.join("user-home"),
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
        fs::create_dir_all(root.join("generations")).expect("generations marker");
        fs::create_dir_all(dir.0.join("user-home/.local/share/applications"))
            .expect("applications");
        for unit in super::MANAGED_UNITS {
            fs::write(dir.0.join("systemd").join(unit), "").expect("unit");
            fs::create_dir_all(dir.0.join("systemd").join(format!("{unit}.d"))).expect("drop-in");
        }
        for name in [
            "zerodeck-update.desktop",
            "zerodeck-doctor.desktop",
            "zerodeck-uninstall.desktop",
        ] {
            fs::write(
                dir.0.join("user-home/.local/share/applications").join(name),
                "",
            )
            .expect("desktop entry");
        }
        fs::write(dir.0.join("config/trusted-root.json"), "{}").expect("config file");
        fs::write(dir.0.join("keep-list.conf"), "").expect("keep list");
        fs::write(homebrew.join("plugin.py"), "print('keep')\n").expect("homebrew file");
        let options = options(&dir.0, &root, &homebrew);
        (dir, options, root, homebrew)
    }

    #[test]
    fn removes_only_the_zero_deck_path_block_from_the_profile() {
        let (_dir, options, _root, _homebrew) = managed_fixture("path-snippet");
        let profile = options.user_home.join(".profile");
        fs::write(
            &profile,
            concat!(
                "export EDITOR=vim\n",
                "# >>> zerodeck PATH >>>\n",
                "case \":$PATH:\" in *\":/home/deck/.local/bin:\"*) ;; ",
                "*) export PATH=\"/home/deck/.local/bin:$PATH\";; esac\n",
                "# <<< zerodeck PATH <<<\n",
                "export PAGER=less\n",
            ),
        )
        .expect("profile");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        let before = fs::metadata(&profile).expect("profile metadata");
        let outcome = super::execute_uninstall_with(
            &plan,
            &RecordingRunner::default(),
            std::time::Duration::ZERO,
        )
        .expect("execute");

        assert!(outcome.removed_path_snippet);
        let content = fs::read_to_string(&profile).expect("profile");
        assert!(content.contains("export EDITOR=vim"));
        assert!(content.contains("export PAGER=less"));
        assert!(!content.contains("zerodeck PATH"));
        assert!(!content.contains("export PATH="));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let after = fs::metadata(&profile).expect("profile metadata");
            assert_eq!((before.uid(), before.gid()), (after.uid(), after.gid()));
        }
    }

    #[test]
    fn leaves_an_incomplete_path_block_untouched() {
        let dir = TempDir::new("path-incomplete");
        let profile = dir.0.join("profile");
        let original = "# >>> zerodeck PATH >>>\nexport PATH=\"/opt/bin:$PATH\"\n";
        fs::write(&profile, original).expect("profile");

        let removed = super::remove_path_snippet(&profile).expect("remove");

        assert!(!removed);
        assert_eq!(fs::read_to_string(&profile).expect("profile"), original);
    }

    #[test]
    fn leaves_a_profile_without_a_zero_deck_block_untouched() {
        let (_dir, options, _root, _homebrew) = managed_fixture("path-none");
        let profile = options.user_home.join(".profile");
        let original = "export EDITOR=vim\nexport PATH=\"$HOME/bin:$PATH\"\n";
        fs::write(&profile, original).expect("profile");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        let outcome = super::execute_uninstall_with(
            &plan,
            &RecordingRunner::default(),
            std::time::Duration::ZERO,
        )
        .expect("execute");

        assert!(!outcome.removed_path_snippet);
        assert_eq!(fs::read_to_string(&profile).expect("profile"), original);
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
        for directory in &plan.dropin_dirs {
            assert!(
                !directory.exists(),
                "drop-in remains: {}",
                directory.display()
            );
        }
        for entry in &plan.desktop_entries {
            assert!(
                !entry.exists(),
                "Desktop entry remains: {}",
                entry.display()
            );
        }
        assert!(homebrew.join("plugin.py").is_file());
        let calls = runner.calls.borrow().join("\n");
        assert!(calls.contains("disable --now zerodeck-check.timer"));
        assert!(calls.contains("disable --now zerodeck.service zerodeck-recovery.service"));
        assert!(calls.contains("daemon-reload"));
    }

    #[test]
    fn removes_the_installer_owned_user_command() {
        let (_dir, options, root, _homebrew) = managed_fixture("user-command");
        // The plan canonicalizes `user_home`; resolve the parent so both sides name the same path.
        fs::create_dir_all(options.user_home.join(".local/bin")).expect("user bin");
        let bin = fs::canonicalize(options.user_home.join(".local/bin")).expect("resolved bin");
        fs::create_dir_all(root.join("bin")).expect("controller dir");
        let controller = root.join("bin/zerodeckctl");
        fs::write(&controller, "").expect("controller");
        let link = bin.join("zerodeck");
        std::os::unix::fs::symlink(&controller, &link).expect("installer link");

        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        assert_eq!(plan.user_command.as_deref(), Some(link.as_path()));
        execute_uninstall(&plan, &RecordingRunner::default()).expect("execute");
        assert!(!link.exists());
    }

    #[test]
    fn preserves_a_user_created_user_command() {
        let (_dir, options, _root, _homebrew) = managed_fixture("user-command-owned");
        fs::create_dir_all(options.user_home.join(".local/bin")).expect("user bin");
        let bin = fs::canonicalize(options.user_home.join(".local/bin")).expect("resolved bin");
        let link = bin.join("zerodeck");
        fs::write(&link, "#!/bin/sh\necho mine\n").expect("user file");

        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        assert!(plan.user_command.is_none());
        execute_uninstall(&plan, &RecordingRunner::default()).expect("execute");
        assert!(link.is_file(), "a user-owned command was removed");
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
    fn refuses_a_directory_that_is_not_a_managed_update_root() {
        let dir = TempDir::new("unmarked");
        let root = dir.0.join("root");
        fs::create_dir_all(&root).expect("root");
        fs::write(root.join("unrelated"), "").expect("file");
        let error = plan_uninstall(&options(&dir.0, &root, &dir.0.join("homebrew")))
            .expect_err("an unmarked directory must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn refuses_a_config_directory_inside_the_plugin_home() {
        let (_dir, mut options, _root, homebrew) = managed_fixture("config-overlap");
        options.config_dir = homebrew.join("config");
        let error = plan_uninstall(&options).expect_err("config overlap must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn refuses_a_keep_list_inside_the_update_root() {
        let (_dir, mut options, root, _homebrew) = managed_fixture("keep-overlap");
        options.keep_list = root.join("keep-list.conf");
        let error = plan_uninstall(&options).expect_err("keep-list overlap must be refused");
        assert!(matches!(error, UpdateError::UninstallRefused(_)));
    }

    #[test]
    fn clears_a_stale_sidecar_when_nothing_remains() {
        let (_dir, options, root, _homebrew) = managed_fixture("stale-sidecar");
        let sidecar = super::sidecar_path(&options.root);
        let intent = serde_json::json!({
            "schema": 1,
            "root": root,
            "retain": null,
            "created_at": 0,
        });
        fs::write(&sidecar, intent.to_string()).expect("intent");
        fs::remove_dir_all(&root).expect("remove root");
        fs::remove_dir_all(&options.systemd_dir).expect("remove units");
        fs::remove_dir_all(&options.config_dir).expect("remove config");
        fs::remove_file(&options.keep_list).expect("remove keep list");
        let plan = plan_uninstall(&options).expect("plan");
        assert!(plan.is_none());
        assert!(!sidecar.exists());
    }

    #[test]
    fn does_not_reuse_a_stale_retained_path_after_reinstall() {
        let (_dir, options, root, _homebrew) = managed_fixture("stale-retain");
        let sidecar = super::sidecar_path(&options.root);
        let old_retain = root.with_extension("old");
        fs::create_dir_all(&old_retain).expect("old retain");
        let intent = serde_json::json!({
            "schema": 1,
            "root": root,
            "retain": old_retain,
            "created_at": 0,
        });
        fs::write(&sidecar, intent.to_string()).expect("intent");
        let plan = plan_uninstall(&options)
            .expect("plan")
            .expect("managed installation");
        assert_ne!(plan.retain.as_ref(), Some(&old_retain));
        assert!(!sidecar.exists());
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
