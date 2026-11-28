//! Offline, administrator-controlled adoption of privileged plugin code.
//!
//! The daemon refuses to install or replace a `"root"` plugin through its authenticated RPC
//! interface: that interface is reachable from the Steam UI while the daemon runs as root. Adopting
//! privileged code is therefore an explicit root-only command that verifies a local archive, its
//! digest and its manifest before atomically publishing it into a root-controlled plugin store.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use zerodeck_platform::{check_secure_ancestors, current_process_identity};
use zerodeck_protocol::PluginManifest;

use crate::UpdateError;

/// Largest archive the command accepts.
pub const MAX_ADOPTION_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
/// Largest total uncompressed size the command accepts.
pub const MAX_ADOPTION_UNCOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;
/// Largest entry count the command accepts.
pub const MAX_ADOPTION_ENTRIES: usize = 20_000;

/// Inputs for [`adopt_plugin`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptPluginRequest {
    /// Root-controlled plugin store (`PRIVILEGED_PATH` without the trailing `plugins`).
    pub plugin_root: PathBuf,
    /// Absolute path to a local plugin ZIP.
    pub archive: PathBuf,
    /// Expected SHA-256 of the archive; matches `loader/install_plugin`'s fail-closed rule.
    pub sha256: String,
    /// Directory name inside `plugin_root`.
    pub directory: String,
    /// Expected `plugin.json` `name`, so a swapped archive cannot take over another identity.
    pub expected_name: String,
}

/// Result of a successful adoption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptionOutcome {
    pub name: String,
    pub directory: String,
    pub sha256: String,
    pub replaced: bool,
}

fn refuse(reason: impl Into<String>) -> UpdateError {
    UpdateError::UnsafeRoot(format!("adopt-plugin: {}", reason.into()))
}

/// Rejects anything that is not one plain directory component.
pub fn validate_directory(name: &str) -> Result<(), UpdateError> {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(part)), None) if part == name && !name.is_empty() => Ok(()),
        _ => Err(refuse(format!("`{name}` is not a single directory name"))),
    }
}

/// Hex SHA-256 of an archive, matching the digest the command requires.
#[must_use]
pub fn adoption_digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Constant-time comparison of a lower-case hex SHA-256 digest.
pub fn digest_matches(actual: &str, expected: &str) -> bool {
    let actual = actual.trim().to_ascii_lowercase();
    let expected = expected.trim().to_ascii_lowercase();
    if actual.len() != expected.len() || actual.len() != 64 {
        return false;
    }
    actual
        .bytes()
        .zip(expected.bytes())
        .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// Validates that `root` is a root-owned, non-symlinked, non-writable directory outside the loader
/// generations.
pub fn validate_plugin_root(root: &Path, loader_root: Option<&Path>) -> Result<(), UpdateError> {
    if !root.is_absolute() {
        return Err(refuse("the plugin root must be an absolute path"));
    }
    let link_meta = fs::symlink_metadata(root).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if link_meta.file_type().is_symlink() {
        return Err(refuse("the plugin root must not be a symlink"));
    }
    let canonical = fs::canonicalize(root).map_err(|source| UpdateError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if let Some(loader_root) = loader_root {
        let loader_root =
            fs::canonicalize(loader_root).unwrap_or_else(|_| loader_root.to_path_buf());
        if canonical.starts_with(&loader_root) {
            return Err(refuse(
                "the plugin root must live outside the immutable loader generations",
            ));
        }
    }
    check_secure_ancestors(&canonical).map_err(|err| refuse(err.to_string()))?;
    let meta = fs::metadata(&canonical).map_err(|source| UpdateError::Io {
        path: canonical.clone(),
        source,
    })?;
    if !meta.is_dir() {
        return Err(refuse("the plugin root is not a directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != 0 {
            return Err(refuse("the plugin root must be owned by root"));
        }
        if meta.mode() & 0o022 != 0 {
            return Err(refuse(
                "the plugin root must not be group- or world-writable",
            ));
        }
    }
    Ok(())
}

fn bounded_bytes(path: &Path) -> Result<Vec<u8>, UpdateError> {
    if !path.is_absolute() {
        return Err(refuse("the archive path must be absolute"));
    }
    // Open once and bound the read: `metadata` followed by `read` would let a swapped file grow
    // between the check and the read.
    let file = fs::File::open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let meta = file.metadata().map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !meta.is_file() {
        return Err(refuse("the archive is not a regular file"));
    }
    let mut bytes = Vec::new();
    let mut limited = file.take(MAX_ADOPTION_ARCHIVE_BYTES + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > MAX_ADOPTION_ARCHIVE_BYTES {
        return Err(refuse("the archive exceeds the adoption size limit"));
    }
    Ok(bytes)
}

/// Extracts a validated archive into `staging` and returns its manifest.
fn extract_into(staging: &Path, bytes: &[u8]) -> Result<PluginManifest, UpdateError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|err| refuse(format!("invalid ZIP archive: {err}")))?;
    if archive.len() > MAX_ADOPTION_ENTRIES {
        return Err(refuse("the archive has too many entries"));
    }

    let mut total: u64 = 0;
    let mut names = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|err| refuse(format!("invalid ZIP entry: {err}")))?;
        if entry.is_symlink() {
            return Err(refuse("the archive contains a symlink"));
        }
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| refuse("the archive contains a path escape"))?;
        total = total.saturating_add(entry.size());
        if total > MAX_ADOPTION_UNCOMPRESSED_BYTES {
            return Err(refuse("the archive exceeds the uncompressed size limit"));
        }
        names.push(relative);
    }

    fs::create_dir(staging).map_err(|source| UpdateError::Io {
        path: staging.to_path_buf(),
        source,
    })?;
    for (index, relative) in names.iter().enumerate() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| refuse(format!("invalid ZIP entry: {err}")))?;
        let destination = staging.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&destination).map_err(|source| UpdateError::Io {
                path: destination.clone(),
                source,
            })?;
            continue;
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|source| UpdateError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut data = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0));
        entry
            .read_to_end(&mut data)
            .map_err(|source| UpdateError::Io {
                path: destination.clone(),
                source,
            })?;
        fs::write(&destination, &data).map_err(|source| UpdateError::Io {
            path: destination.clone(),
            source,
        })?;
    }

    let manifest_path = staging.join("plugin.json");
    let manifest_bytes = fs::read(&manifest_path)
        .map_err(|_| refuse("the archive must contain plugin.json at its root"))?;
    serde_json::from_slice::<PluginManifest>(&manifest_bytes)
        .map_err(|err| refuse(format!("invalid plugin.json: {err}")))
}

fn swap_into(staging: &Path, target: &Path, backup: &Path) -> Result<bool, UpdateError> {
    let replaced = target.exists();
    if replaced {
        fs::rename(target, backup).map_err(|source| UpdateError::Io {
            path: target.to_path_buf(),
            source,
        })?;
    }
    match fs::rename(staging, target) {
        Ok(()) => {
            if replaced {
                let _ = fs::remove_dir_all(backup);
            }
            Ok(replaced)
        }
        Err(source) => {
            if replaced {
                let _ = fs::rename(backup, target);
            }
            Err(UpdateError::Io {
                path: target.to_path_buf(),
                source,
            })
        }
    }
}

/// Verifies and installs the archive under `<plugin_root>/plugins/<directory>`.
///
/// This is the testable half: [`adopt_plugin`] adds the effective-UID, service-state and
/// maintenance-lock guards.
pub fn adopt_into(
    plugin_root: &Path,
    directory: &str,
    expected_name: &str,
    bytes: &[u8],
    sha256: &str,
) -> Result<AdoptionOutcome, UpdateError> {
    validate_directory(directory)?;
    let actual = adoption_digest(bytes);
    if !digest_matches(&actual, sha256) {
        return Err(refuse(
            "the archive SHA-256 does not match the expected digest",
        ));
    }
    // The daemon discovers plugins under `<PRIVILEGED_PATH>/plugins`.
    let plugins = plugin_root.join("plugins");
    fs::create_dir_all(&plugins).map_err(|source| UpdateError::Io {
        path: plugins.clone(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&plugins, fs::Permissions::from_mode(0o755));
    }
    let staging = plugins.join(format!(".{directory}.adopt-staging"));
    let backup = plugins.join(format!(".{directory}.adopt-backup"));
    let target = plugins.join(directory);

    // Reconcile an interrupted previous attempt: discard its staging tree, and restore a backup
    // when the target directory is missing (a crash between the two renames).
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|source| UpdateError::Io {
            path: staging.clone(),
            source,
        })?;
    }
    if backup.exists() {
        if target.exists() {
            let _ = fs::remove_dir_all(&backup);
        } else {
            fs::rename(&backup, &target).map_err(|source| UpdateError::Io {
                path: backup.clone(),
                source,
            })?;
        }
    }

    // Never overwrite another plugin's directory: the operator may have the wrong `--directory`.
    if target.exists() {
        let existing = fs::read(target.join("plugin.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<PluginManifest>(&raw).ok());
        match existing {
            Some(manifest) if manifest.name == expected_name => {}
            Some(manifest) => {
                return Err(refuse(format!(
                    "`{directory}` already belongs to plugin `{}`, not `{expected_name}`",
                    manifest.name
                )));
            }
            None => {
                return Err(refuse(format!(
                    "`{directory}` exists without a readable matching plugin.json"
                )));
            }
        }
    }

    let result = extract_into(&staging, bytes);
    let manifest = match result {
        Ok(manifest) => manifest,
        Err(err) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }
    };
    if manifest.name != expected_name {
        let _ = fs::remove_dir_all(&staging);
        return Err(refuse(format!(
            "the archive manifest is `{}`, expected `{expected_name}`",
            manifest.name
        )));
    }
    let replaced = swap_into(&staging, &target, &backup)?;
    Ok(AdoptionOutcome {
        name: manifest.name,
        directory: directory.to_owned(),
        sha256: actual,
        replaced,
    })
}

/// Root-only entry point used by `zerodeckctl adopt-plugin`.
pub fn adopt_plugin(
    request: &AdoptPluginRequest,
    loader_root: Option<&Path>,
    service_active: bool,
) -> Result<AdoptionOutcome, UpdateError> {
    if current_process_identity().euid != 0 {
        return Err(refuse("adopt-plugin must run as root"));
    }
    if service_active {
        return Err(refuse(
            "stop the managed service before adopting plugin code",
        ));
    }
    validate_plugin_root(&request.plugin_root, loader_root)?;
    let bytes = bounded_bytes(&request.archive)?;
    adopt_into(
        &request.plugin_root,
        &request.directory,
        &request.expected_name,
        &bytes,
        &request.sha256,
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default();
            for (name, data) in entries {
                writer.start_file(*name, options).expect("start entry");
                writer.write_all(data).expect("write entry");
            }
            writer.finish().expect("finish zip");
        }
        buffer.into_inner()
    }

    fn temp_dir(label: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("zerodeck-adopt-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).expect("create temp dir");
        path
    }

    #[test]
    fn directory_names_must_be_one_plain_component() {
        assert!(validate_directory("Example").is_ok());
        for bad in ["", "..", ".", "a/b", "/abs", "./x"] {
            assert!(validate_directory(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn digests_compare_case_insensitively_and_fail_closed() {
        let digest = "a".repeat(64);
        assert!(digest_matches(&digest, &digest.to_uppercase()));
        assert!(!digest_matches(&digest, &"b".repeat(64)));
        assert!(!digest_matches(&digest, "abc"));
    }

    #[test]
    fn a_verified_archive_is_published_and_replaced_atomically() {
        let root = temp_dir("swap");
        let bytes = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Example","author":"t","api_version":1}"#,
            ),
            ("main.py", b"class Plugin:\n    pass\n"),
        ]);
        let digest = hex::encode(Sha256::digest(&bytes));

        let first = adopt_into(&root, "example", "Example", &bytes, &digest).expect("adopt");
        assert!(!first.replaced);
        assert!(root.join("plugins/example/plugin.json").is_file());

        fs::write(root.join("plugins/example/stale.txt"), b"old").expect("write stale");
        let second = adopt_into(&root, "example", "Example", &bytes, &digest).expect("re-adopt");
        assert!(second.replaced);
        assert!(!root.join("plugins/example/stale.txt").exists());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_wrong_digest_or_identity_is_refused_without_touching_the_tree() {
        let root = temp_dir("refuse");
        let bytes = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Example","author":"t","api_version":1}"#,
            ),
            ("main.py", b"class Plugin:\n    pass\n"),
        ]);
        let digest = hex::encode(Sha256::digest(&bytes));

        assert!(adopt_into(&root, "example", "Example", &bytes, &"0".repeat(64)).is_err());
        assert!(!root.join("plugins/example").exists());

        assert!(adopt_into(&root, "example", "Other", &bytes, &digest).is_err());
        assert!(!root.join("plugins/example").exists());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_wrong_directory_cannot_overwrite_another_plugin() {
        let root = temp_dir("identity");
        let first = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"First","author":"t","api_version":1}"#,
            ),
            ("main.py", b"class Plugin:\n    pass\n"),
        ]);
        let first_digest = hex::encode(Sha256::digest(&first));
        adopt_into(&root, "shared", "First", &first, &first_digest).expect("adopt first");

        let second = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Second","author":"t","api_version":1}"#,
            ),
            ("main.py", b"class Plugin:\n    pass\n"),
        ]);
        let second_digest = hex::encode(Sha256::digest(&second));
        assert!(adopt_into(&root, "shared", "Second", &second, &second_digest).is_err());
        let manifest: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join("plugins/shared/plugin.json")).expect("read"),
        )
        .expect("json");
        assert_eq!(manifest["name"], "First");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn traversal_and_symlink_entries_are_refused() {
        use std::io::Write;

        let root = temp_dir("unsafe");
        let digest_root = |bytes: &[u8]| hex::encode(Sha256::digest(bytes));

        let traversal = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Example","author":"t","api_version":1}"#,
            ),
            ("../escape", b"x"),
        ]);
        assert!(
            adopt_into(
                &root,
                "example",
                "Example",
                &traversal,
                &digest_root(&traversal)
            )
            .is_err()
        );

        let mut buffer = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("plugin.json", options).expect("manifest");
            writer
                .write_all(br#"{"name":"Example","author":"t","api_version":1}"#)
                .expect("manifest body");
            writer
                .add_symlink("link", "/etc/passwd", options)
                .expect("symlink entry");
            writer.finish().expect("finish zip");
        }
        let symlink = buffer.into_inner();
        assert!(
            adopt_into(
                &root,
                "example",
                "Example",
                &symlink,
                &digest_root(&symlink)
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(root);
    }
}
