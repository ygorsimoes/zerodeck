use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use semver::Version;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;
use zerodeck_platform::LayoutError;

use crate::{ReleaseIdentity, UpdateError, UpdateState};

const GENERATIONS_DIR: &str = "generations";
const CURRENT_FILE: &str = "current";
const MAINTENANCE_LOCK_FILE: &str = "maintenance.lock";
const INTEGRITY_SCHEMA: u32 = 1;

/// Result of comparing a generation's content with its authenticated inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityState {
    /// Content matches an inventory generated from an authenticated archive.
    Verified,
    /// The generation predates inventories; its layout/identity is valid but content is unproven.
    LegacyUnverified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum IntegrityKind {
    File,
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct IntegrityEntry {
    path: String,
    kind: IntegrityKind,
    size: u64,
    #[serde(default)]
    mode: u32,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GenerationIntegrity {
    schema: u32,
    generation: GenerationId,
    version: String,
    build_id: String,
    entries: Vec<IntegrityEntry>,
}

impl GenerationIntegrity {
    pub(crate) fn from_tree(generation: &GenerationId, tree: &Path) -> Result<Self, UpdateError> {
        let manifest = tree.join("release.json");
        let document: serde_json::Value =
            serde_json::from_slice(&fs::read(&manifest).map_err(|source| UpdateError::Io {
                path: manifest.clone(),
                source,
            })?)?;
        let version = document
            .get("version")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                UpdateError::InvalidReleaseManifest("release.json has no version".to_owned())
            })?
            .to_owned();
        let build_id = document
            .get("build_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                UpdateError::InvalidReleaseManifest("release.json has no build_id".to_owned())
            })?
            .to_owned();
        let mut entries = Vec::new();
        collect_integrity_entries(tree, Path::new(""), &mut entries).map_err(|reason| {
            UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason,
            }
        })?;
        Ok(Self {
            schema: INTEGRITY_SCHEMA,
            generation: generation.clone(),
            version,
            build_id,
            entries,
        })
    }

    fn verify_tree(&self, tree: &Path) -> Result<(), String> {
        let mut actual = Vec::new();
        collect_integrity_entries(tree, Path::new(""), &mut actual)?;
        if actual.len() != self.entries.len() {
            return Err(format!(
                "entry count differs: expected {}, found {}",
                self.entries.len(),
                actual.len()
            ));
        }
        for (expected, found) in self.entries.iter().zip(&actual) {
            if expected.path != found.path || expected.kind != found.kind {
                return Err(format!(
                    "entry mismatch: expected {} {:?}, found {} {:?}",
                    expected.path, expected.kind, found.path, found.kind
                ));
            }
            if expected.size != found.size
                || (expected.kind == IntegrityKind::File
                    && (expected.mode != found.mode || expected.sha256 != found.sha256))
            {
                return Err(format!(
                    "content or permissions changed for `{}`",
                    expected.path
                ));
            }
        }
        Ok(())
    }
}

fn collect_integrity_entries(
    tree: &Path,
    relative: &Path,
    entries: &mut Vec<IntegrityEntry>,
) -> Result<(), String> {
    let directory = tree.join(relative);
    let mut children: Vec<_> = fs::read_dir(&directory)
        .map_err(|error| format!("cannot read `{}`: {error}", directory.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()
        .map_err(|error| format!("cannot read `{}`: {error}", directory.display()))?;
    children.sort();
    for path in children {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("non-UTF-8 entry under `{}`", directory.display()))?;
        let child_relative = relative.join(name);
        let display = child_relative.to_string_lossy().replace('\\', "/");
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect `{}`: {error}", path.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("generation contains symlink `{display}`"));
        }
        if metadata.is_dir() {
            entries.push(IntegrityEntry {
                path: display,
                kind: IntegrityKind::Directory,
                size: 0,
                mode: 0,
                sha256: None,
            });
            collect_integrity_entries(tree, &child_relative, entries)?;
        } else if metadata.is_file() {
            use std::os::unix::fs::PermissionsExt as _;
            let mut file =
                File::open(&path).map_err(|error| format!("cannot open `{display}`: {error}"))?;
            let mut hasher = Sha256::new();
            let mut buffer = vec![0_u8; 64 * 1024];
            loop {
                let read = file
                    .read(&mut buffer)
                    .map_err(|error| format!("cannot hash `{display}`: {error}"))?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
            entries.push(IntegrityEntry {
                path: display,
                kind: IntegrityKind::File,
                size: metadata.len(),
                mode: metadata.permissions().mode() & 0o777,
                sha256: Some(hex::encode(hasher.finalize())),
            });
        } else {
            return Err(format!("generation contains special file `{display}`"));
        }
    }
    Ok(())
}

/// A validated lowercase SHA-256 generation digest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GenerationId(String);

impl GenerationId {
    /// Validates a lowercase 64-character SHA-256 hex digest.
    pub fn new(value: impl Into<String>) -> Result<Self, UpdateError> {
        let value = value.into();
        let valid = value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if !valid {
            return Err(UpdateError::InvalidGenerationId(value));
        }
        Ok(Self(value))
    }

    /// Returns the digest as a lowercase hex string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GenerationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for GenerationId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for GenerationId {
    type Err = UpdateError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl Serialize for GenerationId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for GenerationId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

/// Release identity recorded in an immutable generation's `release.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationRelease {
    build_id: String,
    version: Version,
    data_schema: u32,
}

impl GenerationRelease {
    /// Release version packaged in the generation.
    #[must_use]
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// Embedded build identity packaged in the generation.
    #[must_use]
    pub fn build_id(&self) -> &str {
        &self.build_id
    }

    /// Data schema understood by this generation.
    #[must_use]
    pub fn data_schema(&self) -> u32 {
        self.data_schema
    }
}

/// A validated immutable generation and the paths owned by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationLayout {
    root: PathBuf,
    binary: PathBuf,
    release: GenerationRelease,
}

impl GenerationLayout {
    /// Canonical generation directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The packaged `bin/zerodeckd` executable.
    #[must_use]
    pub fn binary(&self) -> &Path {
        &self.binary
    }

    /// The release identity recorded in `release.json`.
    #[must_use]
    pub fn release(&self) -> &GenerationRelease {
        &self.release
    }

    /// Expected readiness identity for this generation.
    #[must_use]
    pub fn identity(&self) -> ReleaseIdentity {
        ReleaseIdentity::new(self.release.version.clone(), self.release.build_id.clone())
    }
}

/// Immutable loader generations under one owned root and their active reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationStore {
    root: PathBuf,
    generations: PathBuf,
    current: PathBuf,
}

impl GenerationStore {
    /// Opens the generation store rooted at `root`, creating its generations directory.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, UpdateError> {
        Self::open(root.as_ref(), true)
    }

    /// Opens an existing generation store without creating or repairing directories.
    ///
    /// `zerodeckctl status` uses this so a read-only summary never mutates the host layout.
    pub fn open_existing(root: impl AsRef<Path>) -> Result<Self, UpdateError> {
        Self::open(root.as_ref(), false)
    }

    fn open(root: &Path, create: bool) -> Result<Self, UpdateError> {
        let requested = root;
        let root = fs::canonicalize(requested).map_err(|source| UpdateError::Io {
            path: requested.to_path_buf(),
            source,
        })?;
        // A root daemon reads release files from here. Never accept a root reachable through a
        // user-writable or symlinked ancestor; unprivileged development runs are exempt.
        #[cfg(unix)]
        zerodeck_platform::ensure_root_owned_ancestors(&root)
            .map_err(|violation| UpdateError::UnsafeRoot(violation.to_string()))?;

        let generations_path = root.join(GENERATIONS_DIR);
        if create {
            fs::create_dir_all(&generations_path).map_err(|source| UpdateError::Io {
                path: generations_path.clone(),
                source,
            })?;
        }
        // `status` opens an existing root without creating anything. A missing generations
        // directory is an empty store, not a reason to fail the read-only summary.
        let generations = if !create && !generations_path.exists() {
            generations_path
        } else {
            fs::canonicalize(&generations_path).map_err(|source| UpdateError::Io {
                path: generations_path.clone(),
                source,
            })?
        };
        if !generations.starts_with(&root) {
            return Err(UpdateError::PathEscape {
                path: generations,
                root,
            });
        }

        Ok(Self {
            current: root.join(CURRENT_FILE),
            root,
            generations,
        })
    }

    /// Returns the canonical update root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the maintenance lock shared with `zerodeckctl update` and recovery.
    #[must_use]
    pub fn lock_path(&self) -> PathBuf {
        self.root.join(MAINTENANCE_LOCK_FILE)
    }

    /// Returns the directory reserved for `generation`.
    #[must_use]
    pub fn generation_dir(&self, generation: &GenerationId) -> PathBuf {
        self.generations.join(generation.as_str())
    }

    /// Reads and validates the active generation reference without requiring the generation.
    ///
    /// Recovery uses this to observe an interrupted switch even when the target directory is
    /// missing or corrupt.
    pub fn current_reference(&self) -> Result<Option<GenerationId>, UpdateError> {
        let reference = match fs::read_to_string(&self.current) {
            Ok(reference) => reference,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(UpdateError::Io {
                    path: self.current.clone(),
                    source,
                });
            }
        };
        GenerationId::new(reference.trim()).map(Some)
    }

    /// Reads the active generation reference, or `None` before the first switch.
    pub fn current(&self) -> Result<Option<GenerationId>, UpdateError> {
        let Some(generation) = self.current_reference()? else {
            return Ok(None);
        };
        self.ensure_generation(&generation)?;
        Ok(Some(generation))
    }

    /// Removes the active reference so the daemon unit cannot start.
    ///
    /// This is the fail-closed terminal state when activation failed and no good previous
    /// generation exists. It is idempotent and leaves every generation directory untouched.
    pub fn clear_current(&self) -> Result<(), UpdateError> {
        match fs::remove_file(&self.current) {
            Ok(()) => {}
            Err(source) if source.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(UpdateError::Io {
                    path: self.current.clone(),
                    source,
                });
            }
        }
        sync_directory(&self.root).map_err(|source| UpdateError::Io {
            path: self.root.clone(),
            source,
        })
    }

    /// Verifies the complete immutable layout of `generation`.
    ///
    /// The generation directory, binary, Python host and frontend asset directories must be real
    /// (not symlinks), stay inside the generation root, and the manifest must be schema 1.
    pub fn verify_generation(
        &self,
        generation: &GenerationId,
    ) -> Result<GenerationLayout, UpdateError> {
        let requested = self.generation_dir(generation);
        let metadata = match fs::symlink_metadata(&requested) {
            Ok(metadata) => metadata,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(UpdateError::MissingGeneration(generation.clone()));
            }
            Err(source) => {
                return Err(UpdateError::Io {
                    path: requested.clone(),
                    source,
                });
            }
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(UpdateError::CorruptGeneration(generation.clone()));
        }
        let root = fs::canonicalize(&requested).map_err(|source| UpdateError::Io {
            path: requested.clone(),
            source,
        })?;
        if !root.starts_with(&self.generations) {
            return Err(UpdateError::PathEscape {
                path: root,
                root: self.generations.clone(),
            });
        }

        let platform = zerodeck_platform::GenerationLayout::open(&root)
            .map_err(|error| layout_error(generation, error))?;
        let manifest = platform.manifest();
        let version = Version::parse(&manifest.version)
            .map_err(|error| UpdateError::InvalidReleaseManifest(error.to_string()))?;

        Ok(GenerationLayout {
            root,
            binary: platform.daemon().to_path_buf(),
            release: GenerationRelease {
                build_id: manifest.build_id.clone(),
                version,
                data_schema: manifest.data_schema,
            },
        })
    }

    /// Returns the root-owned integrity inventory path for `generation`.
    #[must_use]
    pub fn integrity_path(&self, generation: &GenerationId) -> PathBuf {
        self.root
            .join("state")
            .join("integrity")
            .join(format!("{}.json", generation.as_str()))
    }

    /// Compares a generation with its authenticated inventory.
    ///
    /// A missing inventory is reported as [`IntegrityState::LegacyUnverified`] instead of
    /// treating current files as authoritative. Corrupt inventories and content mismatches fail.
    pub fn verify_integrity(
        &self,
        generation: &GenerationId,
    ) -> Result<(GenerationLayout, IntegrityState), UpdateError> {
        let layout = self.verify_generation(generation)?;
        let path = self.integrity_path(generation);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Ok((layout, IntegrityState::LegacyUnverified));
            }
            Err(source) => return Err(UpdateError::Io { path, source }),
        };
        let integrity: GenerationIntegrity =
            serde_json::from_slice(&bytes).map_err(|error| UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason: format!("invalid inventory: {error}"),
            })?;
        if integrity.schema != INTEGRITY_SCHEMA || integrity.generation != *generation {
            return Err(UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason: "inventory schema or generation binding is invalid".to_owned(),
            });
        }
        if integrity.version != layout.release().version().to_string()
            || integrity.build_id != layout.release().build_id()
        {
            return Err(UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason: "inventory identity differs from release.json".to_owned(),
            });
        }
        integrity
            .verify_tree(layout.root())
            .map_err(|reason| UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason,
            })?;
        Ok((layout, IntegrityState::Verified))
    }

    /// Requires an authenticated inventory and verifies the complete generation content.
    pub fn verify_integrity_required(
        &self,
        generation: &GenerationId,
    ) -> Result<GenerationLayout, UpdateError> {
        let (layout, state) = self.verify_integrity(generation)?;
        if state != IntegrityState::Verified {
            return Err(UpdateError::IntegrityUnverified(generation.clone()));
        }
        Ok(layout)
    }

    pub(crate) fn prepare_integrity(
        generation: &GenerationId,
        tree: &Path,
    ) -> Result<GenerationIntegrity, UpdateError> {
        GenerationIntegrity::from_tree(generation, tree)
    }

    /// Records an inventory for a tree the caller has already authenticated.
    ///
    /// Production installers call this only with extracted verified archives. It is hidden to keep
    /// that trust boundary explicit while lifecycle integration tests can certify fixtures.
    #[doc(hidden)]
    pub fn record_authenticated_tree(
        &self,
        generation: &GenerationId,
        tree: &Path,
    ) -> Result<(), UpdateError> {
        let integrity = Self::prepare_integrity(generation, tree)?;
        self.write_integrity(generation, &integrity)
    }

    pub(crate) fn write_integrity(
        &self,
        generation: &GenerationId,
        integrity: &GenerationIntegrity,
    ) -> Result<(), UpdateError> {
        if integrity.generation != *generation {
            return Err(UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason: "inventory was generated for another generation".to_owned(),
            });
        }
        let path = self.integrity_path(generation);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut bytes = serde_json::to_vec_pretty(integrity)?;
        bytes.push(b'\n');
        zerodeck_platform::atomic_write_mode(&path, &bytes, 0o600)?;
        if let Some(parent) = path.parent() {
            sync_directory(parent).map_err(|source| UpdateError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        Ok(())
    }

    pub(crate) fn verify_tree_matches(
        generation: &GenerationId,
        tree: &Path,
        integrity: &GenerationIntegrity,
    ) -> Result<(), UpdateError> {
        if integrity.generation != *generation {
            return Err(UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason: "inventory was generated for another generation".to_owned(),
            });
        }
        integrity
            .verify_tree(tree)
            .map_err(|reason| UpdateError::IntegrityMismatch {
                generation: generation.clone(),
                reason,
            })
    }

    /// Removes a generation directory without ever leaving a half-deleted tree under its name.
    ///
    /// The directory is renamed to `.trash-<uuid>` first (atomic), so a crash during the recursive
    /// delete leaves only trash that [`Self::sweep`] removes later.
    pub(crate) fn discard(&self, path: &Path) -> Result<(), UpdateError> {
        let trash = self.generations.join(format!(".trash-{}", Uuid::new_v4()));
        fs::rename(path, &trash).map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        sync_directory(&self.generations).map_err(|source| UpdateError::Io {
            path: self.generations.clone(),
            source,
        })?;
        fs::remove_dir_all(&trash).map_err(|source| UpdateError::Io {
            path: trash,
            source,
        })
    }

    /// Removes leftovers of interrupted operations: `.trash-*` from a crashed garbage collection
    /// and `.staging-*` from an interrupted extraction.
    ///
    /// Callers hold the exclusive maintenance lock, which every staging operation also holds.
    pub fn sweep(&self) -> Result<(), UpdateError> {
        let entries = fs::read_dir(&self.generations).map_err(|source| UpdateError::Io {
            path: self.generations.clone(),
            source,
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| UpdateError::Io {
                path: self.generations.clone(),
                source,
            })?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !(name.starts_with(".trash-") || name.starts_with(".staging-")) {
                continue;
            }
            let path = entry.path();
            let is_dir = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
            let removed = if is_dir {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            removed.map_err(|source| UpdateError::Io { path, source })?;
        }
        Ok(())
    }

    /// Atomically switches the active reference to `generation`.
    pub fn switch_to(&self, generation: &GenerationId) -> Result<(), UpdateError> {
        self.switch_to_with(generation, sync_directory)
    }

    /// Switches the active reference using `sync_directory` as the durability barrier.
    ///
    /// This exists so fault tests can observe the window where the rename is already visible but
    /// its directory sync fails. Production callers use [`Self::switch_to`].
    #[doc(hidden)]
    pub fn switch_to_with<F>(
        &self,
        generation: &GenerationId,
        sync_directory: F,
    ) -> Result<(), UpdateError>
    where
        F: FnOnce(&Path) -> io::Result<()>,
    {
        self.ensure_generation(generation)?;

        let temp = self
            .root
            .join(format!(".{CURRENT_FILE}.tmp.{}", Uuid::new_v4()));
        let write_result = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(generation.as_str().as_bytes())?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &self.current)?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&temp);
            return Err(UpdateError::Io {
                path: self.current.clone(),
                source,
            });
        }

        sync_directory(&self.root).map_err(|source| UpdateError::Io {
            path: self.root.clone(),
            source,
        })
    }

    /// Deletes generations that are not confirmed, a rollback target, pending, active, or staged.
    ///
    /// Persisted state can lag the active reference after an interrupted switch, so `current` is
    /// read from disk instead of inferred from `last_confirmed`. `staged` carries an authorized
    /// candidate that has not been activated yet. Callers must hold the exclusive maintenance
    /// guard so a concurrent stage cannot race this collection.
    pub fn gc(&self, state: &UpdateState, staged: &[GenerationId]) -> Result<(), UpdateError> {
        let mut keep = BTreeSet::new();
        if let Some(generation) = state.confirmed_generation() {
            keep.insert(generation.clone());
        }
        if let Some(generation) = &state.rollback_target {
            keep.insert(generation.clone());
        }
        if let Some(pending) = &state.pending {
            if let Some(previous) = pending.previous() {
                keep.insert(previous.clone());
            }
            if let Some(candidate) = pending.runtime_candidate() {
                keep.insert(candidate.clone());
            }
        }
        if let Some(preview) = &state.preview {
            // The pre-preview anchor is the offline return target even after several previews.
            keep.insert(preview.digest.clone());
            if let Some(anchor) = &preview.anchor {
                keep.insert(anchor.generation.clone());
            }
            if let Some(previous) = &preview.previous_preview {
                keep.insert(previous.clone());
            }
        }
        if let Some(current) = self.current_reference()? {
            keep.insert(current);
        }
        keep.extend(staged.iter().cloned());
        // A quarantined digest stays on disk until an operator releases it: `unquarantine`
        // must never find the generation already deleted.
        keep.extend(state.quarantined.iter().cloned());

        let entries = fs::read_dir(&self.generations).map_err(|source| UpdateError::Io {
            path: self.generations.clone(),
            source,
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| UpdateError::Io {
                path: self.generations.clone(),
                source,
            })?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(generation) = GenerationId::new(name) else {
                continue;
            };
            if keep.contains(&generation) {
                continue;
            }

            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(|source| UpdateError::Io {
                path: path.clone(),
                source,
            })?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                continue;
            }
            self.discard(&path)?;
            match fs::remove_file(self.integrity_path(&generation)) {
                Ok(()) => {}
                Err(source) if source.kind() == io::ErrorKind::NotFound => {}
                Err(source) => {
                    eprintln!(
                        "zerodeck: could not remove stale integrity inventory for {generation}: {source}"
                    );
                }
            }
        }
        self.sweep()?;

        sync_directory(&self.generations).map_err(|source| UpdateError::Io {
            path: self.generations.clone(),
            source,
        })
    }

    fn ensure_generation(&self, generation: &GenerationId) -> Result<(), UpdateError> {
        let path = self.generation_dir(generation);
        let canonical = match fs::canonicalize(&path) {
            Ok(canonical) => canonical,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(UpdateError::MissingGeneration(generation.clone()));
            }
            Err(source) => return Err(UpdateError::Io { path, source }),
        };

        if !canonical.starts_with(&self.generations) {
            return Err(UpdateError::PathEscape {
                path: canonical,
                root: self.root.clone(),
            });
        }
        let metadata = fs::metadata(&canonical).map_err(|source| UpdateError::Io {
            path: canonical.clone(),
            source,
        })?;
        if !metadata.is_dir() {
            return Err(UpdateError::MissingGeneration(generation.clone()));
        }
        Ok(())
    }
}

fn layout_error(generation: &GenerationId, error: LayoutError) -> UpdateError {
    match error {
        LayoutError::Manifest(error) => UpdateError::InvalidReleaseManifest(error.to_string()),
        LayoutError::Io { path, source } => UpdateError::Io { path, source },
        LayoutError::Missing(_) | LayoutError::BadEntry(_) | LayoutError::BadMode(_) => {
            UpdateError::CorruptGeneration(generation.clone())
        }
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use uuid::Uuid;

    use super::{GenerationId, GenerationStore, IntegrityState};
    use crate::{PendingTransaction, TransactionPhase, UpdateError, UpdateState};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "zerodeck-generation-{label}-{}-{}",
                std::process::id(),
                NEXT_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn generation_id(fill: char) -> GenerationId {
        GenerationId::new(fill.to_string().repeat(64)).expect("valid generation id")
    }

    #[test]
    fn generation_id_requires_lowercase_sha256_hex() {
        assert!(GenerationId::new("a".repeat(64)).is_ok());
        for invalid in ["A".repeat(64), "a".repeat(63), "g".repeat(64)] {
            let err = GenerationId::new(invalid).expect_err("must reject invalid digest");
            assert!(matches!(err, UpdateError::InvalidGenerationId(_)));
        }
    }

    #[test]
    fn clear_current_is_idempotent_and_keeps_generation_directories() {
        let dir = TestDir::new("clear-current");
        let store = GenerationStore::new(&dir.0).expect("open generation store");
        let generation = generation_id('a');
        fs::create_dir(store.generation_dir(&generation)).expect("create generation");

        store.clear_current().expect("clear an absent reference");
        store.switch_to(&generation).expect("activate generation");
        store.clear_current().expect("clear the active reference");
        assert_eq!(store.current_reference().expect("read reference"), None);
        store.clear_current().expect("clearing again is idempotent");
        assert!(store.generation_dir(&generation).is_dir());
    }

    #[test]
    fn verify_generation_requires_the_complete_immutable_layout() {
        let dir = TestDir::new("verify-layout");
        let store = GenerationStore::new(&dir.0).expect("open generation store");
        let generation = generation_id('a');
        let root = store.generation_dir(&generation);
        fs::create_dir_all(root.join("bin")).expect("create bin");
        fs::create_dir(root.join("python")).expect("create python");
        fs::create_dir(root.join("frontend")).expect("create frontend");
        let binary = root.join("bin/zerodeckd");
        fs::write(&binary, b"#!/bin/sh\n").expect("write binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))
                .expect("make binary executable");
        }
        fs::write(
            root.join("release.json"),
            br#"{"schema":1,"build_id":"build-a","version":"1.2.3"}"#,
        )
        .expect("write manifest");

        let layout = store
            .verify_generation(&generation)
            .expect("valid layout resolves");
        assert_eq!(layout.release().build_id(), "build-a");
        assert_eq!(layout.release().version().to_string(), "1.2.3");
        assert_eq!(layout.identity().build_id, "build-a");

        fs::remove_dir(root.join("python")).expect("remove python");
        let error = store
            .verify_generation(&generation)
            .expect_err("an incomplete layout must fail");
        assert!(matches!(error, UpdateError::CorruptGeneration(id) if id == generation));
    }

    fn write_valid_generation(root: &std::path::Path) {
        fs::create_dir_all(root.join("bin")).expect("create bin");
        fs::create_dir_all(root.join("python")).expect("create python");
        fs::create_dir_all(root.join("frontend")).expect("create frontend");
        let binary = root.join("bin/zerodeckd");
        fs::write(&binary, b"#!/bin/sh\n").expect("write binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))
                .expect("make binary executable");
        }
        fs::write(root.join("frontend/index.js"), b"console.log('ok');\n").expect("frontend");
        fs::write(
            root.join("release.json"),
            br#"{"schema":1,"build_id":"build-a","version":"1.2.3"}"#,
        )
        .expect("write manifest");
    }

    #[test]
    fn integrity_inventory_detects_changed_missing_and_unexpected_files() {
        let dir = TestDir::new("integrity");
        let store = GenerationStore::new(&dir.0).expect("open generation store");
        let generation = generation_id('a');
        let root = store.generation_dir(&generation);
        write_valid_generation(&root);
        let integrity = GenerationStore::prepare_integrity(&generation, &root).expect("inventory");
        store
            .write_integrity(&generation, &integrity)
            .expect("write inventory");
        assert_eq!(
            store.verify_integrity(&generation).expect("verified").1,
            IntegrityState::Verified
        );

        fs::write(root.join("frontend/index.js"), b"changed\n").expect("tamper");
        let error = store
            .verify_integrity(&generation)
            .expect_err("modified content must fail");
        assert!(matches!(error, UpdateError::IntegrityMismatch { .. }));
        assert!(store.verify_integrity_required(&generation).is_err());

        fs::write(root.join("frontend/index.js"), b"console.log('ok');\n").expect("restore");
        fs::write(root.join("frontend/unexpected.js"), b"extra\n").expect("unexpected file");
        assert!(store.verify_integrity(&generation).is_err());
        fs::remove_file(root.join("frontend/unexpected.js")).expect("remove unexpected");
        fs::remove_file(root.join("frontend/index.js")).expect("remove expected");
        assert!(store.verify_integrity(&generation).is_err());
        fs::write(root.join("frontend/index.js"), b"console.log('ok');\n").expect("restore");
        fs::write(store.integrity_path(&generation), b"not json").expect("corrupt inventory");
        assert!(store.verify_integrity(&generation).is_err());
    }

    #[test]
    fn legacy_generation_without_inventory_is_explicitly_unverified() {
        let dir = TestDir::new("legacy-integrity");
        let store = GenerationStore::new(&dir.0).expect("open generation store");
        let generation = generation_id('a');
        let root = store.generation_dir(&generation);
        write_valid_generation(&root);
        let (_, state) = store
            .verify_integrity(&generation)
            .expect("structural legacy");
        assert_eq!(state, IntegrityState::LegacyUnverified);
        let error = store
            .verify_integrity_required(&generation)
            .expect_err("missing inventory cannot prove integrity");
        assert!(matches!(error, UpdateError::IntegrityUnverified(id) if id == generation));
    }

    #[test]
    fn gc_keeps_confirmed_rollback_and_pending_generations() {
        let dir = TestDir::new("gc");
        let store = GenerationStore::new(&dir.0).expect("open generation store");
        let confirmed = generation_id('a');
        let rollback = generation_id('b');
        let pending_previous = generation_id('c');
        let pending_candidate = generation_id('d');
        let orphan = generation_id('e');
        for generation in [
            &confirmed,
            &rollback,
            &pending_previous,
            &pending_candidate,
            &orphan,
        ] {
            fs::create_dir(store.generation_dir(generation)).expect("create generation");
        }

        let state = UpdateState {
            confirmed: Some(crate::ConfirmedGeneration::unknown(confirmed.clone())),
            rollback_target: Some(rollback.clone()),
            pending: Some(PendingTransaction {
                was_running: true,
                start_attempted: true,
                ..PendingTransaction::runtime(
                    Uuid::new_v4(),
                    Some(pending_previous.clone()),
                    pending_candidate.clone(),
                    TransactionPhase::Switched,
                )
            }),
            ..UpdateState::new()
        };

        store.gc(&state, &[]).expect("collect stale generations");

        for generation in [&confirmed, &rollback, &pending_previous, &pending_candidate] {
            assert!(
                store.generation_dir(generation).is_dir(),
                "protected generation {generation} must survive"
            );
        }
        assert!(!store.generation_dir(&orphan).exists());
    }

    #[test]
    fn gc_keeps_the_active_reference_and_staged_candidates() {
        let dir = TestDir::new("gc-current");
        let store = GenerationStore::new(&dir.0).expect("open generation store");
        let confirmed = generation_id('a');
        let current = generation_id('b');
        let staged = generation_id('c');
        let orphan = generation_id('d');
        for generation in [&confirmed, &current, &staged, &orphan] {
            fs::create_dir(store.generation_dir(generation)).expect("create generation");
        }
        store.switch_to(&current).expect("activate current");

        let state = UpdateState {
            confirmed: Some(crate::ConfirmedGeneration::unknown(confirmed.clone())),
            ..UpdateState::new()
        };
        store
            .gc(&state, std::slice::from_ref(&staged))
            .expect("collect stale generations");

        assert!(store.generation_dir(&confirmed).is_dir());
        assert!(
            store.generation_dir(&current).is_dir(),
            "the on-disk active reference must survive a stale state document"
        );
        assert!(
            store.generation_dir(&staged).is_dir(),
            "an authorized staged candidate must survive"
        );
        assert!(!store.generation_dir(&orphan).exists());
    }
}
