//! Validate, inspect and deliberately mutate `ZeroDeck` release archives.
//!
//! Release archives are treated as untrusted input: only regular files and directories are accepted,
//! no absolute or parent-traversing names, no duplicate entries and no links. Managed archives contain
//! one immutable loader generation at the archive root. Manual archives keep the historical
//! `zerodeck-<tag>-linux-<arch>/` wrapper so an operator can inspect or copy the files by hand.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::OnceLock;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use regex::Regex;
use serde_json::Value;

const SEMVER_PATTERN: &str =
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$";
const ARCHIVE_NAME_PATTERN: &str = r"^zerodeck-(.+)-linux-[A-Za-z0-9_]+(?:\.managed)?\.tar\.gz$";
const WRAPPER_PATTERN: &str = r"^zerodeck-.+-linux-[A-Za-z0-9_]+$";
const VERSION_LINE_PATTERN: &str = r#"^version\s*=\s*"([^"]+)""#;
const MANAGED_SUFFIX: &str = ".managed.tar.gz";
const ARCHIVE_SUFFIX: &str = ".tar.gz";

static SEMVER_REGEX: OnceLock<Result<Regex, String>> = OnceLock::new();
static ARCHIVE_NAME_REGEX: OnceLock<Result<Regex, String>> = OnceLock::new();
static WRAPPER_REGEX: OnceLock<Result<Regex, String>> = OnceLock::new();
static VERSION_LINE_REGEX: OnceLock<Result<Regex, String>> = OnceLock::new();

/// Systemd units that every manual archive must ship.
pub const REQUIRED_UNITS: &[&str] = &[
    "zerodeck.service",
    "zerodeck-apply.service",
    "zerodeck-admin.service",
    "zerodeck-recovery.service",
    "zerodeck-check.service",
    "zerodeck-check.timer",
];

/// Top-level entries that every managed archive must contain.
pub const MANAGED_TOP_LEVEL: &[&str] = &["bin", "frontend", "python", "release.json"];

/// A release archive failed validation or could not be mutated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ArchiveError(String);

impl ArchiveError {
    /// Creates a new archive error with the given message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Whether an archive is the manual bundle or a managed generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveMode {
    /// The immutable managed generation archive.
    Managed,
    /// The operator-inspectable manual archive with a wrapper directory.
    Manual,
}

impl ArchiveMode {
    /// Stable mode name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::Manual => "manual",
        }
    }
}

impl FromStr for ArchiveMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "managed" => Ok(Self::Managed),
            "manual" => Ok(Self::Manual),
            other => Err(format!(
                "unknown archive mode: '{other}' (expected managed or manual)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemberKind {
    File,
    Directory,
}

#[derive(Debug, Clone)]
struct Member {
    /// Normalized archive path used as the lookup key.
    name: String,
    /// Original path spelling preserved when copying.
    original_name: String,
    kind: MemberKind,
    mode: u32,
    data: Vec<u8>,
}

impl Member {
    fn is_file(&self) -> bool {
        self.kind == MemberKind::File
    }

    fn is_dir(&self) -> bool {
        self.kind == MemberKind::Directory
    }
}

#[derive(Debug)]
struct Contents {
    members: Vec<Member>,
    index: HashMap<String, usize>,
}

impl Contents {
    fn get(&self, name: &str) -> Option<&Member> {
        self.index.get(name).map(|index| &self.members[*index])
    }

    fn top_level(&self) -> BTreeSet<String> {
        self.members
            .iter()
            .map(|member| {
                member
                    .name
                    .split_once('/')
                    .map_or(member.name.clone(), |(top, _)| top.to_owned())
            })
            .collect()
    }

    fn nonempty_tree(&self, prefix: &str) -> bool {
        let needle = format!("{prefix}/");
        self.members
            .iter()
            .any(|member| member.is_file() && member.name.starts_with(&needle))
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, ArchiveError> {
    Err(ArchiveError::new(message))
}

fn repr(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
}

fn repr_list(values: &BTreeSet<String>) -> String {
    let rendered = values
        .iter()
        .map(|value| repr(value))
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{rendered}]")
}

fn repr_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_owned(),
        Some(Value::String(text)) => repr(text),
        Some(Value::Bool(true)) => "True".to_owned(),
        Some(Value::Bool(false)) => "False".to_owned(),
        Some(other) => other.to_string(),
    }
}

fn cached_regex(
    slot: &'static OnceLock<Result<Regex, String>>,
    pattern: &str,
) -> Result<&'static Regex, ArchiveError> {
    slot.get_or_init(|| Regex::new(pattern).map_err(|error| format!("internal regex: {error}")))
        .as_ref()
        .map_err(|message| ArchiveError::new(message.clone()))
}

fn semver_regex() -> Result<&'static Regex, ArchiveError> {
    cached_regex(&SEMVER_REGEX, SEMVER_PATTERN)
}

fn archive_name_regex() -> Result<&'static Regex, ArchiveError> {
    cached_regex(&ARCHIVE_NAME_REGEX, ARCHIVE_NAME_PATTERN)
}

fn wrapper_regex() -> Result<&'static Regex, ArchiveError> {
    cached_regex(&WRAPPER_REGEX, WRAPPER_PATTERN)
}

fn version_line_regex() -> Result<&'static Regex, ArchiveError> {
    cached_regex(&VERSION_LINE_REGEX, VERSION_LINE_PATTERN)
}

/// Resolves a path the way the CLI reports and opens archives.
#[must_use]
pub fn resolve_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };
    normalize_lexical(&absolute)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    normalized
}

fn normalized(name: &str) -> Result<String, ArchiveError> {
    if name.starts_with('/') {
        return fail(format!("absolute archive path: {}", repr(name)));
    }
    let parts: Vec<&str> = name
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.contains(&"..") {
        return fail(format!("parent-traversing archive path: {}", repr(name)));
    }
    if parts.is_empty() {
        return fail(format!("empty archive path: {}", repr(name)));
    }
    Ok(parts.join("/"))
}

fn read_error(path: &Path, error: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::new(format!(
        "cannot read gzip tar archive {}: {error}",
        path.display()
    ))
}

fn open_error(path: &Path, error: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::new(format!(
        "cannot open gzip tar archive {}: {error}",
        path.display()
    ))
}

fn open_archive(path: &Path) -> Result<Contents, ArchiveError> {
    let file = File::open(path).map_err(|error| open_error(path, error))?;
    let mut archive = tar::Archive::new(GzDecoder::new(file));
    let entries = archive.entries().map_err(|error| read_error(path, error))?;
    let mut members = Vec::new();
    let mut index = HashMap::new();
    for entry in entries {
        let mut entry = entry.map_err(|error| read_error(path, error))?;
        let raw_bytes = entry.path_bytes();
        let raw_name = String::from_utf8_lossy(&raw_bytes).into_owned();
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return fail(format!(
                "links are not allowed in release archives: {}",
                repr(&raw_name)
            ));
        }
        let kind = if entry_type.is_file() {
            MemberKind::File
        } else if entry_type.is_dir() {
            MemberKind::Directory
        } else {
            return fail(format!(
                "unsupported archive entry type for {}",
                repr(&raw_name)
            ));
        };
        let name = normalized(&raw_name)?;
        if index.contains_key(&name) {
            return fail(format!("duplicate archive entry: {}", repr(&name)));
        }
        let mode = entry
            .header()
            .mode()
            .map_err(|error| read_error(path, error))?;
        if mode & 0o022 != 0 {
            let label = if kind == MemberKind::Directory {
                "directory"
            } else {
                "file"
            };
            return fail(format!(
                "{label} {} is group/other writable ({mode:o})",
                repr(&name)
            ));
        }
        let mut data = Vec::new();
        if kind == MemberKind::File {
            entry
                .read_to_end(&mut data)
                .map_err(|error| read_error(path, error))?;
        }
        index.insert(name.clone(), members.len());
        members.push(Member {
            name,
            original_name: raw_name,
            kind,
            mode,
            data,
        });
    }
    Ok(Contents { members, index })
}

fn require_file(
    contents: &Contents,
    name: &str,
    expected_mode: Option<u32>,
) -> Result<(), ArchiveError> {
    let Some(member) = contents.get(name) else {
        return fail(format!("missing required file: {name}"));
    };
    if !member.is_file() {
        return fail(format!("required path is not a regular file: {name}"));
    }
    if let Some(expected) = expected_mode {
        let actual = member.mode & 0o777;
        if actual != expected {
            return fail(format!("{name} has mode {actual:o}, expected {expected:o}"));
        }
    }
    Ok(())
}

fn require_dir(contents: &Contents, name: &str) -> Result<(), ArchiveError> {
    let Some(member) = contents.get(name) else {
        return fail(format!("missing required directory: {name}"));
    };
    if !member.is_dir() {
        return fail(format!("required path is not a directory: {name}"));
    }
    Ok(())
}

fn require_nonempty_tree(contents: &Contents, prefix: &str) -> Result<(), ArchiveError> {
    require_dir(contents, prefix)?;
    if !contents.nonempty_tree(prefix) {
        return fail(format!("required directory has no files: {prefix}"));
    }
    Ok(())
}

fn document_field<'a>(document: &'a Value, key: &str) -> &'a str {
    document
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn read_release_json(contents: &Contents, prefix: &str) -> Result<Value, ArchiveError> {
    let name = if prefix.is_empty() {
        "release.json".to_owned()
    } else {
        format!("{prefix}release.json")
    };
    let Some(member) = contents.get(&name) else {
        return fail(format!("missing required release manifest: {name}"));
    };
    if !member.is_file() {
        return fail(format!("missing required release manifest: {name}"));
    }
    let document: Value = serde_json::from_slice(&member.data)
        .map_err(|error| ArchiveError::new(format!("{name} is not valid JSON: {error}")))?;
    let Some(object) = document.as_object() else {
        return fail(format!("{name} must be a JSON object"));
    };
    let schema = object.get("schema");
    let schema_is_one =
        schema.and_then(Value::as_u64) == Some(1) || schema.and_then(Value::as_f64) == Some(1.0);
    if !schema_is_one {
        return fail(format!(
            "{name} must declare schema 1, found {}",
            repr_value(schema)
        ));
    }
    let version = object.get("version");
    let version_ok = match version.and_then(Value::as_str) {
        Some(value) => semver_regex()?.is_match(value),
        None => false,
    };
    if !version_ok {
        return fail(format!(
            "{name} has an invalid SemVer version: {}",
            repr_value(version)
        ));
    }
    let build_id = object.get("build_id");
    if build_id
        .and_then(Value::as_str)
        .is_none_or(|value| value.trim().is_empty())
    {
        return fail(format!("{name} has an empty build_id"));
    }
    Ok(document)
}

fn expected_version_from_name(archive: &Path) -> Option<String> {
    let name = archive.file_name()?.to_string_lossy();
    let re = archive_name_regex().ok()?;
    let captures = re.captures(&name)?;
    let tag = captures.get(1)?.as_str();
    let version = tag.strip_prefix('v')?;
    let semver = semver_regex().ok()?;
    semver.is_match(version).then(|| version.to_owned())
}

fn workspace_version() -> Option<String> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent()?.parent()?;
    let text = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let pattern = version_line_regex().ok()?;
    let mut in_workspace = false;
    for line in text.lines() {
        if line.trim() == "[workspace.package]" {
            in_workspace = true;
            continue;
        }
        if in_workspace && line.starts_with('[') {
            break;
        }
        if in_workspace && let Some(captures) = pattern.captures(line) {
            return captures.get(1).map(|value| value.as_str().to_owned());
        }
    }
    None
}

fn check_identity(archive: &Path, document: &Value) -> Result<(String, String), ArchiveError> {
    let version = document_field(document, "version");
    let build_id = document_field(document, "build_id");
    let mut expected = std::env::var("ZERODECK_EXPECTED_VERSION")
        .unwrap_or_default()
        .trim()
        .to_owned();
    if expected.is_empty() {
        expected = expected_version_from_name(archive)
            .or_else(workspace_version)
            .unwrap_or_default();
    }
    if !expected.is_empty() && version != expected {
        return fail(format!(
            "release.json version {version} does not match expected {expected}"
        ));
    }
    let expected_build_id = std::env::var("ZERODECK_EXPECTED_BUILD_ID")
        .unwrap_or_default()
        .trim()
        .to_owned();
    if !expected_build_id.is_empty() && build_id != expected_build_id {
        return fail(format!(
            "release.json build_id {} does not match expected {}",
            repr(build_id),
            repr(&expected_build_id)
        ));
    }
    Ok((version.to_owned(), build_id.to_owned()))
}

fn sibling_path(archive: &Path) -> Option<PathBuf> {
    let name = archive.file_name()?.to_string_lossy();
    let directory = archive.parent()?;
    if let Some(stem) = name.strip_suffix(MANAGED_SUFFIX) {
        Some(directory.join(format!("{stem}{ARCHIVE_SUFFIX}")))
    } else {
        name.strip_suffix(ARCHIVE_SUFFIX)
            .map(|stem| directory.join(format!("{stem}{MANAGED_SUFFIX}")))
    }
}

fn read_sibling_identity(archive: &Path) -> Result<Option<(String, String)>, ArchiveError> {
    let Some(sibling) = sibling_path(archive) else {
        return Ok(None);
    };
    if !sibling.is_file() {
        return Ok(None);
    }
    let sibling_name = sibling
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let contents = open_archive(&sibling)?;
    let prefix = if sibling_name.ends_with(MANAGED_SUFFIX) {
        String::new()
    } else {
        let top = contents.top_level();
        let Some(wrapper) = top.iter().next() else {
            return fail("manual archive is empty");
        };
        format!("{wrapper}/")
    };
    let document = read_release_json(&contents, &prefix)?;
    let identity = check_identity(&sibling, &document)?;
    Ok(Some(identity))
}

fn sha256(path: &Path) -> Result<String, ArchiveError> {
    crate::util::sha256_file(path).map_err(|error| ArchiveError::new(error.to_string()))
}

fn validate_checksums(archive: &Path) -> Result<(), ArchiveError> {
    if std::env::var("ZERODECK_SKIP_CHECKSUMS").ok().as_deref() == Some("1") {
        return Ok(());
    }
    let parent = archive.parent().map_or_else(|| Path::new("."), |path| path);
    let sums = parent.join("SHA256SUMS.txt");
    if !sums.is_file() {
        return fail(format!(
            "missing checksum manifest next to archive: {}",
            sums.display()
        ));
    }
    let text = fs::read_to_string(&sums).map_err(|error| {
        ArchiveError::new(format!(
            "cannot read checksum manifest {}: {error}",
            sums.display()
        ))
    })?;
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut seen: HashMap<String, String> = HashMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let digest = parts.next().unwrap_or_default();
        let rest = parts.next().unwrap_or_default().trim_start();
        let digest_ok = digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if rest.is_empty() || !digest_ok {
            return fail(format!("malformed checksum line: {}", repr(line)));
        }
        let name = rest.strip_prefix('*').unwrap_or(rest).to_owned();
        let path = Path::new(&name);
        if name.is_empty()
            || path.is_absolute()
            || path.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return fail(format!(
                "checksum entry must stay inside the release directory: {}",
                repr(&name)
            ));
        }
        if seen.contains_key(&name) {
            return fail(format!("duplicate checksum entry: {name}"));
        }
        seen.insert(name.clone(), digest.to_owned());
        entries.push((name, digest.to_owned()));
    }
    let archive_name = archive
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    if !seen.contains_key(&archive_name) {
        return fail(format!("checksum manifest does not cover {archive_name}"));
    }
    for (name, expected) in &entries {
        let candidate = parent.join(name);
        if !candidate.is_file() {
            return fail(format!(
                "checksum manifest references a missing file: {name}"
            ));
        }
        if &sha256(&candidate)? != expected {
            return fail(format!("checksum mismatch for {name}"));
        }
    }
    if seen.get(&archive_name).map(String::as_str) != Some(sha256(archive)?.as_str()) {
        return fail(format!("checksum mismatch for {archive_name}"));
    }
    Ok(())
}

fn validate_managed(archive: &Path, contents: &Contents) -> Result<(String, String), ArchiveError> {
    let top_level = contents.top_level();
    let expected: BTreeSet<String> = MANAGED_TOP_LEVEL
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    if top_level != expected {
        return fail(format!(
            "managed archive must contain exactly {} at the archive root, found {}",
            repr_list(&expected),
            repr_list(&top_level)
        ));
    }
    require_dir(contents, "bin")?;
    require_file(contents, "bin/zerodeckd", Some(0o755))?;
    require_nonempty_tree(contents, "python")?;
    require_nonempty_tree(contents, "frontend")?;
    let document = read_release_json(contents, "")?;
    let (version, build_id) = check_identity(archive, &document)?;
    if let Some(sibling) = read_sibling_identity(archive)?
        && sibling != (version.clone(), build_id.clone())
    {
        return fail(format!(
            "manual and managed archives were not built from the same inputs: managed={version}/{build_id} manual={}/{}",
            sibling.0, sibling.1
        ));
    }
    Ok((version, build_id))
}

fn validate_manual(
    archive: &Path,
    contents: &Contents,
    current: bool,
) -> Result<(String, String), ArchiveError> {
    let top_level = contents.top_level();
    if top_level.len() != 1 {
        return fail(format!(
            "manual archive must contain exactly one wrapper directory, found {}",
            repr_list(&top_level)
        ));
    }
    let wrapper = top_level.iter().next().cloned().unwrap_or_default();
    let wrapper_re = wrapper_regex()?;
    if !wrapper_re.is_match(&wrapper) {
        return fail(format!(
            "unexpected manual archive wrapper directory: {}",
            repr(&wrapper)
        ));
    }
    if !contents.get(&wrapper).is_some_and(Member::is_dir) {
        return fail(format!(
            "manual archive wrapper is not a directory: {}",
            repr(&wrapper)
        ));
    }
    require_dir(contents, &format!("{wrapper}/bin"))?;
    require_file(contents, &format!("{wrapper}/bin/zerodeckd"), Some(0o755))?;
    require_file(contents, &format!("{wrapper}/bin/zerodeckctl"), Some(0o755))?;
    require_file(
        contents,
        &format!("{wrapper}/bin/zerodeck-install"),
        Some(0o755),
    )?;
    require_file(
        contents,
        &format!("{wrapper}/bin/zerodeck-recover"),
        Some(0o755),
    )?;
    require_file(contents, &format!("{wrapper}/bin/zerodeck"), Some(0o755))?;
    require_file(contents, &format!("{wrapper}/install.sh"), Some(0o755))?;
    require_file(contents, &format!("{wrapper}/trusted-root.json"), None)?;
    require_file(contents, &format!("{wrapper}/LICENSE"), None)?;
    require_file(contents, &format!("{wrapper}/README.md"), None)?;
    require_file(contents, &format!("{wrapper}/docs/RELEASE.md"), None)?;
    if current {
        require_file(contents, &format!("{wrapper}/docs/README.md"), None)?;
        require_file(
            contents,
            &format!("{wrapper}/docs/guides/steamdeck.md"),
            None,
        )?;
        require_file(contents, &format!("{wrapper}/docs/PERFORMANCE.md"), None)?;
        require_file(contents, &format!("{wrapper}/install.sh"), Some(0o755))?;
        require_file(
            contents,
            &format!("{wrapper}/ZeroDeck-Install.desktop"),
            None,
        )?;
    }
    require_nonempty_tree(contents, &format!("{wrapper}/python"))?;
    require_nonempty_tree(contents, &format!("{wrapper}/frontend"))?;
    require_dir(contents, &format!("{wrapper}/systemd"))?;
    for unit in REQUIRED_UNITS {
        require_file(contents, &format!("{wrapper}/systemd/{unit}"), None)?;
    }
    let prefix = format!("{wrapper}/");
    let document = read_release_json(contents, &prefix)?;
    let (version, build_id) = check_identity(archive, &document)?;
    if let Some(sibling) = read_sibling_identity(archive)?
        && sibling != (version.clone(), build_id.clone())
    {
        return fail(format!(
            "manual and managed archives were not built from the same inputs: manual={version}/{build_id} managed={}/{}",
            sibling.0, sibling.1
        ));
    }
    Ok((version, build_id))
}

/// Validates one release archive and returns its `(version, build_id)`.
pub fn validate(
    archive: &Path,
    mode: ArchiveMode,
    current: bool,
) -> Result<(String, String), ArchiveError> {
    let contents = open_archive(archive)?;
    let identity = match mode {
        ArchiveMode::Managed => validate_managed(archive, &contents)?,
        ArchiveMode::Manual => validate_manual(archive, &contents, current)?,
    };
    validate_checksums(archive)?;
    Ok(identity)
}

/// Reads the identity declared by one release archive without checking checksums.
pub fn identity(archive: &Path, mode: ArchiveMode) -> Result<(String, String), ArchiveError> {
    let contents = open_archive(archive)?;
    let prefix = match mode {
        ArchiveMode::Managed => String::new(),
        ArchiveMode::Manual => {
            let top = contents.top_level();
            let Some(wrapper) = top.iter().next() else {
                return fail("manual archive is empty");
            };
            format!("{wrapper}/")
        }
    };
    let document = read_release_json(&contents, &prefix)?;
    Ok((
        document_field(&document, "version").to_owned(),
        document_field(&document, "build_id").to_owned(),
    ))
}

fn write_header(
    builder: &mut tar::Builder<GzEncoder<File>>,
    path: &str,
    kind: MemberKind,
    mode: u32,
    data: &[u8],
) -> Result<(), ArchiveError> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(match kind {
        MemberKind::File => tar::EntryType::Regular,
        MemberKind::Directory => tar::EntryType::Directory,
    });
    header.set_mode(mode);
    header.set_size(if kind == MemberKind::File {
        data.len() as u64
    } else {
        0
    });
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    builder
        .append_data(&mut header, path, data)
        .map_err(|error| ArchiveError::new(format!("cannot write {path}: {error}")))
}

fn copy_members(
    builder: &mut tar::Builder<GzEncoder<File>>,
    contents: &Contents,
    replacement: &HashMap<String, Vec<u8>>,
    drop: &BTreeSet<String>,
    extra: &[(String, Vec<u8>)],
) -> Result<(), ArchiveError> {
    for member in &contents.members {
        if drop.contains(&member.name) {
            continue;
        }
        if let Some(data) = replacement.get(&member.name) {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(member.mode);
            header.set_size(data.len() as u64);
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            builder
                .append_data(&mut header, &member.original_name, data.as_slice())
                .map_err(|error| {
                    ArchiveError::new(format!("cannot write {}: {error}", member.name))
                })?;
        } else if member.is_file() {
            write_header(
                builder,
                &member.original_name,
                MemberKind::File,
                member.mode,
                &member.data,
            )?;
        } else {
            write_header(
                builder,
                &member.original_name,
                MemberKind::Directory,
                member.mode,
                &[],
            )?;
        }
    }
    for (name, data) in extra {
        write_header(builder, name, MemberKind::File, 0o644, data)?;
    }
    Ok(())
}

fn append_symlink(
    builder: &mut tar::Builder<GzEncoder<File>>,
    path: &str,
    target: &str,
) -> Result<(), ArchiveError> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_mode(0o644);
    header.set_size(0);
    header
        .set_link_name(target)
        .map_err(|error| ArchiveError::new(format!("cannot set link target: {error}")))?;
    builder
        .append_data(&mut header, path, &[][..])
        .map_err(|error| ArchiveError::new(format!("cannot write {path}: {error}")))
}

fn append_device(
    builder: &mut tar::Builder<GzEncoder<File>>,
    path: &str,
    major: u32,
    minor: u32,
) -> Result<(), ArchiveError> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Char);
    header.set_mode(0o644);
    header.set_size(0);
    header
        .set_device_major(major)
        .map_err(|error| ArchiveError::new(format!("cannot set device major: {error}")))?;
    header
        .set_device_minor(minor)
        .map_err(|error| ArchiveError::new(format!("cannot set device minor: {error}")))?;
    builder
        .append_data(&mut header, path, &[][..])
        .map_err(|error| ArchiveError::new(format!("cannot write {path}: {error}")))
}

fn append_raw_traversal_entry(
    builder: &mut tar::Builder<GzEncoder<File>>,
    path: &str,
) -> Result<(), ArchiveError> {
    let bytes = path.as_bytes();
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o644);
    header.set_size(0);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    if bytes.len() > header.as_old().name.len() {
        let mut long_header = tar::Header::new_gnu();
        long_header.set_entry_type(tar::EntryType::GNULongName);
        long_header.set_mode(0o644);
        long_header.set_size(u64::try_from(bytes.len() + 1).unwrap_or(u64::MAX));
        long_header.set_mtime(0);
        long_header.set_uid(0);
        long_header.set_gid(0);
        let marker = b"././@LongLink";
        long_header.as_old_mut().name[..marker.len()].copy_from_slice(marker);
        long_header.set_cksum();
        let mut payload = Vec::with_capacity(bytes.len() + 1);
        payload.extend_from_slice(bytes);
        payload.push(0);
        builder
            .append(&long_header, payload.as_slice())
            .map_err(|error| {
                ArchiveError::new(format!("cannot write long name for {path}: {error}"))
            })?;
    }
    let slot = &mut header.as_old_mut().name;
    let copy_len = bytes.len().min(slot.len());
    slot[..copy_len].copy_from_slice(&bytes[..copy_len]);
    header.set_cksum();
    builder
        .append(&header, &[][..])
        .map_err(|error| ArchiveError::new(format!("cannot write {path}: {error}")))
}

#[allow(clippy::too_many_lines)]
/// Produces a deliberately broken copy of an archive for negative tests.
pub fn mutate(
    source: &Path,
    destination: &Path,
    kind: &str,
    mode: ArchiveMode,
) -> Result<(), ArchiveError> {
    let contents = open_archive(source)?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            ArchiveError::new(format!(
                "cannot create destination directory {}: {error}",
                parent.display()
            ))
        })?;
    }
    let output = File::create(destination).map_err(|error| {
        ArchiveError::new(format!(
            "cannot create destination archive {}: {error}",
            destination.display()
        ))
    })?;
    let encoder = GzEncoder::new(output, Compression::new(1));
    let mut builder = tar::Builder::new(encoder);
    let wrapper_prefix = || -> Result<String, ArchiveError> {
        let top = contents.top_level();
        let Some(wrapper) = top.iter().next() else {
            return fail("archive is empty");
        };
        Ok(format!("{wrapper}/"))
    };
    let mut replacement = HashMap::new();
    let drop = BTreeSet::new();
    let extra: Vec<(String, Vec<u8>)> = Vec::new();
    match kind {
        "missing-release" => {
            let mut drop = drop;
            if mode == ArchiveMode::Managed {
                drop.insert("release.json".to_owned());
            } else {
                let prefix = wrapper_prefix()?;
                drop.insert(format!("{prefix}release.json"));
            }
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
        }
        "missing-controller" => {
            let mut drop = drop;
            let prefix = wrapper_prefix()?;
            drop.insert(format!("{prefix}bin/zerodeckctl"));
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
        }
        "missing-component" => {
            let mut drop = drop;
            if mode == ArchiveMode::Managed {
                drop.insert("frontend".to_owned());
            } else {
                let prefix = wrapper_prefix()?;
                let frontend = format!("{prefix}frontend");
                for member in &contents.members {
                    if member.name == frontend || member.name.starts_with(&format!("{frontend}/")) {
                        drop.insert(member.name.clone());
                    }
                }
            }
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
        }
        "mixed-wrapper" => {
            let extra = vec![(
                "unexpected-wrapper/release.json".to_owned(),
                b"{\"schema\":1,\"build_id\":\"x\",\"version\":\"1.0.0\"}\n".to_vec(),
            )];
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
        }
        "build-id-mismatch" => {
            let prefix = if mode == ArchiveMode::Managed {
                String::new()
            } else {
                wrapper_prefix()?
            };
            let mut document = read_release_json(&contents, &prefix)?;
            document["build_id"] = Value::String("tampered-build-id".to_owned());
            let mut bytes = serde_json::to_vec(&document).map_err(|error| {
                ArchiveError::new(format!("cannot encode release.json: {error}"))
            })?;
            bytes.push(b'\n');
            let name = format!("{prefix}release.json");
            replacement.insert(name, bytes);
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
        }
        "link" => {
            let prefix = if mode == ArchiveMode::Managed {
                String::new()
            } else {
                wrapper_prefix()?
            };
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
            append_symlink(&mut builder, &format!("{prefix}evil-link"), "/etc/passwd")?;
        }
        "device" => {
            let prefix = if mode == ArchiveMode::Managed {
                String::new()
            } else {
                wrapper_prefix()?
            };
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
            append_device(&mut builder, &format!("{prefix}evil-device"), 1, 3)?;
        }
        "duplicate" => {
            let prefix = if mode == ArchiveMode::Managed {
                String::new()
            } else {
                wrapper_prefix()?
            };
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
            write_header(
                &mut builder,
                &format!("{prefix}release.json"),
                MemberKind::File,
                0o644,
                b"{\"schema\":1,\"build_id\":\"duplicate\",\"version\":\"0.1.0\"}\n",
            )?;
        }
        "parent" => {
            let prefix = if mode == ArchiveMode::Managed {
                String::new()
            } else {
                wrapper_prefix()?
            };
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
            append_raw_traversal_entry(&mut builder, &format!("{prefix}../escape"))?;
        }
        "parent-long" => {
            let prefix = if mode == ArchiveMode::Managed {
                String::new()
            } else {
                wrapper_prefix()?
            };
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
            let long_path = format!("{prefix}{}../escape", "segment/".repeat(20));
            append_raw_traversal_entry(&mut builder, &long_path)?;
        }
        "legacy-docs" => {
            if mode != ArchiveMode::Manual {
                return fail("legacy docs only make sense for a manual archive");
            }
            let prefix = wrapper_prefix()?;
            let extra = vec![
                (
                    format!("{prefix}docs/COMPATIBILITY.md"),
                    b"# legacy hardware checklist\n".to_vec(),
                ),
                (
                    format!("{prefix}docs/QUALIFICATION.md"),
                    b"# legacy qualification policy\n".to_vec(),
                ),
            ];
            copy_members(&mut builder, &contents, &replacement, &drop, &extra)?;
        }
        other => return fail(format!("unknown mutation: {other}")),
    }
    let encoder = builder
        .into_inner()
        .map_err(|error| ArchiveError::new(format!("cannot finish archive: {error}")))?;
    encoder
        .finish()
        .map_err(|error| ArchiveError::new(format!("cannot finish archive: {error}")))?;
    Ok(())
}
