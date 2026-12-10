//! Native host transaction: install the controller, units, recovery binary and one managed
//! generation with backup, readiness confirmation and rollback.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};
use uuid::Uuid;
use zerodeck_platform::atomic_write_mode;

use crate::journal::RecoveryJournal;
use crate::{BootRecoveryMarker, GenerationId, GenerationStore, StateStore, UpdateError};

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
}

/// Result of a successful host transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInstallOutcome {
    pub generation: GenerationId,
    pub changed: bool,
}

const UNITS: [&str; 5] = [
    "zerodeck.service",
    "zerodeck-apply.service",
    "zerodeck-recovery.service",
    "zerodeck-check.service",
    "zerodeck-check.timer",
];

/// Runs the host transaction.
#[allow(clippy::too_many_lines)]
pub fn install_host(options: &HostInstallOptions) -> Result<HostInstallOutcome, UpdateError> {
    verify_file(&options.package, &options.package_sha256)?;
    verify_file(&options.generation, &options.generation_sha256)?;
    let generation = GenerationId::new(options.generation_sha256.clone())?;
    let work = WorkDir::new()?;
    let manual = work.path().join("manual");
    extract(&options.package, &manual, true)?;
    let wrapper = single_directory(&manual)?;
    let trusted_root = wrapper.join("trusted-root.json");
    if !trusted_root.is_file() {
        return Err(refused("the manual archive has no trusted-root.json"));
    }
    for file in [
        "bin/zerodeckctl",
        "bin/zerodeck-install",
        "bin/zerodeck-recover",
    ] {
        if !wrapper.join(file).is_file() {
            return Err(refused(format!("the manual archive has no {file}")));
        }
    }
    let existing = options.root.join("current").exists()
        || options.controller_root.join("bin/zerodeckctl").exists();
    if existing && !options.convert && !options.check {
        return Err(refused(
            "an existing installation was found; pass --convert-existing-zerodeck",
        ));
    }
    if options.check {
        return Ok(HostInstallOutcome {
            generation,
            changed: false,
        });
    }
    fs::create_dir_all(&options.root).map_err(|source| UpdateError::Io {
        path: options.root.clone(),
        source,
    })?;
    let store = GenerationStore::new(&options.root)?;
    let staging = store
        .root()
        .join("generations")
        .join(format!(".staging-{}", Uuid::new_v4()));
    extract(&options.generation, &staging, false)?;
    let layout = zerodeck_platform::GenerationLayout::open(&staging)
        .map_err(|error| refused(format!("the managed archive is invalid: {error}")))?;
    if layout.manifest().build_id.trim().is_empty() {
        return Err(refused("the managed archive has no build identity"));
    }
    let destination = store.generation_dir(&generation);
    if destination.exists() {
        let _ = fs::remove_dir_all(&staging);
    } else {
        fs::rename(&staging, &destination).map_err(|source| UpdateError::Io {
            path: destination.clone(),
            source,
        })?;
        fs::File::open(store.root())
            .and_then(|directory| directory.sync_all())
            .map_err(|source| UpdateError::Io {
                path: store.root().to_path_buf(),
                source,
            })?;
    }
    store.verify_generation(&generation)?;

    let backup = options
        .root
        .join("backup")
        .join(format!("host-{}", Uuid::new_v4()));
    fs::create_dir_all(&backup).map_err(|source| UpdateError::Io {
        path: backup.clone(),
        source,
    })?;
    let state_path = options.root.join("state/update.json");
    let journal = RecoveryJournal::begin(
        &options.root,
        Uuid::new_v4(),
        &[
            state_path.clone(),
            options.root.join("current"),
            options.controller_root.join("bin/zerodeckctl"),
            options.controller_root.join("bin/zerodeck"),
            options.systemd_dir.join("zerodeck.service"),
            options.config_dir.join("trusted-root.json"),
        ],
    )?;
    let result = install_files(
        options,
        &wrapper,
        &trusted_root,
        &generation,
        &backup,
        &state_path,
    );
    match result {
        Ok(()) => {
            let journal = journal.committing(&options.root)?;
            journal.mark_committed(&options.root)?;
            journal.finish(&options.root)?;
            Ok(HostInstallOutcome {
                generation,
                changed: true,
            })
        }
        Err(error) => {
            let _ = journal.restore(&options.root);
            let _ = restore_backup(options, &backup);
            Err(error)
        }
    }
}

#[allow(clippy::too_many_lines)]
fn install_files(
    options: &HostInstallOptions,
    wrapper: &Path,
    trusted_root: &Path,
    generation: &GenerationId,
    backup: &Path,
    state_path: &Path,
) -> Result<(), UpdateError> {
    backup_path(&options.controller_root.join("bin/zerodeckctl"), backup)?;
    for unit in UNITS {
        backup_path(&options.systemd_dir.join(unit), backup)?;
    }
    backup_path(&options.config_dir.join("trusted-root.json"), backup)?;
    backup_path(
        &options.controller_root.join("bin/zerodeck-install"),
        backup,
    )?;
    backup_path(
        &options.controller_root.join("bin/zerodeck-recover"),
        backup,
    )?;

    let controller = options.controller_root.join("bin/zerodeckctl");
    let installer = options.controller_root.join("bin/zerodeck-install");
    let recover = options.controller_root.join("bin/zerodeck-recover");
    let public = options.controller_root.join("bin/zerodeck");
    install_file(&wrapper.join("bin/zerodeckctl"), &controller, 0o755)?;
    install_file(&wrapper.join("bin/zerodeck-install"), &installer, 0o755)?;
    install_file(&wrapper.join("bin/zerodeck-recover"), &recover, 0o755)?;
    install_file(&wrapper.join("bin/zerodeck"), &public, 0o755)?;
    install_public_command(options, &public)?;
    for unit in UNITS {
        install_file(
            &wrapper.join("systemd").join(unit),
            &options.systemd_dir.join(unit),
            0o644,
        )?;
    }
    install_file(
        trusted_root,
        &options.config_dir.join("trusted-root.json"),
        0o644,
    )?;
    write_update_env(options)?;
    fs::create_dir_all(&options.keep_list_dir).map_err(|source| UpdateError::Io {
        path: options.keep_list_dir.clone(),
        source,
    })?;
    let keep_list = options.keep_list_dir.join("zerodeck.conf");
    atomic_write_mode(
        &keep_list,
        format!("{}/**\n", options.root.display()).as_bytes(),
        0o644,
    )?;
    fs::create_dir_all(&options.data_dir).map_err(|source| UpdateError::Io {
        path: options.data_dir.clone(),
        source,
    })?;
    let bin_link = options.root.join("bin/zerodeckctl");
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

    systemctl(options, &["daemon-reload"])?;
    systemctl(
        options,
        &["enable", "zerodeck-recovery.service", "zerodeck.service"],
    )?;
    if options.start {
        systemctl(options, &["start", "zerodeck.service"])?;
    }
    let controller_output = Command::new(&controller)
        .args(["--root", &options.root.display().to_string(), "bootstrap"])
        .args(["--generation", generation.as_str(), "--prepare"])
        .arg("--convert-existing-zerodeck")
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: controller.display().to_string(),
            status: source.to_string(),
        })?;
    if !controller_output.status.success() {
        return Err(refused(format!(
            "controller bootstrap prepare failed: {}",
            String::from_utf8_lossy(&controller_output.stderr).trim()
        )));
    }
    if options.start {
        wait_ready(&options.ready_url)?;
    }
    let confirm = Command::new(&controller)
        .args([
            "--root",
            &options.root.display().to_string(),
            "bootstrap",
            "--confirm",
        ])
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: controller.display().to_string(),
            status: source.to_string(),
        })?;
    if !confirm.status.success() {
        return Err(refused(format!(
            "controller bootstrap confirmation failed: {}",
            String::from_utf8_lossy(&confirm.stderr).trim()
        )));
    }
    let state = StateStore::new(state_path);
    let mut persisted = state.read()?;
    if !persisted.is_confirmed(generation) {
        return Err(refused(
            "controller did not confirm the installed generation",
        ));
    }
    let units_digest = units_digest(&wrapper.join("systemd"))?;
    let release: serde_json::Value =
        serde_json::from_slice(&fs::read(wrapper.join("release.json")).map_err(|source| {
            UpdateError::Io {
                path: wrapper.join("release.json"),
                source,
            }
        })?)?;
    let version = release
        .get("version")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| refused("the manual archive has no release version"))?;
    let version = semver::Version::parse(version)
        .map_err(|error| refused(format!("invalid host version: {error}")))?;
    let digest = GenerationId::new(sha256_path(&installer)?)?;
    persisted.host = Some(crate::HostIdentity {
        version: version.clone(),
        digest,
        units_digest,
        min_controller: version,
    });
    state.write(&persisted)?;
    BootRecoveryMarker::record(&GenerationStore::new(&options.root)?)?;
    Ok(())
}

fn install_public_command(options: &HostInstallOptions, public: &Path) -> Result<(), UpdateError> {
    let bin_dir = std::env::var("ZERODECK_BIN_DIR")
        .map_or_else(|_| PathBuf::from("/usr/local/bin"), PathBuf::from);
    if bin_dir != options.controller_root.join("bin") {
        fs::create_dir_all(&bin_dir).map_err(|source| UpdateError::Io {
            path: bin_dir.clone(),
            source,
        })?;
        let link = bin_dir.join("zerodeck");
        let _ = fs::remove_file(&link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(public, &link)
            .map_err(|source| UpdateError::Io { path: link, source })?;
    }
    if let Ok(user) = std::env::var("SUDO_USER")
        && let Ok(entry) = std::fs::read_to_string("/etc/passwd")
        && let Some(home) = entry.lines().find_map(|line| {
            let mut fields = line.split(':');
            (fields.next() == Some(user.as_str()))
                .then(|| fields.nth(4))
                .flatten()
        })
    {
        let directory = Path::new(home).join(".local/bin");
        if fs::create_dir_all(&directory).is_ok() {
            let link = directory.join("zerodeck");
            let _ = fs::remove_file(&link);
            #[cfg(unix)]
            let _ = std::os::unix::fs::symlink(public, link);
        }
    }
    Ok(())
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

fn write_update_env(options: &HostInstallOptions) -> Result<(), UpdateError> {
    fs::create_dir_all(&options.config_dir).map_err(|source| UpdateError::Io {
        path: options.config_dir.clone(),
        source,
    })?;
    let mut contents = String::new();
    for name in [
        "ZERODECK_UPDATE_METADATA_URL",
        "ZERODECK_UPDATE_TARGETS_URL",
    ] {
        if let Ok(value) = std::env::var(name) {
            let _ = writeln!(contents, "{name}={value}");
        }
    }
    let _ = writeln!(
        contents,
        "ZERODECK_UPDATE_TRUSTED_ROOT={}",
        options.config_dir.join("trusted-root.json").display()
    );
    atomic_write_mode(
        &options.config_dir.join("update.env"),
        contents.as_bytes(),
        0o644,
    )?;
    Ok(())
}

fn wait_ready(url: &str) -> Result<(), UpdateError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|source| UpdateError::ReadyHttp {
            url: url.to_owned(),
            source: Box::new(source),
        })?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if Instant::now() >= deadline {
            return Err(UpdateError::ActivationFailed(
                "the host transaction did not become ready within 60 seconds".to_owned(),
            ));
        }
        let token = client.get(format!("{url}/auth/token")).send();
        if let Ok(response) = token
            && let Ok(token) = response.text()
        {
            let token = token.trim();
            if let Ok(response) = client
                .get(format!("{url}/readyz"))
                .header("X-Decky-Auth", token)
                .send()
                && response.status().is_success()
                && let Ok(document) = response.json::<serde_json::Value>()
                && document
                    .get("python_host_ready")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
            {
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn backup_path(path: &Path, backup: &Path) -> Result<(), UpdateError> {
    if !path.exists() {
        return Ok(());
    }
    let relative = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    let destination = backup.join(relative.as_ref());
    if path.is_dir() {
        copy_tree(path, &destination)?;
    } else {
        copy_file(path, &destination)?;
    }
    Ok(())
}

fn restore_backup(options: &HostInstallOptions, backup: &Path) -> Result<(), UpdateError> {
    for (name, destination) in [
        (
            "zerodeckctl",
            options.controller_root.join("bin/zerodeckctl"),
        ),
        (
            "zerodeck-install",
            options.controller_root.join("bin/zerodeck-install"),
        ),
        (
            "zerodeck-recover",
            options.controller_root.join("bin/zerodeck-recover"),
        ),
        (
            "trusted-root.json",
            options.config_dir.join("trusted-root.json"),
        ),
    ] {
        let source = backup.join(name);
        if source.is_file() {
            copy_file(&source, &destination)?;
        }
    }
    for unit in UNITS {
        let source = backup.join(unit);
        if source.is_file() {
            copy_file(&source, &options.systemd_dir.join(unit))?;
        }
    }
    let _ = systemctl(options, &["daemon-reload"]);
    Ok(())
}

fn units_digest(directory: &Path) -> Result<String, UpdateError> {
    use sha2::Digest as _;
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
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut hasher = sha2::Sha256::new();
    for (name, bytes) in entries {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(bytes);
        hasher.update([0]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn sha256_path(path: &Path) -> Result<String, UpdateError> {
    use sha2::Digest as _;
    let bytes = fs::read(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(hex::encode(sha2::Sha256::digest(bytes)))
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

fn copy_file(from: &Path, to: &Path) -> Result<(), UpdateError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::copy(from, to).map_err(|source| UpdateError::Io {
        path: to.to_path_buf(),
        source,
    })?;
    Ok(())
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
            copy_file(&entry.path(), &destination)?;
        }
    }
    Ok(())
}

fn verify_file(path: &Path, expected: &str) -> Result<(), UpdateError> {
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
    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        return Err(UpdateError::DigestMismatch {
            expected: GenerationId::new(expected.to_owned())?,
            actual,
        });
    }
    Ok(())
}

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
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(UpdateError::UnsafeArchiveEntry {
                path: entry
                    .path()
                    .map_or_else(|_| "?".into(), |p| p.display().to_string()),
                reason: "links and special files are not allowed".to_owned(),
            });
        }
        let path = entry
            .path()
            .map_err(|source| UpdateError::InvalidArchive {
                path: archive_path.clone(),
                reason: source.to_string(),
            })?
            .into_owned();
        if path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(UpdateError::UnsafeArchiveEntry {
                path: path.display().to_string(),
                reason: "archive path escapes its root".to_owned(),
            });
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
            let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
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

struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, UpdateError> {
        let path = std::env::temp_dir().join(format!("zerodeck-host-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).map_err(|source| UpdateError::Io {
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
    use super::{extract, verify_file};
    use crate::UpdateError;
    use std::io::Write as _;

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
}
