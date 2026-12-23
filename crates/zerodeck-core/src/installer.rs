use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use reqwest::Method;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tracing::warn;
use url::Url;
use uuid::Uuid;
use zerodeck_platform::{PlatformError, PlatformPaths, SafePath, SafePathSet, atomic_write};
use zerodeck_protocol::{PackageManifest, PluginManifest};

use crate::blocking::run_blocking;
use crate::discovery::PLUGIN_REVISION_FILE;
use crate::{
    CheckedHttpClient, CoreError, DEFAULT_MAX_REDIRECTS, ExtractLimits, InstallSource,
    extract_zip_safely_from_reader, send_checked_request, verify_sha256_digest,
    verify_sha256_policy,
};

/// Default maximum compressed plugin ZIP archive size accepted by the installer (128 MiB).
pub const DEFAULT_MAX_ZIP_DOWNLOAD_BYTES: usize = 128 * 1024 * 1024;

/// Default maximum size of a single `remote_binary` download (256 MiB).
pub const DEFAULT_MAX_REMOTE_BINARY_BYTES: usize = 256 * 1024 * 1024;

/// Source of a plugin archive to stage and install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallPluginSource {
    /// Download ZIP archive over HTTP/HTTPS subject to SSRF and SHA-256 policy.
    RemoteZip { url: String, sha256: Option<String> },
    /// Load ZIP archive from a local path inside [`PlatformPaths::filepicker_roots`].
    LocalZip {
        path: PathBuf,
        sha256: Option<String>,
        user_confirmed: bool,
    },
}

/// Request parameters for staging a plugin archive via [`prepare_staged_plugin`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPluginRequest {
    pub source: InstallPluginSource,
    pub directory_hint: Option<String>,
    pub expected_name: Option<String>,
    pub expected_version: Option<String>,
}

/// Summary returned after committing a staged plugin installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallOutcome {
    pub name: String,
    pub directory: String,
    pub version: Option<String>,
    pub sha256: String,
    pub replaced_existing: bool,
}

/// Resource bounds enforced by [`prepare_staged_plugin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallerLimits {
    pub max_zip_download_bytes: usize,
    pub max_remote_binary_bytes: usize,
    pub max_redirects: usize,
}

impl Default for InstallerLimits {
    fn default() -> Self {
        Self {
            max_zip_download_bytes: DEFAULT_MAX_ZIP_DOWNLOAD_BYTES,
            max_remote_binary_bytes: DEFAULT_MAX_REMOTE_BINARY_BYTES,
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }
}

/// Fully validated, extracted, and `remote_binary`-populated plugin waiting to be swapped into
/// `plugins/<directory>` by [`commit_staged_plugin`].
///
/// Dropping an uncommitted [`StagedPluginInstall`] automatically removes its staging directory.
#[derive(Debug)]
pub struct StagedPluginInstall {
    manifest: PluginManifest,
    package: Option<PackageManifest>,
    zip_sha256: String,
    wrapper_dir: Option<String>,
    directory_hint: Option<String>,
    staging_root: PathBuf,
    plugin_stage_dir: PathBuf,
    committed: bool,
}

impl StagedPluginInstall {
    /// Parsed `plugin.json` manifest of the staged plugin.
    #[must_use]
    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    /// Optional parsed `package.json` manifest of the staged plugin.
    #[must_use]
    pub fn package(&self) -> Option<&PackageManifest> {
        self.package.as_ref()
    }

    /// Lowercase hex SHA-256 digest of the source plugin ZIP archive.
    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.zip_sha256
    }

    /// Single top-level archive wrapper directory unwrapped during staging, if any.
    #[must_use]
    pub fn wrapper_dir(&self) -> Option<&str> {
        self.wrapper_dir.as_deref()
    }

    /// Derives a sanitized default plugin directory name from `directory_hint` (when present),
    /// otherwise the unwrapped single top-level folder name, otherwise `manifest.name`.
    #[must_use]
    pub fn suggested_directory(&self) -> String {
        if let Some(hint) = self.directory_hint.as_deref() {
            return sanitize_directory_name(hint);
        }
        if let Some(wrapper) = self.wrapper_dir.as_deref() {
            return sanitize_directory_name(wrapper);
        }
        sanitize_directory_name(&self.manifest.name)
    }
}

impl Drop for StagedPluginInstall {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_dir_all(&self.staging_root);
        }
    }
}

#[derive(Debug)]
struct StagingDirGuard {
    path: PathBuf,
    active: bool,
}

impl StagingDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallTypeHint {
    Any,
    Remote,
    Local,
}

/// Parses a Decky/ZeroDeck install source string (`http(s)://`, `file://`, or local filesystem
/// path) alongside optional `install_type` (`"remote"`, `"local"`, or Decky `InstallType` codes
/// `0`/`1`/`2`).
pub fn parse_install_source(
    url_or_path: &str,
    sha256: Option<String>,
    install_type: Option<&Value>,
    user_confirmed: bool,
) -> Result<InstallPluginSource, CoreError> {
    let raw = url_or_path.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Err(CoreError::InvalidInstallSource(
            "install source must not be empty or contain null bytes".to_owned(),
        ));
    }

    let hint = parse_install_type_hint(install_type)?;

    if let Ok(parsed) = Url::parse(raw) {
        return match parsed.scheme() {
            "http" | "https" => {
                if hint == InstallTypeHint::Local {
                    return Err(CoreError::InvalidInstallSource(
                        "remote HTTP(S) URL cannot be used with `local` install_type".to_owned(),
                    ));
                }
                Ok(InstallPluginSource::RemoteZip {
                    url: raw.to_owned(),
                    sha256,
                })
            }
            "file" => {
                if hint == InstallTypeHint::Remote {
                    return Err(CoreError::InvalidInstallSource(
                        "file:// URI cannot be used with `remote` install_type".to_owned(),
                    ));
                }
                let path = parsed.to_file_path().map_err(|()| {
                    CoreError::InvalidInstallSource(format!("invalid file:// URI `{raw}`"))
                })?;
                if path_contains_nul(&path) {
                    return Err(CoreError::InvalidInstallSource(
                        "file:// URI resolves to a path containing null bytes".to_owned(),
                    ));
                }
                Ok(InstallPluginSource::LocalZip {
                    path,
                    sha256,
                    user_confirmed,
                })
            }
            scheme if scheme.len() > 1 => Err(CoreError::InvalidInstallSource(format!(
                "unsupported install URI scheme `{scheme}`"
            ))),
            _ => parse_bare_local_path(raw, sha256, hint, user_confirmed),
        };
    }

    if raw.contains("://") {
        return Err(CoreError::InvalidInstallSource(format!(
            "malformed install URI `{raw}`"
        )));
    }

    parse_bare_local_path(raw, sha256, hint, user_confirmed)
}

fn parse_install_type_hint(install_type: Option<&Value>) -> Result<InstallTypeHint, CoreError> {
    match install_type {
        None | Some(Value::Null) => Ok(InstallTypeHint::Any),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "remote" => Ok(InstallTypeHint::Remote),
            "local" => Ok(InstallTypeHint::Local),
            other => Err(CoreError::InvalidInstallSource(format!(
                "unsupported install_type `{other}`"
            ))),
        },
        Some(Value::Number(num)) => match num.as_u64() {
            Some(0..=2) => Ok(InstallTypeHint::Any),
            _ => Err(CoreError::InvalidInstallSource(format!(
                "unsupported Decky InstallType code `{num}`"
            ))),
        },
        Some(other) => Err(CoreError::InvalidInstallSource(format!(
            "invalid install_type value `{other}`"
        ))),
    }
}

fn parse_bare_local_path(
    raw: &str,
    sha256: Option<String>,
    hint: InstallTypeHint,
    user_confirmed: bool,
) -> Result<InstallPluginSource, CoreError> {
    if hint == InstallTypeHint::Remote {
        return Err(CoreError::InvalidInstallSource(
            "local filesystem path cannot be used with `remote` install_type".to_owned(),
        ));
    }
    Ok(InstallPluginSource::LocalZip {
        path: PathBuf::from(raw),
        sha256,
        user_confirmed,
    })
}

fn path_contains_nul(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().contains(&0)
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().contains('\0')
    }
}

/// Sanitizes an arbitrary label into a safe directory name inside `plugins/`.
///
/// Guarantees only ASCII alphanumeric characters plus `-`, `_`, and `.` are kept, no `..`
/// sequences or path separators appear, the result never starts with `.`, and the returned string
/// is never empty.
#[must_use]
pub fn sanitize_directory_name(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut prev_dot = false;
    let mut prev_dash = false;

    for ch in raw.chars() {
        if ch == '.' {
            if !prev_dot {
                cleaned.push('.');
                prev_dot = true;
            }
            prev_dash = false;
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            cleaned.push(ch);
            prev_dot = false;
            prev_dash = false;
        } else if !prev_dash {
            cleaned.push('-');
            prev_dash = true;
            prev_dot = false;
        }
    }

    let trimmed = cleaned.trim_matches(['.', '-', '_']);
    if trimmed.is_empty() {
        "plugin".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Fetches, verifies, extracts, unwraps, and populates any `remote_binary` assets into an isolated
/// staging directory inside `paths.plugins_dir()`.
///
/// Never mutates an existing plugin installation; callers finalize the installation with
/// [`commit_staged_plugin`]. Any failure leaves no staging leftovers on disk.
pub async fn prepare_staged_plugin(
    paths: &PlatformPaths,
    client: &CheckedHttpClient,
    limits: &InstallerLimits,
    req: &InstallPluginRequest,
    allow_unverified: bool,
) -> Result<StagedPluginInstall, CoreError> {
    let directory_hint = normalize_directory_hint(req.directory_hint.as_deref())?;

    let archive =
        fetch_and_verify_archive(paths, client, limits, &req.source, allow_unverified).await?;
    let VerifiedArchive {
        file,
        sha256: zip_sha256,
        cleanup,
    } = archive;

    let plugins_dir = paths.plugins_dir();
    let expected_name = req.expected_name.clone();
    let expected_version = req.expected_version.clone();
    let (staging_root, plugin_stage_dir, wrapper_dir, manifest, package, mut guard) =
        run_blocking(move || {
            let result = extract_into_staging_from_file(
                &plugins_dir,
                file,
                expected_name.as_deref(),
                expected_version.as_deref(),
            );
            // Remove a temporary download even when extraction fails.
            drop(cleanup);
            result
        })
        .await?;

    if let Some(pkg) = package.as_ref()
        && !pkg.remote_binary.is_empty()
    {
        stage_remote_binaries(
            &plugin_stage_dir,
            &pkg.remote_binary,
            client,
            limits,
            allow_unverified,
        )
        .await?;
    }

    guard.disarm();
    Ok(StagedPluginInstall {
        manifest,
        package,
        zip_sha256,
        wrapper_dir,
        directory_hint,
        staging_root,
        plugin_stage_dir,
        committed: false,
    })
}

/// Stages an already-verified local archive inside `plugins_dir`, for [`commit_staged_plugin`].
///
/// This is the administrative half of an offline install: the caller reads and verifies the local
/// file before calling, so there is no download, URL policy or filepicker jail involved. Everything
/// after that is the normal pipeline, including wrapper unwrapping, `plugin.json`/`package.json`
/// validation, the staging layout and the atomic swap, so an adopted tree is loadable exactly like
/// an installed one. Archives declaring `remote_binary` assets are refused because staging them
/// needs network access; the operator can repack the plugin instead of getting a partial install.
pub fn stage_local_archive(
    plugins_dir: &Path,
    zip_bytes: &[u8],
    expected_name: &str,
) -> Result<StagedPluginInstall, CoreError> {
    let (staging_root, plugin_stage_dir, wrapper_dir, manifest, package, mut guard) =
        extract_into_staging(plugins_dir, zip_bytes, Some(expected_name), None)?;
    if package
        .as_ref()
        .is_some_and(|package| !package.remote_binary.is_empty())
    {
        // Returning here drops the armed guard, which removes the staging tree.
        return Err(CoreError::InvalidInstallSource(
            "offline archives with remote_binary assets are not supported".to_owned(),
        ));
    }
    guard.disarm();
    Ok(StagedPluginInstall {
        manifest,
        package,
        zip_sha256: hex::encode(Sha256::digest(zip_bytes)),
        wrapper_dir,
        directory_hint: None,
        staging_root,
        plugin_stage_dir,
        committed: false,
    })
}

/// Staging directory, unwrapped plugin directory, wrapper folder, manifests, and the guard that
/// removes the staging directory unless disarmed.
type ExtractedStaging = (
    PathBuf,
    PathBuf,
    Option<String>,
    PluginManifest,
    Option<PackageManifest>,
    StagingDirGuard,
);

/// Blocking half of [`prepare_staged_plugin`]: creates the staging directory, extracts and
/// unwraps the archive, and validates the manifests.
fn extract_into_staging(
    plugins_dir: &Path,
    zip_bytes: &[u8],
    expected_name: Option<&str>,
    expected_version: Option<&str>,
) -> Result<ExtractedStaging, CoreError> {
    extract_into_staging_with(
        plugins_dir,
        Cursor::new(zip_bytes),
        expected_name,
        expected_version,
    )
}

/// Streaming half of [`prepare_staged_plugin`]: extracts a verified archive from its open file.
fn extract_into_staging_from_file(
    plugins_dir: &Path,
    file: File,
    expected_name: Option<&str>,
    expected_version: Option<&str>,
) -> Result<ExtractedStaging, CoreError> {
    extract_into_staging_with(plugins_dir, file, expected_name, expected_version)
}

fn extract_into_staging_with<R: Read + Seek>(
    plugins_dir: &Path,
    reader: R,
    expected_name: Option<&str>,
    expected_version: Option<&str>,
) -> Result<ExtractedStaging, CoreError> {
    ensure_dir_0755(plugins_dir)?;
    let canonical_plugins_dir = fs::canonicalize(plugins_dir).map_err(|source| CoreError::Io {
        path: plugins_dir.to_path_buf(),
        source,
    })?;
    let staging_root = canonical_plugins_dir.join(format!(".{}.extract-staging", Uuid::new_v4()));
    fs::create_dir(&staging_root).map_err(|source| CoreError::Io {
        path: staging_root.clone(),
        source,
    })?;
    set_dir_permissions(&staging_root)?;
    let guard = StagingDirGuard::new(staging_root.clone());

    let raw_dir = staging_root.join("raw");
    extract_zip_safely_from_reader(reader, &raw_dir, &ExtractLimits::default())?;

    let plugin_stage_dir = staging_root.join("plugin");
    let wrapper_dir = unwrap_extracted_plugin(&raw_dir, &plugin_stage_dir)?;
    set_dir_permissions(&plugin_stage_dir)?;

    let (manifest, package) =
        read_and_validate_manifests(&plugin_stage_dir, expected_name, expected_version)?;
    Ok((
        staging_root,
        plugin_stage_dir,
        wrapper_dir,
        manifest,
        package,
        guard,
    ))
}

/// Atomically moves a [`StagedPluginInstall`] into `target_dir`, parking and restoring any
/// existing installation if replacement fails.
///
/// The replaced tree is deleted only after the swap succeeds. Callers that must confirm the new
/// plugin at runtime use [`commit_staged_plugin_keeping_previous`] instead.
///
/// # Errors
/// Returns [`CoreError::Io`] when the target directory cannot be prepared or swapped, and
/// [`CoreError::InvalidInstallSource`] for an unusable target name.
pub fn commit_staged_plugin(
    staged: StagedPluginInstall,
    target_dir: &Path,
) -> Result<InstallOutcome, CoreError> {
    let (outcome, pending) = commit_staged_plugin_keeping_previous(staged, target_dir)?;
    pending.confirm()?;
    Ok(outcome)
}

const INSTALL_JOURNAL_PREFIX: &str = ".zerodeck-install-";
const INSTALL_JOURNAL_SUFFIX: &str = ".json";
const INSTALL_JOURNAL_SCHEMA: u32 = 1;
const INSTALL_ID_FILE: &str = ".zerodeck-install-id";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum InstallJournalState {
    /// The journal exists, but the swap may not have started or completed.
    Prepared,
    /// The candidate is in place and has not been confirmed by a ready worker.
    Published,
    /// The candidate was confirmed; only cleanup remains.
    Confirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct InstallJournal {
    schema: u32,
    directory: String,
    candidate_revision: String,
    install_id: String,
    previous: Option<String>,
    state: InstallJournalState,
}

fn install_journal_path(plugins_dir: &Path, directory: &str) -> PathBuf {
    plugins_dir.join(format!(
        "{INSTALL_JOURNAL_PREFIX}{directory}{INSTALL_JOURNAL_SUFFIX}"
    ))
}

fn write_install_journal(path: &Path, journal: &InstallJournal) -> Result<(), CoreError> {
    let mut bytes =
        serde_json::to_vec_pretty(journal).map_err(|source| CoreError::InstallJournal {
            path: path.to_path_buf(),
            source,
        })?;
    bytes.push(b'\n');
    atomic_write(path, &bytes)?;
    Ok(())
}

fn read_install_journal(path: &Path) -> Result<InstallJournal, CoreError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return Err(CoreError::AmbiguousPluginInstall {
            directory: path
                .file_stem()
                .map_or_default(|name| name.to_string_lossy().into_owned()),
            reason: "installation journal is not a regular file or is too large".to_owned(),
        });
    }
    let bytes = fs::read(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let journal: InstallJournal =
        serde_json::from_slice(&bytes).map_err(|source| CoreError::InstallJournal {
            path: path.to_path_buf(),
            source,
        })?;
    if journal.schema != INSTALL_JOURNAL_SCHEMA {
        return Err(CoreError::AmbiguousPluginInstall {
            directory: journal.directory,
            reason: format!("unsupported journal schema {}", journal.schema),
        });
    }
    validate_journal(&journal)?;
    Ok(journal)
}

fn validate_journal(journal: &InstallJournal) -> Result<(), CoreError> {
    let ambiguous = |reason: String| CoreError::AmbiguousPluginInstall {
        directory: journal.directory.clone(),
        reason,
    };
    let mut components = Path::new(&journal.directory).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) || journal.directory.starts_with('.')
        || journal.directory.contains('/')
        || journal.directory.contains('\\')
        || journal.directory.contains('\0')
    {
        return Err(ambiguous(format!(
            "unsafe journal directory `{}`",
            journal.directory
        )));
    }
    if journal.candidate_revision.is_empty() || journal.candidate_revision.len() > 128 {
        return Err(ambiguous(
            "journal candidate revision is empty or too long".to_owned(),
        ));
    }
    if journal.install_id.is_empty() || journal.install_id.len() > 64 {
        return Err(ambiguous(
            "journal install identity is empty or too long".to_owned(),
        ));
    }
    if let Some(previous) = &journal.previous {
        let expected_prefix = format!(".{}.previous-", journal.directory);
        let mut components = Path::new(previous).components();
        if !matches!(
            (components.next(), components.next()),
            (Some(Component::Normal(_)), None)
        ) || !previous.starts_with(&expected_prefix)
            || previous.contains('/')
            || previous.contains('\\')
            || previous.contains('\0')
        {
            return Err(ambiguous(format!("unsafe parked tree name `{previous}`")));
        }
    }
    Ok(())
}

/// Removes the journal and parked trees that belong to `directory`.
///
/// Uninstall calls this before deleting the target so a later startup cannot restore a plugin the
/// user removed. Errors are returned rather than ignored: leaving recoverable state behind would
/// resurrect the plugin.
pub(crate) fn remove_plugin_install_state(
    plugins_dir: &Path,
    directory: &str,
) -> Result<(), CoreError> {
    remove_file_if_exists(&install_journal_path(plugins_dir, directory))?;
    let prefix = format!(".{directory}.previous-");
    for entry in fs::read_dir(plugins_dir).map_err(|source| CoreError::Io {
        path: plugins_dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: plugins_dir.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) {
            remove_tree(&entry.path())?;
        }
    }
    Ok(())
}

fn read_target_install_id(target: &Path) -> Result<Option<String>, CoreError> {
    let path = target.join(INSTALL_ID_FILE);
    match fs::read_to_string(&path) {
        Ok(raw) => {
            let install_id = raw.trim();
            if install_id.is_empty() {
                Ok(None)
            } else {
                Ok(Some(install_id.to_owned()))
            }
        }
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(CoreError::Io { path, source }),
    }
}

fn remove_file_if_exists(path: &Path) -> Result<(), CoreError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// A committed replacement whose previous tree stays parked until the caller decides.
///
/// [`PendingReplacement::confirm`] records the confirmation durably, then discards the parked
/// tree. [`PendingReplacement::rollback`] restores it, removing the tree that replaced it.
///
/// Dropping an unfinalized replacement attempts a best-effort rollback, so an early return cannot
/// leave an unconfirmed candidate installed without a durable recovery record.
#[derive(Debug)]
pub struct PendingReplacement {
    target: PathBuf,
    previous: Option<PathBuf>,
    journal_path: PathBuf,
    directory: String,
    candidate_revision: String,
    install_id: String,
    finalized: bool,
}

impl PendingReplacement {
    /// Parked previous tree, when an installed plugin was replaced.
    #[must_use]
    pub fn previous(&self) -> Option<&Path> {
        self.previous.as_deref()
    }

    /// Discards the parked previous tree after the installed plugin is confirmed.
    ///
    /// The confirmation is written before cleanup, so a crash during cleanup leaves a durable
    /// record that startup recovery finishes instead of rolling the confirmed plugin back.
    ///
    /// Once the durable `confirmed` journal has been written, the installation is committed:
    /// cleanup failures are logged and left in the journal for idempotent startup reconciliation
    /// instead of being reported as a failed install.
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] or [`CoreError::Platform`] only when the confirmation journal
    /// itself cannot be written. The caller's pending replacement then still rolls back.
    pub fn confirm(mut self) -> Result<(), CoreError> {
        self.finalized = true;
        if let Err(err) = write_install_journal(
            &self.journal_path,
            &InstallJournal {
                schema: INSTALL_JOURNAL_SCHEMA,
                directory: self.directory.clone(),
                candidate_revision: self.candidate_revision.clone(),
                install_id: self.install_id.clone(),
                previous: self
                    .previous
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned()),
                state: InstallJournalState::Confirmed,
            },
        ) {
            // The durable state still says unconfirmed. Let Drop restore the previous tree instead
            // of reporting a successful install whose next boot would silently undo it.
            self.finalized = false;
            return Err(err);
        }
        if let Err(err) = self.cleanup_confirmed() {
            warn!(
                error = %err,
                target = %self.target.display(),
                "confirmed plugin replacement cleanup is pending; startup recovery will retry"
            );
        }
        Ok(())
    }

    fn cleanup_confirmed(&self) -> Result<(), CoreError> {
        if let Some(previous) = &self.previous {
            remove_tree(previous)?;
        }
        remove_file_if_exists(&self.journal_path)
    }

    /// Restores the parked previous tree and removes the installed tree that replaced it.
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] when either tree cannot be moved. The journal stays in place so a
    /// later startup recovery can retry.
    pub fn rollback(mut self) -> Result<(), CoreError> {
        self.finalized = true;
        rollback_unconfirmed(
            &self.target,
            self.previous.as_deref(),
            &self.install_id,
            InstallJournalState::Published,
            &self.directory,
            &self.journal_path,
        )
    }
}

impl Drop for PendingReplacement {
    fn drop(&mut self) {
        if self.finalized {
            return;
        }
        if let Err(err) = rollback_unconfirmed(
            &self.target,
            self.previous.as_deref(),
            &self.install_id,
            InstallJournalState::Published,
            &self.directory,
            &self.journal_path,
        ) {
            warn!(
                error = %err,
                target = %self.target.display(),
                "failed to roll back an unfinalized plugin replacement; startup recovery will retry"
            );
        }
    }
}

/// Commits a staged plugin and keeps the replaced tree parked until the caller confirms it.
///
/// The installed tree records its artifact identity in `.zerodeck-revision`, so a reinstall of the
/// same version is still a distinct generation for the frontend.
///
/// # Errors
/// Returns the same errors as [`commit_staged_plugin`].
pub fn commit_staged_plugin_keeping_previous(
    mut staged: StagedPluginInstall,
    target_dir: &Path,
) -> Result<(InstallOutcome, PendingReplacement), CoreError> {
    let (parent, dir_name) = split_target_dir(target_dir)?;
    ensure_dir_0755(&parent)?;
    let canonical_parent = fs::canonicalize(&parent).map_err(|source| CoreError::Io {
        path: parent,
        source,
    })?;
    let final_dest = canonical_parent.join(&dir_name);
    let journal_path = install_journal_path(&canonical_parent, &dir_name);
    if journal_path.exists() {
        return Err(CoreError::AmbiguousPluginInstall {
            directory: dir_name,
            reason: "an earlier installation journal was not reconciled".to_owned(),
        });
    }

    set_dir_permissions(&staged.plugin_stage_dir)?;
    write_revision(&staged.plugin_stage_dir, &staged.zip_sha256)?;
    let install_id = Uuid::new_v4().to_string();
    write_install_identity(&staged.plugin_stage_dir, &install_id)?;
    sync_tree(&staged.plugin_stage_dir)?;

    let existing = match fs::symlink_metadata(&final_dest) {
        Ok(_) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(CoreError::Io {
                path: final_dest,
                source,
            });
        }
    };
    let backup =
        existing.then(|| canonical_parent.join(format!(".{dir_name}.previous-{}", Uuid::new_v4())));
    let journal = InstallJournal {
        schema: INSTALL_JOURNAL_SCHEMA,
        directory: dir_name.clone(),
        candidate_revision: staged.zip_sha256.clone(),
        install_id: install_id.clone(),
        previous: backup
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned()),
        state: InstallJournalState::Prepared,
    };
    write_install_journal(&journal_path, &journal)?;

    let swapped = swap_staged_into_place(&staged.plugin_stage_dir, &final_dest, backup.as_deref());
    let previous = match swapped {
        Ok(previous) => previous,
        Err(err) => {
            let _ = remove_file_if_exists(&journal_path);
            return Err(err);
        }
    };
    staged.committed = true;

    if let Err(err) = write_install_journal(
        &journal_path,
        &InstallJournal {
            state: InstallJournalState::Published,
            ..journal
        },
    ) {
        // The candidate is in place but its publication was not recorded. Roll it back now; if
        // that also fails, the prepared journal remains for startup recovery.
        let _ = rollback_unconfirmed(
            &final_dest,
            previous.as_deref(),
            &install_id,
            InstallJournalState::Prepared,
            &dir_name,
            &journal_path,
        );
        return Err(err);
    }

    if let Err(err) = fs::remove_dir_all(&staged.staging_root) {
        warn!(
            path = %staged.staging_root.display(),
            error = %err,
            "failed to remove empty staging root after commit"
        );
    }

    let outcome = InstallOutcome {
        name: staged.manifest.name.clone(),
        directory: dir_name.clone(),
        version: staged.package.as_ref().and_then(|pkg| pkg.version.clone()),
        sha256: staged.zip_sha256.clone(),
        replaced_existing: previous.is_some(),
    };
    Ok((
        outcome,
        PendingReplacement {
            target: final_dest,
            previous,
            journal_path,
            directory: dir_name,
            candidate_revision: staged.zip_sha256.clone(),
            install_id,
            finalized: false,
        },
    ))
}

/// Restores or finishes trees parked by an interrupted plugin replacement.
///
/// A durable journal is written before the target is moved and is updated after the candidate is
/// published. Startup recovery therefore knows whether a present target is an unconfirmed
/// candidate or the last confirmed installation, instead of treating existence as confirmation.
///
/// Legacy parked trees without a journal are restored only when the target is absent and exactly
/// one backup exists. A backup beside a present target is ambiguous, so it is preserved and
/// reported rather than deleted.
///
/// # Errors
/// Returns [`CoreError::Io`] when the plugins directory cannot be read or a tree cannot be moved,
/// and [`CoreError::AmbiguousPluginInstall`] when recovery cannot prove which version is valid.
pub fn reconcile_plugin_installations(plugins_dir: &Path) -> Result<(), CoreError> {
    if !plugins_dir.exists() {
        return Ok(());
    }

    let mut journals: Vec<PathBuf> = Vec::new();
    let mut parked: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut staging: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(plugins_dir).map_err(|source| CoreError::Io {
        path: plugins_dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: plugins_dir.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(INSTALL_JOURNAL_PREFIX) && name.ends_with(INSTALL_JOURNAL_SUFFIX) {
            journals.push(entry.path());
            continue;
        }
        let Some(hidden) = name.strip_prefix('.') else {
            continue;
        };
        if let Some((directory, _)) = hidden.split_once(".previous-") {
            parked
                .entry(directory.to_owned())
                .or_default()
                .push(entry.path());
        } else if hidden.ends_with(".extract-staging") {
            staging.push(entry.path());
        } else if hidden.starts_with("download-")
            && std::path::Path::new(hidden)
                .extension()
                .is_some_and(|ext| ext == "zip")
        {
            // A streamed download interrupted by a crash; no install will ever consume it.
            let _ = remove_tree(&entry.path());
        }
    }

    journals.sort();
    let mut referenced_backups = std::collections::HashSet::new();
    for journal_path in journals {
        let journal = read_install_journal(&journal_path)?;
        if let Some(previous) = &journal.previous {
            referenced_backups.insert(previous.clone());
        }
        reconcile_journal(plugins_dir, &journal_path, &journal)?;
    }

    // An interrupted extraction only wastes space; discovery already ignores hidden directories.
    for path in staging {
        let _ = remove_tree(&path);
    }

    let mut directories: Vec<(String, Vec<PathBuf>)> = parked.into_iter().collect();
    directories.sort_by(|a, b| a.0.cmp(&b.0));
    for (directory, backups) in directories {
        let backups: Vec<PathBuf> = backups
            .into_iter()
            .filter(|backup| {
                backup.file_name().is_none_or(|name| {
                    !referenced_backups.contains(&name.to_string_lossy().into_owned())
                })
            })
            .collect();
        if backups.is_empty() {
            continue;
        }
        let target = plugins_dir.join(&directory);
        if target.exists() {
            warn!(
                directory = %directory,
                count = backups.len(),
                "a parked plugin tree exists beside an installed target without a journal; \
                 preserving it for an administrator"
            );
            continue;
        }
        if let [backup] = backups.as_slice() {
            fs::rename(backup, &target).map_err(|source| CoreError::Io {
                path: target.clone(),
                source,
            })?;
        } else {
            warn!(
                directory = %directory,
                count = backups.len(),
                "several interrupted plugin replacements are pending; leaving them for an administrator"
            );
        }
    }
    Ok(())
}

fn reconcile_journal(
    plugins_dir: &Path,
    journal_path: &Path,
    journal: &InstallJournal,
) -> Result<(), CoreError> {
    let target = plugins_dir.join(&journal.directory);
    let previous = journal.previous.as_ref().map(|name| plugins_dir.join(name));
    match journal.state {
        InstallJournalState::Confirmed => {
            // Cleanup failure is not ambiguity: the installed tree is already confirmed. Keep the
            // journal so a later startup retries, but never make the daemon unbootable for it.
            if let Some(previous) = previous
                && let Err(err) = remove_tree(&previous)
            {
                warn!(path = %previous.display(), error = %err, "failed to clean up a confirmed plugin replacement");
                return Ok(());
            }
            if let Err(err) = remove_file_if_exists(journal_path) {
                warn!(path = %journal_path.display(), error = %err, "failed to remove a confirmed plugin install journal");
            }
            Ok(())
        }
        InstallJournalState::Prepared | InstallJournalState::Published => rollback_unconfirmed(
            &target,
            previous.as_deref(),
            &journal.install_id,
            journal.state,
            &journal.directory,
            journal_path,
        ),
    }
}

/// Restores the last confirmed tree for an unconfirmed candidate.
///
/// The candidate is removed only when its unique install marker proves it is the tree this journal
/// installed. A `prepared` journal whose swap never started leaves the old tree in place; a
/// `published` journal with a missing or mismatched marker is ambiguous and stops startup.
fn rollback_unconfirmed(
    target: &Path,
    previous: Option<&Path>,
    install_id: &str,
    state: InstallJournalState,
    directory: &str,
    journal_path: &Path,
) -> Result<(), CoreError> {
    let exists = |path: &Path| match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
    };
    let target_exists = exists(target)?;
    let previous_exists = match previous {
        Some(path) => exists(path)?,
        None => false,
    };
    let target_identity = if target_exists {
        read_target_install_id(target)?
    } else {
        None
    };
    let ambiguous = |reason: &str| CoreError::AmbiguousPluginInstall {
        directory: directory.to_owned(),
        reason: reason.to_owned(),
    };

    if previous_exists {
        if target_exists {
            match target_identity.as_deref() {
                Some(id) if id == install_id => remove_tree(target)?,
                Some(id) => {
                    return Err(ambiguous(&format!(
                        "target install identity `{id}` does not match the unconfirmed candidate"
                    )));
                }
                None => {
                    return Err(ambiguous(
                        "target has no install identity beside a parked previous tree",
                    ));
                }
            }
        }
        let previous = previous.expect("previous_exists implies a path");
        fs::rename(previous, target).map_err(|source| CoreError::Io {
            path: target.to_path_buf(),
            source,
        })?;
        return remove_file_if_exists(journal_path);
    }

    if let Some(_previous) = previous {
        // The journal expected a parked tree but it is gone.
        if !target_exists {
            return Err(ambiguous(
                "the target and the parked previous tree are both missing",
            ));
        }
        match target_identity.as_deref() {
            // The swap completed but its backup vanished: never promote the candidate.
            Some(id) if id == install_id => {
                return Err(ambiguous(
                    "the parked previous tree is missing beside an unconfirmed candidate",
                ));
            }
            // The swap never started (prepared state, target still the old tree). The old tree
            // has no install marker, or a different one; it is not ours to delete.
            _ if state == InstallJournalState::Prepared => {
                return remove_file_if_exists(journal_path);
            }
            _ => {
                return Err(ambiguous(
                    "the parked previous tree is missing and the target is not the candidate",
                ));
            }
        }
    }

    // First install: there was never a previous tree.
    if target_exists {
        match target_identity.as_deref() {
            Some(id) if id == install_id => remove_tree(target)?,
            Some(id) => {
                return Err(ambiguous(&format!(
                    "target install identity `{id}` does not match the unconfirmed first install"
                )));
            }
            None => {
                // A published first install with no marker cannot be proven to be the candidate.
                // A prepared journal with an unrelated target is also not ours to delete.
                return Err(ambiguous(
                    "target has no install identity for an unconfirmed first install",
                ));
            }
        }
    } else if state == InstallJournalState::Published {
        return Err(ambiguous(
            "the published candidate is missing and no previous tree exists",
        ));
    }
    remove_file_if_exists(journal_path)
}

/// Writes the artifact identity recorded alongside an installed plugin.
fn write_revision(plugin_dir: &Path, revision: &str) -> Result<(), CoreError> {
    let path = plugin_dir.join(PLUGIN_REVISION_FILE);
    atomic_write(&path, format!("{revision}\n").as_bytes()).map_err(CoreError::Platform)
}

/// Writes the unique identity that lets recovery distinguish this installed tree from the previous
/// tree even when both come from the same archive.
fn write_install_identity(plugin_dir: &Path, install_id: &str) -> Result<(), CoreError> {
    let path = plugin_dir.join(INSTALL_ID_FILE);
    atomic_write(&path, format!("{install_id}\n").as_bytes()).map_err(CoreError::Platform)
}

/// Flushes a staged plugin tree before the journal can confirm it.
///
/// A durable journal is not enough if the candidate's files are still in the page cache: after a
/// power loss, recovery could keep a confirmed tree whose bytes were never written.
#[cfg(not(unix))]
fn sync_tree(_root: &Path) -> Result<(), CoreError> {
    Ok(())
}

#[cfg(unix)]
fn sync_tree(root: &Path) -> Result<(), CoreError> {
    for entry in fs::read_dir(root).map_err(|source| CoreError::Io {
        path: root.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: root.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        if metadata.is_dir() {
            sync_tree(&path)?;
        } else if metadata.is_file() {
            File::open(&path)
                .and_then(|file| file.sync_all())
                .map_err(|source| CoreError::Io {
                    path: path.clone(),
                    source,
                })?;
        }
    }
    File::open(root)
        .and_then(|dir| dir.sync_all())
        .map_err(|source| CoreError::Io {
            path: root.to_path_buf(),
            source,
        })
}

/// Removes a file or directory tree, tolerating an absent path.
fn remove_tree(path: &Path) -> Result<(), CoreError> {
    let io_err = |source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path).map_err(io_err),
        Ok(_) => fs::remove_file(path).map_err(io_err),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_err(err)),
    }
}

fn normalize_directory_hint(raw: Option<&str>) -> Result<Option<String>, CoreError> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(CoreError::InvalidInstallSource(format!(
            "invalid directory_hint `{trimmed}`"
        )));
    }
    let sanitized = sanitize_directory_name(trimmed);
    if sanitized.is_empty() {
        return Err(CoreError::InvalidInstallSource(format!(
            "invalid directory_hint `{trimmed}`"
        )));
    }
    Ok(Some(sanitized))
}

async fn fetch_and_verify_archive(
    paths: &PlatformPaths,
    client: &CheckedHttpClient,
    limits: &InstallerLimits,
    source: &InstallPluginSource,
    allow_unverified: bool,
) -> Result<VerifiedArchive, CoreError> {
    match source {
        InstallPluginSource::RemoteZip { url, sha256 } => {
            client.policy().validate_url(url)?;
            if !has_non_empty_sha256(sha256.as_deref()) && !allow_unverified {
                return Err(CoreError::MissingSha256);
            }
            let policy_source = InstallSource::Remote {
                sha256: sha256.clone(),
            };
            let plugins_dir = paths.plugins_dir();
            ensure_dir_0755(&plugins_dir)?;
            let temp_path = plugins_dir.join(format!(".download-{}.zip", Uuid::new_v4()));
            let cleanup = TempDownload(temp_path.clone());
            let sha256 = download_to_file(
                client,
                url,
                &temp_path,
                limits.max_zip_download_bytes,
                limits.max_redirects,
            )
            .await?;
            verify_sha256_digest(&sha256, &policy_source, allow_unverified)?;
            let file = File::open(&temp_path).map_err(|source| CoreError::Io {
                path: temp_path.clone(),
                source,
            })?;
            Ok(VerifiedArchive {
                file,
                sha256,
                cleanup: Some(cleanup),
            })
        }
        InstallPluginSource::LocalZip {
            path,
            sha256,
            user_confirmed,
        } => {
            let safe_set = SafePathSet::from_existing(paths.filepicker_roots())?;
            let canonical_path = safe_set.resolve(path)?;
            if !has_non_empty_sha256(sha256.as_deref()) && !user_confirmed && !allow_unverified {
                return Err(CoreError::ConfirmationRequired);
            }
            let policy_source = InstallSource::LocalFile {
                sha256: sha256.clone(),
                user_confirmed: *user_confirmed,
            };
            let max_bytes = limits.max_zip_download_bytes;
            let (file, sha256) =
                run_blocking(move || open_and_hash_local_file(&canonical_path, max_bytes)).await?;
            verify_sha256_digest(&sha256, &policy_source, allow_unverified)?;
            Ok(VerifiedArchive {
                file,
                sha256,
                cleanup: None,
            })
        }
    }
}

/// A verified archive ready to extract, with the temporary download to remove afterwards.
struct VerifiedArchive {
    file: File,
    sha256: String,
    cleanup: Option<TempDownload>,
}

/// Removes a temporary download even when extraction fails.
struct TempDownload(PathBuf);

impl Drop for TempDownload {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn has_non_empty_sha256(sha256: Option<&str>) -> bool {
    sha256.map(str::trim).is_some_and(|s| !s.is_empty())
}

/// Streams a local archive through the hash and returns the open file rewound for extraction.
///
/// Hashing and extracting the same handle closes the window in which the file could be replaced.
fn open_and_hash_local_file(path: &Path, max_bytes: usize) -> Result<(File, String), CoreError> {
    let meta = fs::metadata(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !meta.is_file() {
        return Err(CoreError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "local install source is not a regular file",
            ),
        });
    }
    if meta.len() > max_bytes as u64 {
        return Err(CoreError::DownloadSizeExceeded { max_bytes });
    }

    let mut file = File::open(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let read = file.read(&mut buffer).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > max_bytes as u64 {
            return Err(CoreError::DownloadSizeExceeded { max_bytes });
        }
        hasher.update(&buffer[..read]);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    Ok((file, hex::encode(hasher.finalize())))
}

/// Downloads a plugin archive to `path`, hashing and enforcing the size limit while it streams.
async fn download_to_file(
    client: &CheckedHttpClient,
    url: &str,
    path: &Path,
    max_bytes: usize,
    max_redirects: usize,
) -> Result<String, CoreError> {
    let mut response = send_checked_request(
        client,
        Method::GET,
        url,
        HeaderMap::new(),
        None,
        max_redirects,
    )
    .await?;

    let status = response.status();
    if !status.is_success() {
        return Err(CoreError::HttpRequest(format!(
            "unexpected HTTP status {status} downloading `{}`",
            response.url()
        )));
    }
    if let Some(content_len) = response.content_length()
        && content_len > max_bytes as u64
    {
        return Err(CoreError::DownloadSizeExceeded { max_bytes });
    }

    let io_err = |source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut file = tokio::fs::File::create(path).await.map_err(io_err)?;
    let mut hasher = Sha256::new();
    let mut written: usize = 0;
    let idle_timeout = client.policy().response_timeout();
    while let Some(chunk) = next_chunk_with_timeout(&mut response, idle_timeout, url).await? {
        let bytes = chunk.as_ref();
        if bytes.len() > max_bytes.saturating_sub(written) {
            return Err(CoreError::DownloadSizeExceeded { max_bytes });
        }
        file.write_all(bytes).await.map_err(io_err)?;
        hasher.update(bytes);
        written += bytes.len();
    }
    file.sync_all().await.map_err(io_err)?;
    Ok(hex::encode(hasher.finalize()))
}

async fn download_bounded_bytes(
    client: &CheckedHttpClient,
    url: &str,
    max_bytes: usize,
    max_redirects: usize,
) -> Result<Vec<u8>, CoreError> {
    let mut response = send_checked_request(
        client,
        Method::GET,
        url,
        HeaderMap::new(),
        None,
        max_redirects,
    )
    .await?;

    let status = response.status();
    if !status.is_success() {
        return Err(CoreError::HttpRequest(format!(
            "unexpected HTTP status {status} downloading `{}`",
            response.url()
        )));
    }

    if let Some(content_len) = response.content_length()
        && content_len > max_bytes as u64
    {
        return Err(CoreError::DownloadSizeExceeded { max_bytes });
    }

    let cap = response
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(max_bytes).min(1024 * 1024));
    let mut buf = Vec::with_capacity(cap);
    let idle_timeout = client.policy().response_timeout();

    while let Some(chunk) = next_chunk_with_timeout(&mut response, idle_timeout, url).await? {
        let bytes = chunk.as_ref();
        if bytes.len() > max_bytes.saturating_sub(buf.len()) {
            return Err(CoreError::DownloadSizeExceeded { max_bytes });
        }
        buf.extend_from_slice(bytes);
    }

    Ok(buf)
}

async fn next_chunk_with_timeout(
    response: &mut reqwest::Response,
    idle_timeout: Option<std::time::Duration>,
    url: &str,
) -> Result<Option<impl AsRef<[u8]> + Send>, CoreError> {
    let next = if let Some(timeout) = idle_timeout {
        tokio::time::timeout(timeout, response.chunk())
            .await
            .map_err(|_| {
                CoreError::HttpTimeout(format!(
                    "timed out reading response body from `{url}` after {timeout:?}"
                ))
            })?
    } else {
        response.chunk().await
    };
    next.map_err(|err| {
        if err.is_timeout() {
            CoreError::HttpTimeout(format!(
                "timed out reading response body from `{url}`: {err}"
            ))
        } else {
            CoreError::HttpRequest(format!("failed reading response body from `{url}`: {err}"))
        }
    })
}

fn unwrap_extracted_plugin(
    raw_dir: &Path,
    plugin_stage_dir: &Path,
) -> Result<Option<String>, CoreError> {
    let io_err = |path: &Path| {
        let path = path.to_path_buf();
        move |source| CoreError::Io { path, source }
    };

    let root_manifest = raw_dir.join("plugin.json");
    match fs::symlink_metadata(&root_manifest) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(CoreError::MissingPluginManifest);
            }
            let macosx_dir = raw_dir.join("__MACOSX");
            if let Ok(macosx_meta) = fs::symlink_metadata(&macosx_dir) {
                if macosx_meta.is_dir() {
                    let _ = fs::remove_dir_all(&macosx_dir);
                } else {
                    let _ = fs::remove_file(&macosx_dir);
                }
            }
            fs::rename(raw_dir, plugin_stage_dir).map_err(io_err(plugin_stage_dir))?;
            return Ok(None);
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(CoreError::Io {
                path: root_manifest,
                source,
            });
        }
    }

    let mut top_level = Vec::new();
    for entry_res in fs::read_dir(raw_dir).map_err(io_err(raw_dir))? {
        let entry = entry_res.map_err(io_err(raw_dir))?;
        let name = entry.file_name();
        if name == "__MACOSX" || name == ".DS_Store" {
            continue;
        }
        top_level.push(entry);
    }

    if top_level.len() != 1 {
        return Err(CoreError::MissingPluginManifest);
    }

    let wrapper = &top_level[0];
    let wrapper_path = wrapper.path();
    let wrapper_meta = fs::symlink_metadata(&wrapper_path).map_err(io_err(&wrapper_path))?;
    if wrapper_meta.file_type().is_symlink() || !wrapper_meta.is_dir() {
        return Err(CoreError::MissingPluginManifest);
    }

    let wrapped_manifest = wrapper_path.join("plugin.json");
    let Ok(manifest_meta) = fs::symlink_metadata(&wrapped_manifest) else {
        return Err(CoreError::MissingPluginManifest);
    };
    if manifest_meta.file_type().is_symlink() || !manifest_meta.is_file() {
        return Err(CoreError::MissingPluginManifest);
    }

    let wrapper_name = wrapper.file_name().to_string_lossy().into_owned();
    fs::rename(&wrapper_path, plugin_stage_dir).map_err(io_err(plugin_stage_dir))?;
    let _ = fs::remove_dir_all(raw_dir);
    Ok(Some(wrapper_name))
}

fn read_and_validate_manifests(
    plugin_dir: &Path,
    expected_name: Option<&str>,
    expected_version: Option<&str>,
) -> Result<(PluginManifest, Option<PackageManifest>), CoreError> {
    let plugin_json_path = plugin_dir.join("plugin.json");
    let plugin_raw = fs::read_to_string(&plugin_json_path).map_err(|source| CoreError::Io {
        path: plugin_json_path.clone(),
        source,
    })?;
    let manifest: PluginManifest =
        serde_json::from_str(&plugin_raw).map_err(|source| CoreError::ManifestParse {
            path: plugin_json_path,
            source,
        })?;
    if manifest.name.trim().is_empty() {
        return Err(CoreError::InvalidInstallSource(
            "plugin.json `name` must not be empty".to_owned(),
        ));
    }

    let package_json_path = plugin_dir.join("package.json");
    let package = match fs::symlink_metadata(&package_json_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(CoreError::Io {
                    path: package_json_path,
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "package.json is not a regular file",
                    ),
                });
            }
            let pkg_raw =
                fs::read_to_string(&package_json_path).map_err(|source| CoreError::Io {
                    path: package_json_path.clone(),
                    source,
                })?;
            Some(
                serde_json::from_str::<PackageManifest>(&pkg_raw).map_err(|source| {
                    CoreError::ManifestParse {
                        path: package_json_path,
                        source,
                    }
                })?,
            )
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(source) => {
            return Err(CoreError::Io {
                path: package_json_path,
                source,
            });
        }
    };

    if let Some(expected) = expected_name.filter(|s| !s.is_empty())
        && expected != manifest.name
    {
        return Err(CoreError::ManifestMismatch {
            field: "name",
            expected: expected.to_owned(),
            actual: manifest.name,
        });
    }

    if let Some(expected) = expected_version.filter(|s| !s.is_empty())
        && let Some(actual) = package
            .as_ref()
            .and_then(|pkg| pkg.version.as_deref())
            .filter(|s| !s.is_empty())
        && actual != expected
    {
        return Err(CoreError::ManifestMismatch {
            field: "version",
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        });
    }

    Ok((manifest, package))
}

async fn stage_remote_binaries(
    plugin_stage_dir: &Path,
    specs: &[zerodeck_protocol::RemoteBinarySpec],
    client: &CheckedHttpClient,
    limits: &InstallerLimits,
    allow_unverified: bool,
) -> Result<(), CoreError> {
    let bin_dir = plugin_stage_dir.join("bin");
    match fs::symlink_metadata(&bin_dir) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(CoreError::Io {
                path: bin_dir,
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "plugin bin path exists and is not a directory",
                ),
            });
        }
        Ok(_) => set_dir_permissions(&bin_dir)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            ensure_dir_0755(&bin_dir)?;
        }
        Err(source) => {
            return Err(CoreError::Io {
                path: bin_dir,
                source,
            });
        }
    }

    let bin_jail = SafePath::new(&bin_dir)?;

    for spec in specs {
        validate_single_filename(&spec.name, bin_jail.root())?;
        client.policy().validate_url(&spec.url)?;
        if !has_non_empty_sha256(spec.sha256hash.as_deref()) && !allow_unverified {
            return Err(CoreError::MissingSha256);
        }

        let bin_bytes = download_bounded_bytes(
            client,
            &spec.url,
            limits.max_remote_binary_bytes,
            limits.max_redirects,
        )
        .await?;
        let policy_source = InstallSource::Remote {
            sha256: spec.sha256hash.clone(),
        };
        let jail = bin_jail.clone();
        let name = spec.name.clone();
        run_blocking(move || {
            verify_sha256_policy(&bin_bytes, &policy_source, allow_unverified)?;
            write_remote_binary(&jail, &name, &bin_bytes)
        })
        .await?;
    }

    Ok(())
}

/// Writes one verified `remote_binary` into the `bin/` jail as an executable regular file.
fn write_remote_binary(bin_jail: &SafePath, name: &str, bytes: &[u8]) -> Result<(), CoreError> {
    let target = bin_jail.root().join(name);
    if let Ok(meta) = fs::symlink_metadata(&target)
        && (meta.file_type().is_symlink() || meta.is_dir())
    {
        return Err(CoreError::Platform(PlatformError::PathEscape {
            candidate: PathBuf::from(name),
            root: bin_jail.root().to_path_buf(),
        }));
    }

    atomic_write(&target, bytes)?;
    set_executable_permissions(&target)?;
    let _ = bin_jail.resolve(name)?;
    Ok(())
}

fn validate_single_filename(name: &str, jail_root: &Path) -> Result<(), CoreError> {
    let invalid = name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0');
    if invalid {
        return Err(CoreError::Platform(PlatformError::PathEscape {
            candidate: PathBuf::from(name),
            root: jail_root.to_path_buf(),
        }));
    }

    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(CoreError::Platform(PlatformError::PathEscape {
            candidate: PathBuf::from(name),
            root: jail_root.to_path_buf(),
        })),
    }
}

fn split_target_dir(target_dir: &Path) -> Result<(PathBuf, String), CoreError> {
    let invalid = || {
        CoreError::InvalidInstallSource(format!(
            "invalid plugin install target directory `{}`",
            target_dir.display()
        ))
    };

    let dir_name = target_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(invalid)?
        .to_owned();

    if dir_name.is_empty()
        || dir_name == "."
        || dir_name == ".."
        || dir_name.starts_with('.')
        || dir_name.contains('/')
        || dir_name.contains('\\')
        || dir_name.contains('\0')
    {
        return Err(invalid());
    }

    let parent = target_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);

    Ok((parent, dir_name))
}

fn swap_staged_into_place(
    plugin_stage_dir: &Path,
    final_dest: &Path,
    backup: Option<&Path>,
) -> Result<Option<PathBuf>, CoreError> {
    let io_err = |path: &Path| {
        let path = path.to_path_buf();
        move |source| CoreError::Io { path, source }
    };

    let Some(backup) = backup else {
        fs::rename(plugin_stage_dir, final_dest).map_err(io_err(final_dest))?;
        return Ok(None);
    };

    fs::rename(final_dest, backup).map_err(io_err(final_dest))?;

    if let Err(source) = fs::rename(plugin_stage_dir, final_dest) {
        let _ = fs::rename(backup, final_dest);
        return Err(CoreError::Io {
            path: final_dest.to_path_buf(),
            source,
        });
    }

    Ok(Some(backup.to_path_buf()))
}

fn ensure_dir_0755(path: &Path) -> Result<(), CoreError> {
    let mut missing = Vec::new();
    let mut cursor = path;
    while fs::symlink_metadata(cursor).is_err() {
        missing.push(cursor.to_path_buf());
        match cursor.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => cursor = parent,
            _ => break,
        }
    }

    for dir_to_create in missing.iter().rev() {
        match fs::create_dir(dir_to_create) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(source) => {
                return Err(CoreError::Io {
                    path: dir_to_create.clone(),
                    source,
                });
            }
        }
        set_dir_permissions(dir_to_create)?;
    }

    let meta = fs::metadata(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !meta.is_dir() {
        return Err(CoreError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "expected directory path, found non-directory",
            ),
        });
    }

    set_dir_permissions(path)
}

fn set_dir_permissions(path: &Path) -> Result<(), CoreError> {
    #[cfg(unix)]
    {
        set_unix_mode(path, 0o755)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn set_executable_permissions(path: &Path) -> Result<(), CoreError> {
    #[cfg(unix)]
    {
        set_unix_mode(path, 0o755)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(unix)]
fn set_unix_mode(path: &Path, mode: u32) -> Result<(), CoreError> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}
