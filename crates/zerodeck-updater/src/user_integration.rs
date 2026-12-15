//! User-level integration created by `install.sh`: the public `zerodeck` link, marked shell PATH
//! blocks and Desktop entries.
//!
//! The privileged uninstall never touches these paths. They are inspected, planned and removed by a
//! process running as the target user (`zerodeckctl uninstall --user-integration`), so a record that
//! lives in a user-writable home can never steer a root operation. Removal is limited to artifacts
//! the installer recorded as created and that still match their recorded content or target.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::UpdateError;

/// Current integration record schema. Schema 1 (only `link` and `shell_files`) is still read.
pub const INTEGRATION_SCHEMA: u32 = 2;
/// Record path relative to the target home.
pub const INTEGRATION_RELATIVE: &str = ".local/state/zerodeck/install-integration.json";

const PATH_BLOCK_BEGIN: &str = "# >>> zerodeck PATH >>>";
const PATH_BLOCK_END: &str = "# <<< zerodeck PATH <<<";
const MAX_RECORD_BYTES: u64 = 1024 * 1024;
const MAX_SHELL_FILE_BYTES: u64 = 4 * 1024 * 1024;
const SHELL_FILE_NAMES: &[&str] = &[
    ".profile",
    ".bash_profile",
    ".bash_login",
    ".bashrc",
    ".zshrc",
    ".zprofile",
];

/// Result of reading the installer's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordState {
    /// No record exists. A legacy installation may still have an exact `.profile` block.
    Missing,
    /// A readable record with supported schema and a matching home.
    Valid(IntegrationRecord),
    /// Present but malformed or internally inconsistent; preserve every artifact.
    Invalid(String),
    /// A schema this build does not understand; preserve every artifact.
    UnsupportedSchema(u32),
    /// Present but unreadable; preserve every artifact.
    Unreadable(String),
}

/// Validated contents of the integration record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationRecord {
    pub user: String,
    pub home: PathBuf,
    pub links: Vec<RecordedLink>,
    pub shell_files: Vec<RecordedFile>,
    pub desktop_entries: Vec<RecordedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedLink {
    pub path: PathBuf,
    pub target: PathBuf,
    /// `true` only when this installer run created the link.
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedFile {
    pub path: PathBuf,
    pub sha256: String,
    pub created: bool,
}

/// Plan for one user-level cleanup, produced and executed as the target user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserIntegrationPlan {
    pub user_home: PathBuf,
    pub record_path: PathBuf,
    pub links: Vec<RecordedLink>,
    pub shell_files: Vec<RecordedFile>,
    pub desktop_entries: Vec<RecordedFile>,
    /// Artifacts deliberately preserved, with a bounded human-readable reason.
    pub preserved: Vec<String>,
    /// `false` when the record itself is unusable; it is preserved untouched.
    pub rewrite_record: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserIntegrationOutcome {
    pub removed_links: usize,
    pub removed_shell_files: usize,
    pub removed_desktop_entries: usize,
    pub preserved: Vec<String>,
    /// Whether the record file still exists for the preserved artifacts.
    pub record_remaining: bool,
}

/// Reads and validates the record for `user_home` (already canonical).
pub fn inspect_record(user_home: &Path) -> RecordState {
    let path = user_home.join(INTEGRATION_RELATIVE);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return RecordState::Missing,
        Err(source) => return RecordState::Unreadable(source.to_string()),
    };
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return RecordState::Invalid("the integration record is not a regular file".to_owned());
    }
    if metadata.len() > MAX_RECORD_BYTES {
        return RecordState::Invalid("the integration record is too large".to_owned());
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(source) => return RecordState::Unreadable(source.to_string()),
    };
    let document: Value = match serde_json::from_slice(&bytes) {
        Ok(document) => document,
        Err(error) => return RecordState::Invalid(format!("malformed JSON: {error}")),
    };
    let Some(schema) = document.get("schema").and_then(Value::as_u64) else {
        return RecordState::Invalid("the record has no integer schema".to_owned());
    };
    let schema = u32::try_from(schema).unwrap_or(u32::MAX);
    if schema > INTEGRATION_SCHEMA {
        return RecordState::UnsupportedSchema(schema);
    }
    if schema == 0 {
        return RecordState::Invalid("unsupported schema 0".to_owned());
    }
    match parse_record(&document, user_home) {
        Ok(record) => RecordState::Valid(record),
        Err(reason) => RecordState::Invalid(reason),
    }
}

fn parse_record(document: &Value, user_home: &Path) -> Result<IntegrationRecord, String> {
    let user = document
        .get("user")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "the record has no user".to_owned())?
        .to_owned();
    let home = document
        .get("home")
        .and_then(Value::as_str)
        .ok_or_else(|| "the record has no home".to_owned())?;
    let home = PathBuf::from(home);
    let canonical_home = fs::canonicalize(&home).unwrap_or(home);
    if canonical_home != user_home {
        return Err("the record belongs to another home".to_owned());
    }

    let mut links = Vec::new();
    if let Some(link) = document.get("link").and_then(Value::as_str) {
        // Schema 1 did not distinguish a created link from a pre-existing matching one.
        links.push(RecordedLink {
            path: PathBuf::from(link),
            target: PathBuf::new(),
            created: false,
        });
    }
    if let Some(entries) = document.get("links").and_then(Value::as_array) {
        for entry in entries {
            let path = entry
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "a link entry has no path".to_owned())?;
            let target = entry
                .get("target")
                .and_then(Value::as_str)
                .ok_or_else(|| "a link entry has no target".to_owned())?;
            links.push(RecordedLink {
                path: PathBuf::from(path),
                target: PathBuf::from(target),
                created: entry
                    .get("created")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }

    let shell_files = parse_files(document, "shell_files")?;
    let desktop_entries = parse_files(document, "desktop_entries")?;
    Ok(IntegrationRecord {
        user,
        home: user_home.to_path_buf(),
        links,
        shell_files,
        desktop_entries,
    })
}

fn parse_files(document: &Value, field: &str) -> Result<Vec<RecordedFile>, String> {
    let Some(entries) = document.get(field) else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_array()
        .ok_or_else(|| format!("`{field}` is not an array"))?;
    let mut files = Vec::with_capacity(entries.len());
    for entry in entries {
        let path = entry
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("a `{field}` entry has no path"))?;
        let sha256 = entry
            .get("sha256")
            .and_then(Value::as_str)
            .filter(|digest| digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| format!("a `{field}` entry has no valid digest"))?;
        files.push(RecordedFile {
            path: PathBuf::from(path),
            sha256: sha256.to_ascii_lowercase(),
            created: entry
                .get("created")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    Ok(files)
}

/// Builds the user-level cleanup plan. Every path is revalidated here; the record is data, not
/// authority. `user_home` must be canonical.
pub fn plan_user_integration(user_home: &Path) -> Result<UserIntegrationPlan, UpdateError> {
    let record_path = user_home.join(INTEGRATION_RELATIVE);
    let state = inspect_record(user_home);
    let mut plan = UserIntegrationPlan {
        user_home: user_home.to_path_buf(),
        record_path,
        links: Vec::new(),
        shell_files: Vec::new(),
        desktop_entries: Vec::new(),
        preserved: Vec::new(),
        rewrite_record: true,
    };
    match state {
        RecordState::Missing => plan_legacy(&mut plan),
        RecordState::Valid(record) => plan_record(&mut plan, &record),
        RecordState::Invalid(reason) => {
            plan.rewrite_record = false;
            plan.preserved
                .push(format!("integration record preserved: {reason}"));
        }
        RecordState::UnsupportedSchema(schema) => {
            plan.rewrite_record = false;
            plan.preserved.push(format!(
                "integration record schema {schema} is newer than this build; all artifacts preserved"
            ));
        }
        RecordState::Unreadable(reason) => {
            plan.rewrite_record = false;
            plan.preserved.push(format!(
                "integration record unreadable: {reason}; all artifacts preserved"
            ));
        }
    }
    Ok(plan)
}

fn plan_record(plan: &mut UserIntegrationPlan, record: &IntegrationRecord) {
    for link in &record.links {
        if !link.created {
            plan.preserved.push(format!(
                "preserved pre-existing link {}",
                link.path.display()
            ));
            continue;
        }
        if !safe_link(&link.path, &link.target, &plan.user_home) {
            plan.preserved
                .push(format!("preserved changed link {}", link.path.display()));
            continue;
        }
        plan.links.push(link.clone());
    }
    for file in &record.shell_files {
        if !file.created {
            plan.preserved.push(format!(
                "preserved pre-existing file {}",
                file.path.display()
            ));
            continue;
        }
        match validate_shell_file(&file.path, &plan.user_home, &file.sha256) {
            Ok(()) => plan.shell_files.push(file.clone()),
            Err(reason) => plan
                .preserved
                .push(format!("preserved {}: {reason}", file.path.display())),
        }
    }
    for file in &record.desktop_entries {
        if !file.created {
            plan.preserved.push(format!(
                "preserved pre-existing file {}",
                file.path.display()
            ));
            continue;
        }
        match validate_desktop_entry(&file.path, &plan.user_home, &file.sha256) {
            Ok(()) => plan.desktop_entries.push(file.clone()),
            Err(reason) => plan
                .preserved
                .push(format!("preserved {}: {reason}", file.path.display())),
        }
    }
}

/// Legacy installations predate the record. Only the exact `.profile` block the old installer
/// generated for the default `~/.local/bin` directory is strong enough evidence to remove.
fn plan_legacy(plan: &mut UserIntegrationPlan) {
    let profile = plan.user_home.join(".profile");
    let expected = legacy_block(&plan.user_home.join(".local/bin"));
    let digest = sha256_hex(expected.as_bytes());
    match validate_shell_file(&profile, &plan.user_home, &digest) {
        Ok(()) => plan.shell_files.push(RecordedFile {
            path: profile,
            sha256: digest,
            created: true,
        }),
        Err(_) => plan.preserved.push(
            "no integration record: legacy link and Desktop entries preserved; legacy .profile block is not an exact match".to_owned(),
        ),
    }
}

/// Add a reversible PATH block only to an existing, regular desktop shell file.
/// Preserve all previous integration records and user-edited blocks.
pub fn integrate_shell(home: &Path, shell: &str) -> Result<bool, UpdateError> {
    use std::os::unix::fs::PermissionsExt as _;
    let file = match shell {
        "bash" => ".bashrc",
        "zsh" => ".zshrc",
        _ => return Ok(false),
    };
    let path = home.join(file);
    let Ok(mut contents) = read_regular_file(&path, home) else {
        return Ok(false);
    };
    let state = inspect_record(home);
    if contents.contains(PATH_BLOCK_BEGIN)
        || contents.contains(PATH_BLOCK_END)
        || (!contents.is_empty() && !contents.ends_with('\n'))
    {
        return Ok(false);
    }
    let mode = fs::symlink_metadata(&path)
        .map_err(|source| UpdateError::Io {
            path: path.clone(),
            source,
        })?
        .permissions()
        .mode()
        & 0o777;
    let block = legacy_block(Path::new("$HOME/.local/bin"));
    let entry = serde_json::json!({
        "path": path,
        "created": true,
        "sha256": sha256_hex(block.as_bytes()),
    });
    let mut record = match state {
        RecordState::Missing => serde_json::json!({
            "schema": INTEGRATION_SCHEMA,
            "user": current_user(),
            "home": home,
            "links": [],
            "desktop_entries": [],
            "shell_files": [],
        }),
        RecordState::Valid(record) => serde_json::json!({
            "schema": INTEGRATION_SCHEMA,
            "user": record.user,
            "home": record.home,
            "links": record.links.iter().map(|link| serde_json::json!({
                "path": link.path,
                "target": link.target,
                "created": link.created,
            })).collect::<Vec<_>>(),
            "desktop_entries": record.desktop_entries.iter().map(|file| serde_json::json!({
                "path": file.path,
                "created": file.created,
                "sha256": file.sha256,
            })).collect::<Vec<_>>(),
            "shell_files": record.shell_files.iter().filter(|file| file.path != path)
                .map(|file| serde_json::json!({
                    "path": file.path,
                    "created": file.created,
                    "sha256": file.sha256,
                })).collect::<Vec<_>>(),
        }),
        RecordState::Invalid(_)
        | RecordState::UnsupportedSchema(_)
        | RecordState::Unreadable(_) => return Ok(false),
    };
    if let Some(shell_files) = record["shell_files"].as_array_mut() {
        shell_files.push(entry);
    }
    let record_path = home.join(INTEGRATION_RELATIVE);
    if let Some(parent) = record_path.parent() {
        fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
            path: parent.to_owned(),
            source,
        })?;
    }
    zerodeck_platform::atomic_write_mode(
        &record_path,
        &serde_json::to_vec_pretty(&record)?,
        0o600,
    )?;
    contents.push_str(&block);
    zerodeck_platform::atomic_write_mode(&path, contents.as_bytes(), mode)?;
    Ok(true)
}

fn legacy_block(directory: &Path) -> String {
    format!(
        "{PATH_BLOCK_BEGIN}\ncase \":$PATH:\" in *\":{directory}:\"*) ;; *) export PATH=\"{directory}:$PATH\";; esac\n{PATH_BLOCK_END}\n",
        directory = directory.display()
    )
}

fn safe_link(path: &Path, target: &Path, user_home: &Path) -> bool {
    if !inside_home(path, user_home) || path.file_name().is_none_or(|name| name != "zerodeck") {
        return false;
    }
    if !target.is_absolute() || !target.ends_with("bin/zerodeckctl") {
        return false;
    }
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    if !metadata.file_type().is_symlink() {
        return false;
    }
    fs::read_link(path).is_ok_and(|current| current == target) && parent_within(path, user_home)
}

fn validate_shell_file(path: &Path, user_home: &Path, expected: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "unsupported shell file".to_owned())?;
    if !SHELL_FILE_NAMES.contains(&name) {
        return Err("unsupported shell file".to_owned());
    }
    let content = read_regular_file(path, user_home)?;
    let (digest, _, _) =
        block_digest(&content).ok_or_else(|| "no complete installer block".to_owned())?;
    if digest != expected {
        return Err("block changed since it was recorded".to_owned());
    }
    Ok(())
}

fn validate_desktop_entry(path: &Path, user_home: &Path, expected: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "unsupported Desktop entry".to_owned())?;
    if !name.starts_with("zerodeck-") || !name.ends_with(".desktop") {
        return Err("unsupported Desktop entry".to_owned());
    }
    if !parent_within(path, user_home) {
        return Err("the Desktop entry leaves the home".to_owned());
    }
    let content = read_regular_file(path, user_home)?;
    if sha256_hex(content.as_bytes()) != expected {
        return Err("content changed since it was recorded".to_owned());
    }
    Ok(())
}

fn read_regular_file(path: &Path, user_home: &Path) -> Result<String, String> {
    if !inside_home(path, user_home) {
        return Err("the path leaves the home".to_owned());
    }
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err("not a regular file".to_owned());
    }
    if metadata.len() > MAX_SHELL_FILE_BYTES {
        return Err("file is too large".to_owned());
    }
    fs::read_to_string(path).map_err(|error| error.to_string())
}

fn inside_home(path: &Path, user_home: &Path) -> bool {
    path.is_absolute()
        && path.starts_with(user_home)
        && !path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
}

fn parent_within(path: &Path, user_home: &Path) -> bool {
    path.parent()
        .and_then(|parent| fs::canonicalize(parent).ok())
        .is_some_and(|parent| parent.starts_with(user_home))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Removes the one complete installer block when its digest still matches. Preserves every other
/// line byte-for-byte.
fn remove_shell_block(path: &Path, expected: &str) -> Result<bool, UpdateError> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(UpdateError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let Some((digest, start, end)) = block_digest(&content) else {
        return Ok(false);
    };
    if digest != expected {
        return Ok(false);
    }
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut output = String::with_capacity(content.len());
    for (index, line) in lines.iter().enumerate() {
        if index < start || index > end {
            output.push_str(line);
        }
    }
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &fs::metadata(path)
            .map_err(|source| UpdateError::Io {
                path: path.to_owned(),
                source,
            })?
            .permissions(),
    ) & 0o777;
    zerodeck_platform::atomic_write_mode(path, output.as_bytes(), mode)?;
    Ok(true)
}

fn block_digest(content: &str) -> Option<(String, usize, usize)> {
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut start = None;
    let mut managed = false;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if trimmed == PATH_BLOCK_BEGIN {
            start = Some(index);
            managed = false;
        } else if let Some(begin) = start {
            if trimmed == PATH_BLOCK_END {
                if !managed {
                    return None;
                }
                let mut hasher = Sha256::new();
                for line in &lines[begin..=index] {
                    hasher.update(line.as_bytes());
                }
                return Some((hex::encode(hasher.finalize()), begin, index));
            }
            if line.contains("export PATH=") {
                managed = true;
            }
        }
    }
    None
}

/// Executes a plan. Must run as the target user; the privileged uninstall never calls it.
pub fn execute_user_integration(
    plan: &UserIntegrationPlan,
) -> Result<UserIntegrationOutcome, UpdateError> {
    let mut removed_links = 0;
    let mut removed_link_paths = Vec::new();
    let mut preserved = plan.preserved.clone();
    for link in &plan.links {
        if remove_file(&link.path)? {
            removed_links += 1;
            removed_link_paths.push(link.path.clone());
        }
    }
    let mut removed_shell_files = 0;
    let mut removed_shell_paths = Vec::new();
    for file in &plan.shell_files {
        if remove_shell_block(&file.path, &file.sha256)? {
            removed_shell_files += 1;
            removed_shell_paths.push(file.path.clone());
        } else {
            preserved.push(format!(
                "preserved {}: content changed since it was recorded",
                file.path.display()
            ));
        }
    }
    let mut removed_desktop_entries = 0;
    let mut removed_desktop_paths = Vec::new();
    for entry in &plan.desktop_entries {
        if remove_file(&entry.path)? {
            removed_desktop_entries += 1;
            removed_desktop_paths.push(entry.path.clone());
        }
    }

    if !plan.rewrite_record {
        return Ok(UserIntegrationOutcome {
            removed_links,
            removed_shell_files,
            removed_desktop_entries,
            preserved,
            record_remaining: plan.record_path.exists(),
        });
    }
    let remaining = remaining_record(
        plan,
        &removed_link_paths,
        &removed_shell_paths,
        &removed_desktop_paths,
        &preserved,
    );
    let record_remaining = if let Some(record) = remaining {
        let bytes = serde_json::to_vec_pretty(&record)?;
        zerodeck_platform::atomic_write_mode(&plan.record_path, &bytes, 0o644)?;
        true
    } else {
        let _ = fs::remove_file(&plan.record_path);
        false
    };
    Ok(UserIntegrationOutcome {
        removed_links,
        removed_shell_files,
        removed_desktop_entries,
        preserved,
        record_remaining,
    })
}

fn remaining_record(
    plan: &UserIntegrationPlan,
    removed_links: &[PathBuf],
    removed_shell_files: &[PathBuf],
    removed_desktop_entries: &[PathBuf],
    preserved: &[String],
) -> Option<Value> {
    let mut links = Vec::new();
    let mut shell_files = Vec::new();
    let mut desktop_entries = Vec::new();
    if let RecordState::Valid(record) = inspect_record(&plan.user_home) {
        for link in &record.links {
            if !removed_links.contains(&link.path) {
                links.push(serde_json::json!({
                    "path": link.path,
                    "target": link.target,
                    "created": link.created,
                }));
            }
        }
        for file in &record.shell_files {
            if !removed_shell_files.contains(&file.path) {
                shell_files.push(serde_json::json!({
                    "path": file.path,
                    "sha256": file.sha256,
                    "created": file.created,
                }));
            }
        }
        for file in &record.desktop_entries {
            if !removed_desktop_entries.contains(&file.path) {
                desktop_entries.push(serde_json::json!({
                    "path": file.path,
                    "sha256": file.sha256,
                    "created": file.created,
                }));
            }
        }
    }
    if links.is_empty()
        && shell_files.is_empty()
        && desktop_entries.is_empty()
        && preserved.is_empty()
    {
        return None;
    }
    Some(serde_json::json!({
        "schema": INTEGRATION_SCHEMA,
        "user": current_user(),
        "home": plan.user_home,
        "links": links,
        "shell_files": shell_files,
        "desktop_entries": desktop_entries,
        "preserved": preserved,
    }))
}

fn current_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "unknown".to_owned())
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use uuid::Uuid;

    use super::{
        INTEGRATION_RELATIVE, INTEGRATION_SCHEMA, PATH_BLOCK_BEGIN, RecordState,
        execute_user_integration, inspect_record, legacy_block, plan_user_integration, sha256_hex,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "zerodeck-user-integration-{label}-{}",
                Uuid::new_v4()
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    use std::path::{Path, PathBuf};

    fn home(dir: &TempDir) -> PathBuf {
        let home = dir.0.join("home");
        fs::create_dir_all(&home).expect("home");
        fs::canonicalize(home).expect("canonical home")
    }

    #[test]
    fn desktop_path_block_repairs_an_existing_record_without_clobbering_it() {
        let temp = TempDir::new("path-record");
        let home = home(&temp);
        let rc = home.join(".bashrc");
        fs::write(&rc, "# existing config\n").expect("rc");
        let record_path = home.join(INTEGRATION_RELATIVE);
        fs::create_dir_all(record_path.parent().expect("record parent")).expect("record dir");
        fs::write(
            &record_path,
            serde_json::json!({
                "schema": INTEGRATION_SCHEMA,
                "user": "desk",
                "home": home,
                "links": [],
                "desktop_entries": [],
                "shell_files": []
            })
            .to_string(),
        )
        .expect("record");
        assert!(super::integrate_shell(&home, "bash").expect("integrate"));
        assert!(
            fs::read_to_string(&rc)
                .expect("rc")
                .contains(PATH_BLOCK_BEGIN)
        );
        let plan = plan_user_integration(&home).expect("plan");
        execute_user_integration(&plan).expect("cleanup");
        assert_eq!(fs::read_to_string(rc).expect("rc"), "# existing config\n");
    }

    #[test]
    fn desktop_path_block_is_reversible_and_idempotent() {
        let temp = TempDir::new("path");
        let home = home(&temp);
        let rc = home.join(".bashrc");
        fs::write(&rc, "# existing config\n").expect("rc");
        assert!(super::integrate_shell(&home, "bash").expect("integrate"));
        assert!(!super::integrate_shell(&home, "bash").expect("repeat"));
        let plan = plan_user_integration(&home).expect("plan");
        execute_user_integration(&plan).expect("cleanup");
        assert_eq!(fs::read_to_string(rc).expect("rc"), "# existing config\n");
    }

    fn block(directory: &str) -> String {
        legacy_block(Path::new(directory))
    }

    #[allow(clippy::needless_pass_by_value)]
    fn write_record(home: &Path, document: serde_json::Value) {
        let path = home.join(INTEGRATION_RELATIVE);
        fs::create_dir_all(path.parent().expect("parent")).expect("record dir");
        fs::write(&path, document.to_string()).expect("record");
    }

    #[allow(clippy::needless_pass_by_value)]
    fn record(
        home: &Path,
        links: serde_json::Value,
        shell_files: serde_json::Value,
        desktop_entries: serde_json::Value,
    ) -> serde_json::Value {
        serde_json::json!({
            "schema": 2,
            "user": "deck",
            "home": home,
            "links": links,
            "shell_files": shell_files,
            "desktop_entries": desktop_entries,
        })
    }

    #[test]
    fn missing_record_is_distinct_from_invalid_and_unsupported() {
        let dir = TempDir::new("states");
        let home = home(&dir);
        assert_eq!(inspect_record(&home), RecordState::Missing);

        write_record(&home, serde_json::json!({"schema": 2}));
        assert!(matches!(inspect_record(&home), RecordState::Invalid(_)));

        write_record(&home, serde_json::json!({"schema": 3}));
        assert_eq!(inspect_record(&home), RecordState::UnsupportedSchema(3));

        write_record(
            &home,
            serde_json::json!({"schema": 2, "user": "deck", "home": "/elsewhere"}),
        );
        assert!(matches!(inspect_record(&home), RecordState::Invalid(_)));
    }

    #[test]
    fn removes_only_created_and_unchanged_artifacts() {
        let dir = TempDir::new("remove");
        let home = home(&dir);
        let controller = dir.0.join("controller/bin/zerodeckctl");
        fs::create_dir_all(controller.parent().expect("controller dir")).expect("dir");
        fs::write(&controller, "").expect("controller");
        let link = home.join("bin/zerodeck");
        fs::create_dir_all(link.parent().expect("bin")).expect("bin");
        std::os::unix::fs::symlink(&controller, &link).expect("link");
        let bashrc = home.join(".bashrc");
        let block = block("/home/deck/bin");
        fs::write(
            &bashrc,
            format!("export EDITOR=vim\n{block}export PAGER=less\n"),
        )
        .expect("bashrc");
        let desktop = home.join(".local/share/applications/zerodeck-update.desktop");
        fs::create_dir_all(desktop.parent().expect("apps")).expect("apps");
        fs::write(&desktop, "[Desktop Entry]\nName=Update\n").expect("desktop");

        write_record(
            &home,
            record(
                &home,
                serde_json::json!([{"path": link, "target": controller, "created": true}]),
                serde_json::json!([{
                    "path": bashrc,
                    "sha256": sha256_hex(block.as_bytes()),
                    "created": true,
                }]),
                serde_json::json!([{
                    "path": desktop,
                    "sha256": sha256_hex(b"[Desktop Entry]\nName=Update\n"),
                    "created": true,
                }]),
            ),
        );

        let plan = plan_user_integration(&home).expect("plan");
        assert_eq!(plan.links.len(), 1);
        let outcome = execute_user_integration(&plan).expect("execute");
        assert_eq!(outcome.removed_links, 1);
        assert_eq!(outcome.removed_shell_files, 1);
        assert_eq!(outcome.removed_desktop_entries, 1);
        assert!(!link.exists());
        assert!(!desktop.exists());
        assert!(!home.join(INTEGRATION_RELATIVE).exists());
        let content = fs::read_to_string(&bashrc).expect("bashrc");
        assert!(content.contains("export EDITOR=vim"));
        assert!(!content.contains("zerodeck PATH"));
    }

    #[test]
    fn preserves_a_preexisting_matching_link_and_edited_blocks() {
        let dir = TempDir::new("preserve");
        let home = home(&dir);
        let controller = dir.0.join("controller/bin/zerodeckctl");
        fs::create_dir_all(controller.parent().expect("controller dir")).expect("dir");
        fs::write(&controller, "").expect("controller");
        let link = home.join("bin/zerodeck");
        fs::create_dir_all(link.parent().expect("bin")).expect("bin");
        std::os::unix::fs::symlink(&controller, &link).expect("link");
        let bashrc = home.join(".bashrc");
        fs::write(&bashrc, block("/home/deck/bin")).expect("bashrc");
        let edited = fs::read_to_string(&bashrc)
            .expect("bashrc")
            .replace(":/home/deck/bin:", ":/opt/bin:");
        fs::write(&bashrc, &edited).expect("edit");

        write_record(
            &home,
            record(
                &home,
                serde_json::json!([{"path": link, "target": controller, "created": false}]),
                serde_json::json!([{
                    "path": bashrc,
                    "sha256": sha256_hex(block("/home/deck/bin").as_bytes()),
                    "created": true,
                }]),
                serde_json::json!([]),
            ),
        );

        let plan = plan_user_integration(&home).expect("plan");
        assert_eq!(plan.links, Vec::new());
        assert_eq!(plan.shell_files, Vec::new());
        let outcome = execute_user_integration(&plan).expect("execute");
        assert!(link.exists());
        assert_eq!(fs::read_to_string(&bashrc).expect("bashrc"), edited);
        assert!(outcome.record_remaining);
    }

    #[test]
    fn invalid_records_never_fall_back_to_legacy_cleanup() {
        let dir = TempDir::new("invalid");
        let home = home(&dir);
        let profile = home.join(".profile");
        let legacy = block(&home.join(".local/bin").display().to_string());
        fs::write(&profile, &legacy).expect("profile");
        write_record(&home, serde_json::json!({"schema": 2, "broken": true}));

        let plan = plan_user_integration(&home).expect("plan");
        assert_eq!(plan.shell_files, Vec::new());
        assert_ne!(plan.preserved, Vec::<String>::new());
        execute_user_integration(&plan).expect("execute");
        assert_eq!(fs::read_to_string(&profile).expect("profile"), legacy);
        assert!(home.join(INTEGRATION_RELATIVE).exists());
    }

    #[test]
    fn legacy_cleanup_requires_the_exact_old_block() {
        let dir = TempDir::new("legacy");
        let home = home(&dir);
        let profile = home.join(".profile");
        let exact = block(&home.join(".local/bin").display().to_string());
        fs::write(&profile, format!("export EDITOR=vim\n{exact}")).expect("profile");
        let plan = plan_user_integration(&home).expect("plan");
        assert_eq!(plan.shell_files.len(), 1);
        execute_user_integration(&plan).expect("execute");
        assert!(
            !fs::read_to_string(&profile)
                .expect("profile")
                .contains("zerodeck PATH")
        );

        let directory = home.join(".local/bin").display().to_string();
        fs::write(
            &profile,
            exact.replace(&format!(":{directory}:"), ":/opt/bin:"),
        )
        .expect("edit");
        let plan = plan_user_integration(&home).expect("plan");
        assert_eq!(plan.shell_files, Vec::new());
        execute_user_integration(&plan).expect("execute");
        assert!(
            fs::read_to_string(&profile)
                .expect("profile")
                .contains("zerodeck PATH")
        );
    }

    #[test]
    fn foreign_and_symlinked_paths_are_preserved() {
        let dir = TempDir::new("foreign");
        let home = home(&dir);
        let outside = dir.0.join("outside/.bashrc");
        fs::create_dir_all(outside.parent().expect("outside")).expect("outside");
        let content = block("/opt/bin");
        fs::write(&outside, &content).expect("outside file");
        let symlinked = home.join(".bashrc");
        std::os::unix::fs::symlink(&outside, &symlinked).expect("symlink");
        write_record(
            &home,
            record(
                &home,
                serde_json::json!([]),
                serde_json::json!([
                    {"path": outside, "sha256": sha256_hex(content.as_bytes()), "created": true},
                    {"path": symlinked, "sha256": sha256_hex(content.as_bytes()), "created": true},
                ]),
                serde_json::json!([]),
            ),
        );
        let plan = plan_user_integration(&home).expect("plan");
        assert_eq!(plan.shell_files, Vec::new());
        execute_user_integration(&plan).expect("execute");
        assert!(outside.is_file());
        assert!(
            fs::symlink_metadata(&symlinked)
                .expect("link")
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn record_write_is_atomic_and_remains_readable() {
        let dir = TempDir::new("mode");
        let home = home(&dir);
        let path = home.join(INTEGRATION_RELATIVE);
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        let content = b"{}\n";
        zerodeck_platform::atomic_write_mode(&path, content, 0o644).expect("write");
        assert_eq!(
            fs::metadata(&path).expect("stat").permissions().mode() & 0o777,
            0o644
        );
        let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("list")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name() != "install-integration.json")
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }
}
