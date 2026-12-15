//! Native host transaction: install the controller, units, recovery binary and one managed
//! generation with backup, readiness confirmation and rollback.
//!
//! The transaction is ordered so that the active reference is switched before the old daemon is
//! stopped, and so that confirmation happens only after the new unit reports its full identity
//! through the authenticated readiness surface. One recovery journal covers every mutated path;
//! the bootstrap prepare/confirm steps reuse that journal instead of starting a second one.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use flate2::read::GzDecoder;
use semver::Version;
use sha2::{Digest as _, Sha256};
use url::Url;
use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;

use crate::journal::RecoveryJournal;
use crate::service::{
    ACTIVATION_DEADLINE, ReleaseIdentity, SystemdService, TokioSystemctl, verify_ready,
};
use crate::{BootRecoveryMarker, GenerationId, GenerationStore, StateStore, UpdateError};

/// Default signed channel directory written to `update.env` when the installer did not override it.
const DEFAULT_METADATA_URL: &str = "https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels";
/// Default release asset directory written to `update.env`.
const DEFAULT_TARGETS_URL: &str = "https://github.com/ygorsimoes/zerodeck/releases/download";

/// Inputs for `zerodeck-install --host`.
#[derive(Debug, Clone)]
pub struct HostInstallOptions {
    pub package: PathBuf,
    pub package_sha256: String,
    pub generation: PathBuf,
    pub generation_sha256: String,
    pub root: PathBuf,
    pub controller_root: PathBuf,
    pub systemd_dir: PathBuf,
    pub config_dir: PathBuf,
    pub keep_list_dir: PathBuf,
    pub data_dir: PathBuf,
    pub ready_url: String,
    pub systemctl: PathBuf,
    pub start: bool,
    pub convert: bool,
    pub check: bool,
    /// Version from the signed installer/descriptor, when known.
    pub expected_version: Option<String>,
    /// Build identity from the signed installer/descriptor, when known.
    pub expected_build_id: Option<String>,
    /// Generation that must still be current when the transaction lock is acquired.
    pub expected_generation: Option<GenerationId>,
}

/// Result of a successful host transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInstallOutcome {
    pub generation: GenerationId,
    pub changed: bool,
    pub warnings: Vec<String>,
}

pub(crate) const UNITS: [&str; 6] = [
    "zerodeck.service",
    "zerodeck-apply.service",
    "zerodeck-admin.service",
    "zerodeck-recovery.service",
    "zerodeck-check.service",
    "zerodeck-check.timer",
];

/// Runs the host transaction.
pub fn install_host(options: &HostInstallOptions) -> Result<HostInstallOutcome, UpdateError> {
    install_host_with(options, |_| Ok(()))
}

/// Runs the host transaction and applies `mutate` to the pending state before confirmation.
///
/// The callback runs after readiness succeeds and before the journal commit, so a preview session,
/// selection or result recorded here commits atomically with the controller/unit/generation swap.
#[allow(clippy::too_many_lines)]
pub fn install_host_with<F>(
    options: &HostInstallOptions,
    mutate: F,
) -> Result<HostInstallOutcome, UpdateError>
where
    F: FnOnce(&mut crate::UpdateState) -> Result<(), UpdateError>,
{
    install_host_checked(options, false, |_, _| Ok(()), mutate)
}

/// Revalidates a signed plan under the maintenance lock before managed staging.
#[allow(clippy::too_many_lines)]
pub fn install_host_checked(
    options: &HostInstallOptions,
    replace: bool,
    validate: impl FnOnce(&GenerationStore, &Path) -> Result<(), UpdateError>,
    mutate: impl FnOnce(&mut crate::UpdateState) -> Result<(), UpdateError>,
) -> Result<HostInstallOutcome, UpdateError> {
    eprintln!("zerodeck-install: verifying host packages...");
    let work = WorkDir::new()?;
    let archive_bytes = fs::metadata(&options.package)
        .map_err(|source| UpdateError::Io {
            path: options.package.clone(),
            source,
        })?
        .len()
        .saturating_add(
            fs::metadata(&options.generation)
                .map_err(|source| UpdateError::Io {
                    path: options.generation.clone(),
                    source,
                })?
                .len(),
        );
    let extracted_bytes = archive_payload_bytes(&options.package)?
        .saturating_add(archive_payload_bytes(&options.generation)?);
    let required_temp = archive_bytes
        .saturating_add(extracted_bytes)
        .saturating_add(16 * 1024 * 1024);
    let temp_free = free_bytes(work.path())?;
    if temp_free < required_temp {
        return Err(refused(format!(
            "not enough free space in temporary filesystem: need about {required_temp} bytes, have {temp_free}"
        )));
    }
    // Copy both archives into the private work directory while hashing the same descriptor. The
    // verified bytes, not a user-writable path, are what the transaction extracts.
    let package = work.path().join("manual.tar.gz");
    let generation_archive = work.path().join("managed.tar.gz");
    copy_verified(&options.package, &package, &options.package_sha256)?;
    copy_verified(
        &options.generation,
        &generation_archive,
        &options.generation_sha256,
    )?;

    let manual = work.path().join("manual");
    extract(&package, &manual, true)?;
    let wrapper = single_directory(&manual)?;
    let trusted_root = wrapper.join("trusted-root.json");
    if !trusted_root.is_file() {
        return Err(refused("the manual archive has no trusted-root.json"));
    }
    for file in [
        "bin/zerodeckctl",
        "bin/zerodeck-install",
        "bin/zerodeck-recover",
        "bin/zerodeck",
    ] {
        if !wrapper.join(file).is_file() {
            return Err(refused(format!("the manual archive has no {file}")));
        }
    }

    let managed_root = work.path().join("managed");
    extract(&generation_archive, &managed_root, false)?;
    let managed_layout = zerodeck_platform::GenerationLayout::open(&managed_root)
        .map_err(|error| refused(format!("the managed archive is invalid: {error}")))?;
    if managed_layout.manifest().build_id.trim().is_empty() {
        return Err(refused("the managed archive has no build identity"));
    }
    let managed_identity = read_release_identity(&managed_root)?;
    let manual_identity = read_release_identity(&wrapper)?;
    verify_identities(&manual_identity, &managed_identity, options)?;

    let existing = options.root.join("current").exists()
        || options.controller_root.join("bin/zerodeckctl").exists();
    if existing && !options.convert && !options.check {
        return Err(refused(
            "an existing installation was found; pass --convert-existing-zerodeck",
        ));
    }
    if options.check {
        return Ok(HostInstallOutcome {
            generation: GenerationId::new(options.generation_sha256.clone())?,
            changed: false,
            warnings: Vec::new(),
        });
    }
    fs::create_dir_all(&options.root).map_err(|source| UpdateError::Io {
        path: options.root.clone(),
        source,
    })?;
    let store = GenerationStore::new(&options.root)?;
    let generation = GenerationId::new(options.generation_sha256.clone())?;
    let guard = crate::acquire_maintenance_exclusive(&store)?;
    if let Some(expected) = &options.expected_generation {
        let current = store.current_reference()?;
        if current.as_ref() != Some(expected) {
            return Err(crate::UpdateError::StaleRequest {
                expected: Some(expected.clone()),
                found: current,
            });
        }
    }
    validate(&store, &trusted_root)?;
    let integrity = GenerationStore::prepare_integrity(&generation, &managed_root)?;
    let destination = store.generation_dir(&generation);
    let destination_existed = destination.exists();
    if destination_existed && !replace {
        let existing = store.verify_generation(&generation)?;
        if existing.identity() != managed_identity {
            return Err(refused(
                "existing generation identity differs from the verified package",
            ));
        }
        GenerationStore::verify_tree_matches(&generation, &destination, &integrity)?;
        store.write_integrity(&generation, &integrity)?;
    }
    if replace
        && destination_existed
        && !destination
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_dir())
    {
        return Err(refused("cannot replace an unsafe generation directory"));
    }
    let managed_bytes = tree_bytes(&managed_root)?;
    let existing_bytes = if destination_existed {
        tree_bytes(&destination)?
    } else {
        0
    };
    let state_path = store.root().join("state/update.json");
    let journal_paths = journal_paths(
        options,
        &store,
        &destination,
        destination_existed && !replace,
    );
    let manual_bytes = tree_bytes(&wrapper)?;
    let mut journal_existing = 0u64;
    for path in &journal_paths {
        if path == &destination {
            // `required_root_bytes` already accounts the old destination and its journal backup.
            continue;
        }
        journal_existing = journal_existing.saturating_add(accounted_bytes(path)?);
    }
    let required_root =
        required_root_bytes(managed_bytes, existing_bytes, destination_existed, replace)
            .saturating_add(manual_bytes)
            .saturating_add(journal_existing);
    let root_free = free_bytes(store.root())?;
    if root_free < required_root.saturating_add(16 * 1024 * 1024) {
        return Err(refused(format!(
            "not enough free space on the update filesystem: need about {} bytes, have {root_free}",
            required_root.saturating_add(16 * 1024 * 1024)
        )));
    }
    let staging = store
        .root()
        .join("generations")
        .join(format!(".staging-{}", Uuid::new_v4()));
    let stage = WorkDir(staging);
    if !destination_existed || replace {
        copy_tree(&managed_root, stage.path())?;
    }
    let service = ServiceBefore::capture(options)?;
    eprintln!("zerodeck-install: preparing recovery journal...");
    let journal = RecoveryJournal::begin(store.root(), Uuid::new_v4(), &journal_paths)?;
    let mut warnings = Vec::new();
    let result = (|| {
        if destination_existed && replace {
            rustix::fs::renameat_with(
                rustix::fs::CWD,
                stage.path(),
                rustix::fs::CWD,
                &destination,
                rustix::fs::RenameFlags::EXCHANGE,
            )
            .map_err(|source| UpdateError::Io {
                path: destination.clone(),
                source: source.into(),
            })?;
            sync_directory(&store.root().join("generations"))?;
        } else if !destination_existed {
            fs::rename(stage.path(), &destination).map_err(|source| UpdateError::Io {
                path: destination.clone(),
                source,
            })?;
            sync_directory(&store.root().join("generations"))?;
        }
        let layout = store.verify_generation(&generation)?;
        debug_assert_eq!(layout.identity(), managed_identity);
        if !destination_existed || replace {
            GenerationStore::verify_tree_matches(&generation, &destination, &integrity)?;
            store.write_integrity(&generation, &integrity)?;
        }
        let persisted = StateStore::new(&state_path).read()?;
        let current_schema = persisted
            .confirmed
            .as_ref()
            .map_or(crate::CURRENT_DATA_SCHEMA, |confirmed| {
                confirmed.data_schema
            });
        crate::activation::backup_data_before_downgrade(
            &store,
            current_schema,
            layout.release().data_schema(),
            &data_dir_from_env(),
        )?;

        eprintln!("zerodeck-install: installing controller, units and managed generation...");
        install_files(
            options,
            &store,
            &wrapper,
            &trusted_root,
            &generation,
            &state_path,
            Some(Box::new(mutate)),
        )?;
        // A same-generation bootstrap has no pending transaction to finish our journal.
        if !journal.is_committed(store.root()) {
            let committing = journal.clone().committing(store.root())?;
            committing.mark_committed(store.root())?;
            if let Err(error) = committing.finish(store.root()) {
                let warning = format!("transaction committed; recovery cleanup pending: {error}");
                eprintln!("zerodeck-install: {warning}");
                warnings.push(warning);
            }
        }
        Ok::<(), UpdateError>(())
    })();
    match result {
        Ok(()) => {
            drop(guard);
            if let Err(error) = install_public_command(options) {
                let warning = format!("public command link was not installed: {error}");
                eprintln!("zerodeck-install: {warning}");
                warnings.push(warning);
            }
            Ok(HostInstallOutcome {
                generation,
                changed: true,
                warnings,
            })
        }
        Err(error) => {
            if journal.is_committed(store.root()) {
                return Err(error);
            }
            eprintln!("zerodeck-install: installation failed; restoring previous state...");
            let mut failures = Vec::new();
            let stopped = service.restore(options);
            let restored = journal.restore(store.root());
            let reloaded = systemctl(options, &["daemon-reload"]);
            let restarted = if restored.is_ok() && reloaded.is_ok() {
                service.restart_if_was_active(options, &store)
            } else {
                Ok(())
            };
            for attempt in [stopped, restored, reloaded, restarted] {
                if let Err(cause) = attempt {
                    failures.push(cause.to_string());
                }
            }
            if !failures.is_empty() {
                return Err(refused(format!(
                    "{error}; recovery required: {}",
                    failures.join(", ")
                )));
            }
            Err(error)
        }
    }
}

#[allow(clippy::too_many_lines)]
type StateMutation<'a> = Box<dyn FnOnce(&mut crate::UpdateState) -> Result<(), UpdateError> + 'a>;

#[allow(
    clippy::too_many_lines,
    reason = "one host transaction installs every packaged artifact in a fixed order"
)]
fn install_files(
    options: &HostInstallOptions,
    store: &GenerationStore,
    wrapper: &Path,
    trusted_root: &Path,
    generation: &GenerationId,
    state_path: &Path,
    mutate: Option<StateMutation<'_>>,
) -> Result<(), UpdateError> {
    let controller = options.controller_root.join("bin/zerodeckctl");
    let installer = options.controller_root.join("bin/zerodeck-install");
    let recover = options.controller_root.join("bin/zerodeck-recover");
    let public = options.controller_root.join("bin/zerodeck");
    install_file(&wrapper.join("bin/zerodeckctl"), &controller, 0o755)?;
    install_file(&wrapper.join("bin/zerodeck-install"), &installer, 0o755)?;
    install_file(&wrapper.join("bin/zerodeck-recover"), &recover, 0o755)?;
    install_file(&wrapper.join("bin/zerodeck"), &public, 0o755)?;
    for unit in UNITS {
        install_file(
            &wrapper.join("systemd").join(unit),
            &options.systemd_dir.join(unit),
            0o644,
        )?;
    }
    let authorizer = wrapper.join("polkit/zerodeck-authorize");
    if authorizer.is_file() {
        install_file(
            &authorizer,
            &options.controller_root.join("bin/zerodeck-authorize"),
            0o755,
        )?;
    }
    let polkit_file = wrapper.join("polkit/com.zerodeck.admin.policy");
    if polkit_file.is_file() {
        let actions = options
            .config_dir
            .parent()
            .unwrap_or(&options.config_dir)
            .join("polkit-1/actions");
        install_file(
            &polkit_file,
            &actions.join("com.zerodeck.admin.policy"),
            0o644,
        )?;
    }
    install_file(
        trusted_root,
        &options.config_dir.join("trusted-root.json"),
        0o644,
    )?;
    let preview_root = wrapper.join("preview-root.json");
    if preview_root.is_file() {
        install_file(
            &preview_root,
            &options.config_dir.join("preview-root.json"),
            0o644,
        )?;
    }
    write_update_env(options)?;
    write_keep_list(options, store.root())?;
    create_data_dir(options)?;
    let bin_link = store.root().join("bin/zerodeckctl");
    if let Some(parent) = bin_link.parent() {
        fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    if bin_link != controller {
        let _ = fs::remove_file(&bin_link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&controller, &bin_link).map_err(|source| UpdateError::Io {
            path: bin_link,
            source,
        })?;
    }

    // Switch the active reference before stopping the old daemon. The unit has
    // ConditionPathExists=<root>/current, so a fresh install would otherwise never start.
    crate::bootstrap::prepare_bootstrap_locked(
        store,
        store.root(),
        generation.as_str(),
        true,
        false,
    )?;
    fault_inject("ZERODECK_HOST_TEST_PANIC_AFTER_PREPARE");
    systemctl(options, &["daemon-reload"])?;
    systemctl(
        options,
        &["enable", "zerodeck-recovery.service", "zerodeck.service"],
    )?;
    if options.start {
        let expected = store.verify_generation(generation)?.identity();
        eprintln!("zerodeck-install: starting daemon and waiting for readiness...");
        start_and_verify(options, &expected)?;
        eprintln!("zerodeck-install: daemon is ready; committing installation...");
    }
    let units_digest = units_digest(&wrapper.join("systemd"))?;
    let installer_digest = GenerationId::new(sha256_path(&installer)?)?;
    let state = StateStore::new(state_path);
    let mut persisted = state.read()?;
    let host = crate::HostIdentity {
        version: store
            .verify_generation(generation)?
            .release()
            .version()
            .clone(),
        digest: installer_digest,
        units_digest,
        min_controller: store
            .verify_generation(generation)?
            .release()
            .version()
            .clone(),
    };
    if let Some(pending) = persisted.pending.as_mut() {
        pending.operation = crate::PendingOperation::HostAndRuntime {
            previous: pending.previous().cloned(),
            candidate: generation.clone(),
            previous_host: persisted.host.clone(),
            candidate_host: host.clone(),
        };
    }
    persisted.host = Some(host);
    if let Some(mutate) = mutate {
        mutate(&mut persisted)?;
    }
    state.write(&persisted)?;
    crate::bootstrap::confirm_bootstrap_locked(store, store.root())?;
    // The transaction is committed at this point. A marker write failure must not turn a
    // committed install into an error that makes a caller delete its retained anchor backup.
    BootRecoveryMarker::record_best_effort(store);
    Ok(())
}

fn start_and_verify(
    options: &HostInstallOptions,
    expected: &ReleaseIdentity,
) -> Result<(), UpdateError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            UpdateError::ActivationFailed(format!("cannot create readiness runtime: {error}"))
        })?;
    let endpoint = Url::parse(&options.ready_url).map_err(|error| UpdateError::InvalidBaseUrl {
        url: options.ready_url.clone(),
        reason: error.to_string(),
    })?;
    let service = SystemdService::with_systemctl(
        "zerodeck.service",
        endpoint,
        Arc::new(TokioSystemctl::with_binary(options.systemctl.clone())),
    );
    runtime.block_on(async {
        service.begin_activation().await?;
        if service.is_active().await? {
            service.stop().await?;
        }
        service.start().await?;
        verify_ready(&service, expected, activation_deadline()).await
    })
}

#[cfg(debug_assertions)]
fn fault_inject(name: &str) {
    let injected = std::env::var(name).as_deref() == Ok("1");
    assert!(!injected, "fault injection: {name}");
}

#[cfg(not(debug_assertions))]
fn fault_inject(_name: &str) {}

fn activation_deadline() -> std::time::Duration {
    std::env::var("ZERODECK_ACTIVATION_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse().ok())
        .map_or(ACTIVATION_DEADLINE, std::time::Duration::from_secs)
}

fn journal_paths(
    options: &HostInstallOptions,
    store: &GenerationStore,
    destination: &Path,
    destination_existed: bool,
) -> Vec<PathBuf> {
    let mut paths = vec![
        store.root().join("state/update.json"),
        store.root().join("current"),
        options.controller_root.join("bin/zerodeckctl"),
        options.controller_root.join("bin/zerodeck"),
        options.controller_root.join("bin/zerodeck-install"),
        options.controller_root.join("bin/zerodeck-recover"),
        options.config_dir.join("trusted-root.json"),
        options.config_dir.join("update.env"),
        options.config_dir.join("preview-root.json"),
        options.keep_list_dir.join("zerodeck.conf"),
    ];
    if !destination_existed {
        paths.push(destination.to_path_buf());
    }
    // The desktop data directory can receive personal files during activation.
    // Never journal it as a recursively removable installation artifact.
    paths.extend(UNITS.iter().map(|unit| options.systemd_dir.join(unit)));
    paths.push(options.controller_root.join("bin/zerodeck-authorize"));
    paths.push(
        options
            .config_dir
            .parent()
            .unwrap_or(&options.config_dir)
            .join("polkit-1/actions/com.zerodeck.admin.policy"),
    );
    let bin_link = store.root().join("bin/zerodeckctl");
    if bin_link != options.controller_root.join("bin/zerodeckctl") {
        paths.push(bin_link);
    }
    let mut seen = std::collections::BTreeSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    paths
}

struct ServiceBefore {
    active: bool,
    enabled: Vec<(&'static str, bool)>,
}

impl ServiceBefore {
    fn capture(options: &HostInstallOptions) -> Result<Self, UpdateError> {
        let mut enabled = Vec::new();
        for unit in [
            "zerodeck.service",
            "zerodeck-recovery.service",
            "zerodeck-check.timer",
        ] {
            enabled.push((unit, service_enabled(options, unit)?));
        }
        Ok(Self {
            active: service_active(options)?,
            enabled,
        })
    }

    fn restore(&self, options: &HostInstallOptions) -> Result<(), UpdateError> {
        let mut failures = Vec::new();
        if service_active(options)?
            && let Err(error) = systemctl(options, &["stop", "zerodeck.service"])
        {
            failures.push(error.to_string());
        }
        for (unit, was_enabled) in &self.enabled {
            if !was_enabled
                && service_enabled(options, unit)?
                && let Err(error) = systemctl(options, &["disable", unit])
            {
                failures.push(error.to_string());
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(refused(failures.join(", ")))
        }
    }

    fn restart_if_was_active(
        &self,
        options: &HostInstallOptions,
        store: &GenerationStore,
    ) -> Result<(), UpdateError> {
        if self.active {
            let previous = store
                .current_reference()?
                .ok_or_else(|| refused("previous generation cannot be identified"))?;
            let identity = store.verify_generation(&previous)?.identity();
            start_and_verify(options, &identity)?;
        }
        Ok(())
    }
}

fn install_public_command(options: &HostInstallOptions) -> Result<(), UpdateError> {
    let public = options.controller_root.join("bin/zerodeck");
    let Some((directory, uid, gid)) = public_link_directory() else {
        return Ok(());
    };
    if zerodeck_platform::current_process_identity().euid == 0 {
        if uid == 0 || gid == 0 {
            return Err(refused("missing desktop identity"));
        }
        // Drop privileges before touching any part of the desktop user's home.
        let status = desktop_command("/bin/sh", uid, gid)
            .args([
                "-ec",
                r#"mkdir -p -- "$1"
link="$1/zerodeck"
[ "$(readlink -- "$link")" = "$2" ] || ln -sT -- "$2" "$link""#,
                "zerodeck-link",
            ])
            .arg(&directory)
            .arg(&public)
            .status()
            .map_err(|source| UpdateError::Io {
                path: directory.clone(),
                source,
            })?;
        if !status.success() {
            return Err(refused(
                "cannot create CLI link; check for an existing command",
            ));
        }
        eprintln!(
            "CLI: {}/zerodeck (add {} to PATH if needed)",
            directory.display(),
            directory.display()
        );
        return Ok(());
    }
    ensure_link_directory(&directory)?;
    fs::create_dir_all(&directory).map_err(|source| UpdateError::Io {
        path: directory.clone(),
        source,
    })?;
    let link = directory.join("zerodeck");
    if fs::read_link(&link).is_ok_and(|target| target == public) {
        return Ok(());
    }
    std::os::unix::fs::symlink(public, &link)
        .map_err(|source| UpdateError::Io { path: link, source })
}

fn ensure_link_directory(directory: &Path) -> Result<(), UpdateError> {
    for ancestor in [directory.parent(), Some(directory)].into_iter().flatten() {
        if let Ok(metadata) = fs::symlink_metadata(ancestor)
            && metadata.file_type().is_symlink()
        {
            return Err(refused(format!(
                "refusing to write a user command link through symlinked directory {}",
                ancestor.display()
            )));
        }
    }
    Ok(())
}

fn public_link_directory() -> Option<(PathBuf, u32, u32)> {
    if let Ok(directory) = std::env::var("ZERODECK_BIN_DIR") {
        let uid = rustix::process::getuid().as_raw();
        let gid = rustix::process::getgid().as_raw();
        return Some((PathBuf::from(directory), uid, gid));
    }
    let user = std::env::var("SUDO_USER").ok()?;
    let uid = std::env::var("SUDO_UID")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0_u32);
    let gid = std::env::var("SUDO_GID")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0_u32);
    let entry = fs::read_to_string("/etc/passwd").ok()?;
    let home = entry.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next() == Some(user.as_str()))
            .then(|| fields.nth(4))
            .flatten()
    })?;
    Some((Path::new(home).join(".local/bin"), uid, gid))
}

fn create_data_dir(options: &HostInstallOptions) -> Result<(), UpdateError> {
    let existed = options.data_dir.exists();
    if existed {
        let metadata =
            fs::symlink_metadata(&options.data_dir).map_err(|source| UpdateError::Io {
                path: options.data_dir.clone(),
                source,
            })?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(refused(format!(
                "the plugin data path is not a plain directory: {}",
                options.data_dir.display()
            )));
        }
    }
    if zerodeck_platform::current_process_identity().euid == 0 {
        let uid = std::env::var("SUDO_UID")
            .ok()
            .and_then(|value| value.parse::<u32>().ok());
        let gid = std::env::var("SUDO_GID")
            .ok()
            .and_then(|value| value.parse::<u32>().ok());
        if let (Some(uid), Some(gid)) = (uid, gid)
            && uid != 0
            && gid != 0
        {
            if existed {
                repair_data_dir_owner(&options.data_dir, uid, gid)?;
            }
            let status = desktop_command("/usr/bin/mkdir", uid, gid)
                .args(["-p", "--"])
                .arg(options.data_dir.join("plugins"))
                .status()
                .map_err(|source| UpdateError::Io {
                    path: options.data_dir.clone(),
                    source,
                })?;
            if !status.success() {
                return Err(refused("cannot initialize desktop plugin store"));
            }
        } else if !existed {
            return Err(refused("cannot initialize homebrew without a desktop user"));
        }
    } else {
        fs::create_dir_all(options.data_dir.join("plugins")).map_err(|source| UpdateError::Io {
            path: options.data_dir.clone(),
            source,
        })?;
    }
    Ok(())
}

#[cfg(unix)]
fn repair_data_dir_owner(path: &Path, uid: u32, gid: u32) -> Result<(), UpdateError> {
    use std::os::unix::fs::MetadataExt as _;
    if uid == 0 || gid == 0 {
        return Err(refused("ownership repair requires a desktop user"));
    }
    let directory = open_directory_no_symlinks(path)?;
    let metadata = directory.metadata().map_err(|source| UpdateError::Io {
        path: path.to_owned(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(refused(format!(
            "the plugin data path is not a directory: {}",
            path.display()
        )));
    }
    // Repair a root-owned plugin directory left by an older install, but never change ownership
    // of a directory the user already owns. `fchown` uses the same descriptor that was opened
    // component-by-component without following symlinks, so the validated object is the modified
    // object even if the path changes concurrently.
    if metadata.uid() == 0
        && let Err(error) = rustix::fs::fchown(
            &directory,
            Some(rustix::fs::Uid::from_raw(uid)),
            Some(rustix::fs::Gid::from_raw(gid)),
        )
    {
        return Err(UpdateError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::from(error),
        });
    }
    Ok(())
}

#[cfg(unix)]
fn open_directory_no_symlinks(path: &Path) -> Result<File, UpdateError> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::path::Component;

    let relative = path.strip_prefix("/").map_err(|_| {
        refused(format!(
            "refusing a non-absolute privileged directory: {}",
            path.display()
        ))
    })?;
    let components: Vec<_> = relative.components().collect();
    if components.is_empty() {
        return Err(refused("refusing the filesystem root as a data directory"));
    }
    let mut directory = open(
        Path::new("/"),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|source| UpdateError::Io {
        path: PathBuf::from("/"),
        source: source.into(),
    })?;
    let mut current = PathBuf::from("/");
    for (index, component) in components.iter().enumerate() {
        let Component::Normal(name) = component else {
            return Err(refused(format!(
                "refusing an unsafe path component in {}",
                path.display()
            )));
        };
        current.push(name);
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let next = openat(&directory, *name, flags, Mode::empty()).map_err(|source| {
            if matches!(source, rustix::io::Errno::LOOP | rustix::io::Errno::NOTDIR) {
                refused(format!(
                    "refusing symlinked or non-directory ancestor {}",
                    current.display()
                ))
            } else {
                UpdateError::Io {
                    path: current.clone(),
                    source: source.into(),
                }
            }
        })?;
        if index + 1 == components.len() {
            return Ok(File::from(next));
        }
        directory = next;
    }
    Err(refused(format!(
        "could not open authoritative data directory {}",
        path.display()
    )))
}

fn service_active(options: &HostInstallOptions) -> Result<bool, UpdateError> {
    let output = Command::new(&options.systemctl)
        .args(["is-active", "zerodeck.service"])
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: options.systemctl.display().to_string(),
            status: source.to_string(),
        })?;
    Ok(output.status.success())
}

fn service_enabled(options: &HostInstallOptions, unit: &str) -> Result<bool, UpdateError> {
    let output = Command::new(&options.systemctl)
        .args(["is-enabled", unit])
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: options.systemctl.display().to_string(),
            status: source.to_string(),
        })?;
    Ok(output.status.success())
}

fn systemctl(options: &HostInstallOptions, args: &[&str]) -> Result<(), UpdateError> {
    let output = Command::new(&options.systemctl)
        .args(args)
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: options.systemctl.display().to_string(),
            status: source.to_string(),
        })?;
    if !output.status.success() {
        return Err(UpdateError::ExternalCommand {
            program: options.systemctl.display().to_string(),
            status: format!(
                "{}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    Ok(())
}

fn data_dir_from_env() -> PathBuf {
    std::env::var_os("ZERODECK_DATA_DIR")
        .map_or_else(|| PathBuf::from("/home/deck/homebrew"), PathBuf::from)
}

/// Lists every host artifact `SteamOS` must preserve across an atomic update.
///
/// The update root is persistent, but the units, their enablement symlinks, the Polkit action and
/// `/etc/zerodeck` live under `/etc` and are replaced unless this allow-list names them.
fn write_keep_list(options: &HostInstallOptions, root: &Path) -> Result<(), UpdateError> {
    fs::create_dir_all(&options.keep_list_dir).map_err(|source| UpdateError::Io {
        path: options.keep_list_dir.clone(),
        source,
    })?;
    let mut entries = vec![format!("{}/**", root.display())];
    for unit in UNITS {
        entries.push(options.systemd_dir.join(unit).display().to_string());
    }
    for link in [
        "multi-user.target.wants/zerodeck.service",
        "multi-user.target.wants/zerodeck-recovery.service",
        "timers.target.wants/zerodeck-check.timer",
    ] {
        entries.push(options.systemd_dir.join(link).display().to_string());
    }
    entries.push(format!("{}/**", options.config_dir.display()));
    let polkit = options
        .config_dir
        .parent()
        .unwrap_or(&options.config_dir)
        .join("polkit-1/actions/com.zerodeck.admin.policy");
    entries.push(polkit.display().to_string());
    let mut contents = entries.join("\n");
    contents.push('\n');
    atomic_write_mode(
        &options.keep_list_dir.join("zerodeck.conf"),
        contents.as_bytes(),
        0o644,
    )?;
    Ok(())
}

fn write_update_env(options: &HostInstallOptions) -> Result<(), UpdateError> {
    fs::create_dir_all(&options.config_dir).map_err(|source| UpdateError::Io {
        path: options.config_dir.clone(),
        source,
    })?;
    let path = options.config_dir.join("update.env");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let existing_value = |name: &str| {
        existing.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == name).then(|| value.trim().to_owned())
        })
    };
    let metadata = std::env::var("ZERODECK_UPDATE_METADATA_URL")
        .ok()
        .or_else(|| existing_value("ZERODECK_UPDATE_METADATA_URL"))
        .unwrap_or_else(|| DEFAULT_METADATA_URL.to_owned());
    let targets = std::env::var("ZERODECK_UPDATE_TARGETS_URL")
        .ok()
        .or_else(|| existing_value("ZERODECK_UPDATE_TARGETS_URL"))
        .unwrap_or_else(|| DEFAULT_TARGETS_URL.to_owned());
    let mut contents = String::new();
    let _ = writeln!(contents, "ZERODECK_UPDATE_METADATA_URL={metadata}");
    let _ = writeln!(contents, "ZERODECK_UPDATE_TARGETS_URL={targets}");
    let _ = writeln!(
        contents,
        "ZERODECK_UPDATE_TRUSTED_ROOT={}",
        options.config_dir.join("trusted-root.json").display()
    );
    atomic_write_mode(&path, contents.as_bytes(), 0o644)?;
    Ok(())
}

fn read_release_identity(directory: &Path) -> Result<ReleaseIdentity, UpdateError> {
    let path = directory.join("release.json");
    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?)?;
    let version = document
        .get("version")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| refused("release.json has no version"))?;
    let build_id = document
        .get("build_id")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| refused("release.json has no build_id"))?;
    let version = Version::parse(version)
        .map_err(|error| refused(format!("release.json has an invalid version: {error}")))?;
    if build_id.trim().is_empty() {
        return Err(refused("release.json has an empty build_id"));
    }
    Ok(ReleaseIdentity::new(version, build_id))
}

fn verify_identities(
    manual: &ReleaseIdentity,
    managed: &ReleaseIdentity,
    options: &HostInstallOptions,
) -> Result<(), UpdateError> {
    if manual != managed {
        return Err(refused(format!(
            "the manual archive identifies {} ({}) but the managed archive identifies {} ({})",
            manual.version, manual.build_id, managed.version, managed.build_id
        )));
    }
    if let Some(expected) = &options.expected_version
        && expected != &managed.version.to_string()
    {
        return Err(refused(format!(
            "the signed descriptor expects version {expected} but the archive contains {}",
            managed.version
        )));
    }
    if let Some(expected) = &options.expected_build_id
        && expected != &managed.build_id
    {
        return Err(refused(format!(
            "the signed descriptor expects build {expected} but the archive contains {}",
            managed.build_id
        )));
    }
    Ok(())
}

fn units_digest(directory: &Path) -> Result<String, UpdateError> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in fs::read_dir(directory).map_err(|source| UpdateError::Io {
        path: directory.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        #[allow(clippy::case_sensitive_file_extension_comparisons)]
        let unit = name.ends_with(".service") || name.ends_with(".timer");
        if !unit {
            continue;
        }
        entries.push((
            name,
            fs::read(entry.path()).map_err(|source| UpdateError::Io {
                path: entry.path(),
                source,
            })?,
        ));
    }
    if entries.is_empty() {
        return Err(refused("the manual archive has no systemd units"));
    }
    Ok(zerodeck_protocol::units_digest(entries))
}

fn sha256_path(path: &Path) -> Result<String, UpdateError> {
    let mut file = File::open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn sync_directory(path: &Path) -> Result<(), UpdateError> {
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), UpdateError> {
    fs::create_dir_all(to).map_err(|source| UpdateError::Io {
        path: to.to_path_buf(),
        source,
    })?;
    for entry in fs::read_dir(from).map_err(|source| UpdateError::Io {
        path: from.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: from.to_path_buf(),
            source,
        })?;
        let destination = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else {
            fs::copy(entry.path(), &destination).map_err(|source| UpdateError::Io {
                path: destination,
                source,
            })?;
        }
    }
    Ok(())
}

fn install_file(from: &Path, to: &Path, mode: u32) -> Result<(), UpdateError> {
    let bytes = fs::read(from).map_err(|source| UpdateError::Io {
        path: from.to_path_buf(),
        source,
    })?;
    fs::create_dir_all(to.parent().unwrap_or_else(|| Path::new("."))).map_err(|source| {
        UpdateError::Io {
            path: to.to_path_buf(),
            source,
        }
    })?;
    let temporary = to.with_extension(format!("new.{}", Uuid::new_v4()));
    atomic_write_mode(&temporary, &bytes, mode)?;
    fs::rename(&temporary, to).map_err(|source| UpdateError::Io {
        path: to.to_path_buf(),
        source,
    })
}

fn copy_verified(from: &Path, to: &Path, expected: &str) -> Result<(), UpdateError> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut source = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed())
        .open(from)
        .map_err(|source| UpdateError::Io {
            path: from.to_path_buf(),
            source,
        })?;
    let mut destination = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)
        .map_err(|source| UpdateError::Io {
            path: to.to_path_buf(),
            source,
        })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = source.read(&mut buffer).map_err(|source| UpdateError::Io {
            path: from.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        destination
            .write_all(&buffer[..read])
            .map_err(|source| UpdateError::Io {
                path: to.to_path_buf(),
                source,
            })?;
    }
    destination.sync_all().map_err(|source| UpdateError::Io {
        path: to.to_path_buf(),
        source,
    })?;
    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        return Err(UpdateError::DigestMismatch {
            expected: GenerationId::new(expected.to_owned())?,
            actual,
        });
    }
    Ok(())
}

#[cfg(test)]
fn verify_file(path: &Path, expected: &str) -> Result<(), UpdateError> {
    let actual = sha256_path(path)?;
    if actual != expected {
        return Err(UpdateError::DigestMismatch {
            expected: GenerationId::new(expected.to_owned())?,
            actual,
        });
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn extract(archive: &Path, destination: &Path, manual: bool) -> Result<(), UpdateError> {
    let archive_path = archive.to_path_buf();
    fs::create_dir_all(destination).map_err(|source| UpdateError::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    let file = File::open(archive).map_err(|source| UpdateError::Io {
        path: archive.to_path_buf(),
        source,
    })?;
    let mut archive = tar::Archive::new(GzDecoder::new(file));
    // `true` for directories, `false` for files. `required_dirs` records every ancestor of an
    // accepted entry so a later regular file cannot replace a directory that already owns children.
    let mut entries = std::collections::HashMap::new();
    let mut required_dirs = std::collections::HashSet::new();
    let mut total = 0u64;
    let mut seen_entries = 0usize;
    for entry in archive
        .entries()
        .map_err(|source| UpdateError::InvalidArchive {
            path: archive_path.clone(),
            reason: source.to_string(),
        })?
    {
        let mut entry = entry.map_err(|source| UpdateError::InvalidArchive {
            path: archive_path.clone(),
            reason: source.to_string(),
        })?;
        seen_entries = seen_entries.saturating_add(1);
        if seen_entries > 50_000 {
            return Err(refused(
                "duplicate entry or archive resource limit exceeded",
            ));
        }
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(UpdateError::UnsafeArchiveEntry {
                path: entry
                    .path()
                    .map_or_else(|_| "?".into(), |p| p.display().to_string()),
                reason: "links and special files are not allowed".to_owned(),
            });
        }
        let raw_path = entry
            .path()
            .map_err(|source| UpdateError::InvalidArchive {
                path: archive_path.clone(),
                reason: source.to_string(),
            })?
            .into_owned();
        let mut path = PathBuf::new();
        for part in raw_path.components() {
            match part {
                std::path::Component::Normal(name) => path.push(name),
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_) => {
                    return Err(UpdateError::UnsafeArchiveEntry {
                        path: raw_path.display().to_string(),
                        reason: "archive path escapes its root".to_owned(),
                    });
                }
            }
        }
        if path.as_os_str().is_empty() {
            if kind.is_dir() {
                // Packagers commonly emit a root directory entry (`.`) before its children.
                continue;
            }
            return Err(UpdateError::InvalidArchive {
                path: archive_path.clone(),
                reason: "archive file entry has an empty path".to_owned(),
            });
        }
        total = total.saturating_add(entry.size());
        let is_dir = kind.is_dir();
        let is_file = !is_dir;
        let collision = entries.contains_key(&path)
            || (is_file && required_dirs.contains(&path))
            || path
                .ancestors()
                .skip(1)
                .filter(|ancestor| !ancestor.as_os_str().is_empty())
                .any(|ancestor| entries.get(ancestor) == Some(&false));
        if entry.size() > 512 * 1024 * 1024
            || total > 2 * 1024 * 1024 * 1024
            || path.components().count() > 32
            || entries.len() >= 50_000
            || collision
        {
            return Err(refused(
                "duplicate entry or archive resource limit exceeded",
            ));
        }
        entries.insert(path.clone(), is_dir);
        for ancestor in path.ancestors().skip(1) {
            if ancestor.as_os_str().is_empty() {
                break;
            }
            required_dirs.insert(ancestor.to_path_buf());
        }
        let target = destination.join(&path);
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(|source| UpdateError::Io {
                path: target,
                source,
            })?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            let mode = if entry.header().mode().unwrap_or(0o644) & 0o111 == 0 {
                0o644
            } else {
                0o755
            };
            entry
                .unpack(&target)
                .map_err(|source| UpdateError::InvalidArchive {
                    path: archive_path.clone(),
                    reason: source.to_string(),
                })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(&target, fs::Permissions::from_mode(mode)).map_err(
                    |source| UpdateError::Io {
                        path: target,
                        source,
                    },
                )?;
            }
        }
    }
    if manual {
        let _ = single_directory(destination)?;
    }
    Ok(())
}

fn single_directory(path: &Path) -> Result<PathBuf, UpdateError> {
    let mut directories = Vec::new();
    for entry in fs::read_dir(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if entry.path().is_dir() {
            directories.push(entry.path());
        }
    }
    if directories.len() != 1 {
        return Err(refused(
            "the manual archive must contain exactly one wrapper directory",
        ));
    }
    Ok(directories.remove(0))
}

fn refused(message: impl Into<String>) -> UpdateError {
    UpdateError::BootstrapRefused(message.into())
}

fn required_root_bytes(
    managed_bytes: u64,
    existing_bytes: u64,
    destination_existed: bool,
    replace: bool,
) -> u64 {
    if !destination_existed || !replace {
        if destination_existed {
            0
        } else {
            managed_bytes
        }
    } else {
        // Repair keeps the installed tree, its journal backup and the staged replacement at once.
        existing_bytes
            .saturating_mul(2)
            .saturating_add(managed_bytes)
    }
}

fn archive_payload_bytes(archive_path: &Path) -> Result<u64, UpdateError> {
    let file = File::open(archive_path).map_err(|source| UpdateError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    let mut archive = tar::Archive::new(GzDecoder::new(file));
    let mut total = 0u64;
    let mut seen = 0usize;
    for entry in archive
        .entries()
        .map_err(|source| UpdateError::InvalidArchive {
            path: archive_path.to_path_buf(),
            reason: source.to_string(),
        })?
    {
        let entry = entry.map_err(|source| UpdateError::InvalidArchive {
            path: archive_path.to_path_buf(),
            reason: source.to_string(),
        })?;
        seen = seen.saturating_add(1);
        if seen > 50_000 {
            return Err(refused(
                "duplicate entry or archive resource limit exceeded",
            ));
        }
        let kind = entry.header().entry_type();
        if kind.is_file() {
            if entry.size() > 512 * 1024 * 1024 {
                return Err(refused(
                    "duplicate entry or archive resource limit exceeded",
                ));
            }
            total = total.saturating_add(entry.size());
            if total > 2 * 1024 * 1024 * 1024 {
                return Err(refused(
                    "duplicate entry or archive resource limit exceeded",
                ));
            }
        }
    }
    Ok(total)
}

fn accounted_bytes(path: &Path) -> Result<u64, UpdateError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(source) => {
            return Err(UpdateError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if metadata.file_type().is_symlink() || metadata.is_file() {
        return Ok(metadata.len());
    }
    if !metadata.is_dir() {
        return Ok(0);
    }
    let mut total = 0u64;
    for entry in fs::read_dir(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        total = total.saturating_add(accounted_bytes(&entry.path())?);
    }
    Ok(total)
}

fn tree_bytes(path: &Path) -> Result<u64, UpdateError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.file_type().is_symlink() {
        return Err(refused(format!(
            "refusing to account a symlinked path {}",
            path.display()
        )));
    }
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    if !metadata.is_dir() {
        return Ok(0);
    }
    let mut total = 0u64;
    for entry in fs::read_dir(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        total = total.saturating_add(tree_bytes(&entry.path())?);
    }
    Ok(total)
}

fn free_bytes(path: &Path) -> Result<u64, UpdateError> {
    let stat = rustix::fs::statvfs(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source: source.into(),
    })?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

fn desktop_command(program: impl AsRef<std::ffi::OsStr>, uid: u32, gid: u32) -> Command {
    let mut command = Command::new(program);
    // Rust attempts `setgroups(0, NULL)` before dropping uid/gid and the privileged suite checks
    // that a root child does not retain group 0. If the caller lacks CAP_SETGID Rust ignores that
    // EPERM, so this helper assumes a normal privileged installer environment; uninstall also
    // supports the explicit `runuser`/`setpriv` path for stricter group clearing.
    command
        .uid(uid)
        .gid(gid)
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    command
}

struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, UpdateError> {
        let path = std::env::temp_dir().join(format!("zerodeck-host-{}", Uuid::new_v4()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|source| UpdateError::Io {
                path: path.clone(),
                source,
            })?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ReleaseIdentity, create_data_dir, desktop_command, ensure_link_directory, extract,
        read_release_identity, repair_data_dir_owner, required_root_bytes, verify_file,
        verify_identities, write_update_env,
    };
    use crate::{HostInstallOptions, UpdateError};

    use super::write_keep_list;
    use semver::Version;
    use std::io::Write as _;
    use std::path::PathBuf;

    fn options(version: Option<&str>, build: Option<&str>) -> HostInstallOptions {
        HostInstallOptions {
            package: PathBuf::new(),
            package_sha256: String::new(),
            generation: PathBuf::new(),
            generation_sha256: String::new(),
            root: PathBuf::new(),
            controller_root: PathBuf::new(),
            systemd_dir: PathBuf::new(),
            config_dir: PathBuf::new(),
            keep_list_dir: PathBuf::new(),
            data_dir: PathBuf::new(),
            ready_url: String::new(),
            systemctl: PathBuf::new(),
            start: false,
            convert: false,
            check: true,
            expected_version: version.map(str::to_owned),
            expected_build_id: build.map(str::to_owned),
            expected_generation: None,
        }
    }

    fn identity(version: &str, build: &str) -> ReleaseIdentity {
        ReleaseIdentity::new(Version::parse(version).expect("version"), build)
    }

    #[test]
    fn duplicate_archive_paths_are_rejected_before_overwrite() {
        let work = super::WorkDir::new().expect("work");
        let path = work.path().join("duplicate.tar.gz");
        let encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&path).expect("file"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(encoder);
        for bytes in [b"a", b"b"] {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(1);
            header.set_cksum();
            builder
                .append_data(&mut header, "file", bytes.as_slice())
                .expect("entry");
        }
        builder.into_inner().expect("tar").finish().expect("gzip");
        let out = work.path().join("out");
        assert!(extract(&path, &out, false).is_err());
        assert_eq!(std::fs::read(out.join("file")).expect("first"), b"a");
    }

    #[test]
    fn equivalent_archive_paths_are_rejected_before_overwrite() {
        let work = super::WorkDir::new().expect("work");
        let path = work.path().join("equivalent.tar.gz");
        let encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&path).expect("file"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(encoder);
        for (name, bytes) in [("./file", b"a".as_slice()), ("file", b"b".as_slice())] {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(1);
            header.set_entry_type(tar::EntryType::Regular);
            header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            builder.append(&header, bytes).expect("entry");
        }
        builder.into_inner().expect("tar").finish().expect("gzip");
        let out = work.path().join("out");
        let error = extract(&path, &out, false).expect_err("equivalent paths must not overwrite");
        assert!(
            error
                .to_string()
                .contains("duplicate entry or archive resource limit exceeded"),
            "unexpected error: {error}"
        );
        assert_eq!(std::fs::read(out.join("file")).expect("first"), b"a");
    }

    #[test]
    fn archive_file_and_directory_collisions_are_rejected() {
        for entries in [
            [("a", b"file".as_slice()), ("a/b", b"child".as_slice())],
            [("a/b", b"child".as_slice()), ("a", b"file".as_slice())],
        ] {
            let work = super::WorkDir::new().expect("work");
            let path = work.path().join("collision.tar.gz");
            let encoder = flate2::write::GzEncoder::new(
                std::fs::File::create(&path).expect("file"),
                flate2::Compression::fast(),
            );
            let mut builder = tar::Builder::new(encoder);
            for (name, bytes) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_mode(0o644);
                header.set_size(bytes.len() as u64);
                header.set_entry_type(tar::EntryType::Regular);
                header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
                header.set_cksum();
                builder.append(&header, bytes).expect("entry");
            }
            builder.into_inner().expect("tar").finish().expect("gzip");
            let error = extract(&path, &work.path().join("out"), false)
                .expect_err("file/directory collision must be rejected");
            assert!(
                error
                    .to_string()
                    .contains("duplicate entry or archive resource limit exceeded"),
                "unexpected error: {error}"
            );
        }
    }

    #[test]
    fn archive_root_directory_entry_is_ignored() {
        let work = super::WorkDir::new().expect("work");
        let path = work.path().join("root-entry.tar.gz");
        let encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&path).expect("file"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(encoder);
        let mut root = tar::Header::new_gnu();
        root.set_entry_type(tar::EntryType::Directory);
        root.set_mode(0o755);
        root.set_size(0);
        root.as_mut_bytes()[..1].copy_from_slice(b".");
        root.set_cksum();
        builder.append(&root, std::io::empty()).expect("root");
        let mut file = tar::Header::new_gnu();
        file.set_entry_type(tar::EntryType::Regular);
        file.set_mode(0o644);
        file.set_size(1);
        file.as_mut_bytes()[..4].copy_from_slice(b"file");
        file.set_cksum();
        builder.append(&file, b"x".as_slice()).expect("file");
        builder.into_inner().expect("tar").finish().expect("gzip");
        let out = work.path().join("out");
        extract(&path, &out, false).expect("root directory entry is ignored");
        assert_eq!(std::fs::read(out.join("file")).expect("file"), b"x");
    }

    #[test]
    fn rejects_symlinks_in_a_release_archive() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("dir");
        let path = directory.join("bad.tar.gz");
        let encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&path).expect("file"),
            flate2::Compression::default(),
        );
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_cksum();
        builder
            .append_data(&mut header, "link", std::io::empty())
            .expect("append");
        builder.into_inner().expect("tar").finish().expect("gzip");
        let error = extract(&path, &directory.join("out"), false).expect_err("symlink");
        assert!(matches!(error, UpdateError::UnsafeArchiveEntry { .. }));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_a_sha256_mismatch() {
        let path =
            std::env::temp_dir().join(format!("zerodeck-host-digest-{}", std::process::id()));
        let mut file = std::fs::File::create(&path).expect("file");
        file.write_all(b"bytes").expect("write");
        let error = verify_file(&path, &"0".repeat(64)).expect_err("digest");
        assert!(matches!(error, UpdateError::DigestMismatch { .. }));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn mixed_manual_and_managed_identities_are_rejected() {
        let error = verify_identities(
            &identity("0.2.0", "build-a"),
            &identity("0.2.0", "build-b"),
            &options(None, None),
        )
        .expect_err("mixed identity");
        assert!(error.to_string().contains("managed archive identifies"));
    }

    #[test]
    fn descriptor_identity_must_match_both_archives() {
        let error = verify_identities(
            &identity("0.2.0", "build-a"),
            &identity("0.2.0", "build-a"),
            &options(Some("0.3.0"), None),
        )
        .expect_err("version");
        assert!(error.to_string().contains("expects version 0.3.0"));
        let error = verify_identities(
            &identity("0.2.0", "build-a"),
            &identity("0.2.0", "build-a"),
            &options(None, Some("build-b")),
        )
        .expect_err("build");
        assert!(error.to_string().contains("expects build build-b"));
    }

    #[test]
    fn update_env_preserves_installed_endpoints() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("config");
        std::fs::write(
            directory.join("update.env"),
            "ZERODECK_UPDATE_METADATA_URL=https://custom.test/channels\nZERODECK_UPDATE_TARGETS_URL=https://custom.test/releases\n",
        )
        .expect("env");
        let options = options(None, None);
        let options = HostInstallOptions {
            config_dir: directory.clone(),
            ..options
        };
        write_update_env(&options).expect("write");
        let contents = std::fs::read_to_string(directory.join("update.env")).expect("read");
        assert!(
            contents.contains("https://custom.test/channels"),
            "{contents}"
        );
        assert!(
            contents.contains("https://custom.test/releases"),
            "{contents}"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn the_atomic_update_keep_list_covers_units_config_and_polkit() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-keep-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        let mut options = options(None, None);
        options.root = directory.join("root");
        options.systemd_dir = PathBuf::from("/etc/systemd/system");
        options.config_dir = PathBuf::from("/etc/zerodeck");
        options.keep_list_dir = directory.join("keep");
        write_keep_list(&options, &options.root).expect("write");
        let contents = std::fs::read_to_string(directory.join("keep/zerodeck.conf")).expect("read");
        for expected in [
            "/etc/systemd/system/zerodeck-admin.service",
            "/etc/systemd/system/multi-user.target.wants/zerodeck.service",
            "/etc/systemd/system/timers.target.wants/zerodeck-check.timer",
            "/etc/zerodeck/**",
            "/etc/polkit-1/actions/com.zerodeck.admin.policy",
        ] {
            assert!(
                contents.contains(expected),
                "missing {expected}: {contents}"
            );
        }
        assert!(contents.contains(&format!("{}/**", options.root.display())));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    #[ignore = "requires root; run with just test-privileged"]
    fn privileged_data_dir_owner_is_repaired() {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(rustix::process::geteuid().as_raw(), 0);
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-chown-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        repair_data_dir_owner(&directory, 65_534, 65_534).expect("chown");
        let metadata = std::fs::metadata(&directory).expect("metadata");
        assert_eq!((metadata.uid(), metadata.gid()), (65_534, 65_534));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_symlinked_user_command_directory_is_refused() {
        use std::os::unix::fs::symlink;
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-link-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        let target = directory.join("target");
        std::fs::create_dir_all(&target).expect("target");
        let link = directory.join("bin");
        symlink(&target, &link).expect("link");
        assert!(ensure_link_directory(&link).is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_symlinked_plugin_data_path_is_refused() {
        use std::os::unix::fs::symlink;
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-data-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        let target = directory.join("target");
        std::fs::create_dir_all(&target).expect("target");
        let link = directory.join("link");
        symlink(&target, &link).expect("link");
        let options = options(None, None);
        let options = HostInstallOptions {
            data_dir: link,
            ..options
        };
        assert!(create_data_dir(&options).is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn ownership_repair_refuses_a_redirected_ancestor() {
        use std::os::unix::fs::symlink;
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-ancestor-{}", uuid::Uuid::new_v4()));
        let target = directory.join("target");
        std::fs::create_dir_all(target.join("plugins")).expect("target");
        let link = directory.join("redirect");
        symlink(&target, &link).expect("link");
        let error = repair_data_dir_owner(&link.join("plugins"), 65_534, 65_534)
            .expect_err("an ancestor symlink must not redirect a privileged chown");
        assert!(
            error.to_string().contains("symlink") || error.to_string().contains("unsafe"),
            "unexpected error: {error}"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn root_space_plan_accounts_for_staging_and_repair_backup() {
        assert_eq!(required_root_bytes(100, 0, false, false), 100);
        assert_eq!(required_root_bytes(100, 0, false, true), 100);
        assert_eq!(required_root_bytes(100, 80, true, false), 0);
        assert_eq!(required_root_bytes(100, 80, true, true), 260);
    }

    #[test]
    fn ownership_repair_refuses_a_final_symlink() {
        use std::os::unix::fs::symlink;
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-final-{}", uuid::Uuid::new_v4()));
        let target = directory.join("target");
        std::fs::create_dir_all(&target).expect("target");
        let link = directory.join("plugins");
        symlink(&target, &link).expect("link");
        assert!(repair_data_dir_owner(&link, 65_534, 65_534).is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    #[ignore = "requires root; run with just test-privileged"]
    fn privileged_desktop_command_clears_supplementary_groups() {
        assert_eq!(rustix::process::geteuid().as_raw(), 0);
        let output = desktop_command("/usr/bin/id", 65_534, 65_534)
            .arg("-G")
            .output()
            .expect("spawn id");
        assert!(output.status.success(), "id failed: {output:?}");
        let groups = String::from_utf8_lossy(&output.stdout);
        assert!(
            !groups.split_whitespace().any(|group| group == "0"),
            "child retained root supplementary group: {groups}"
        );
        let uid = desktop_command("/usr/bin/id", 65_534, 65_534)
            .arg("-u")
            .output()
            .expect("spawn id -u");
        assert_eq!(String::from_utf8_lossy(&uid.stdout).trim(), "65534");
    }

    #[test]
    fn release_json_is_required_in_both_archives() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-host-release-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("dir");
        assert!(read_release_identity(&directory).is_err());
        std::fs::write(
            directory.join("release.json"),
            br#"{"version":"0.2.0","build_id":""}"#,
        )
        .expect("release");
        assert!(read_release_identity(&directory).is_err());
        std::fs::write(
            directory.join("release.json"),
            br#"{"version":"0.2.0","build_id":"build-a"}"#,
        )
        .expect("release");
        assert_eq!(
            read_release_identity(&directory).expect("identity"),
            identity("0.2.0", "build-a")
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
