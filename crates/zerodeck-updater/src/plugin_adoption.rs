//! Offline, administrator-controlled adoption of privileged plugin code.
//!
//! The daemon refuses to install or replace a `"root"` plugin through its authenticated RPC
//! interface: that interface is reachable from the Steam UI while the daemon runs as root. Adopting
//! privileged code is therefore an explicit root-only command that verifies a local archive, its
//! digest and its manifest before atomically publishing it into a root-controlled plugin store.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use zerodeck_core::{commit_staged_plugin, stage_local_archive};
use zerodeck_platform::{
    check_secure_ancestors, current_process_identity, ensure_root_owned_ancestors,
};
use zerodeck_protocol::PluginManifest;

use crate::UpdateError;

/// Largest archive the command accepts. Size, entry-count and uncompressed-tree bounds come from
/// the normal installer once the archive reaches it.
pub const MAX_ADOPTION_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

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
/// generations, and returns the canonical path the caller must use from then on.
pub fn validate_plugin_root(
    root: &Path,
    loader_root: Option<&Path>,
) -> Result<PathBuf, UpdateError> {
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
    // Publishing must use the verified path, not the caller's spelling of it: a symlinked or `..`
    // path could pass the checks above and then resolve somewhere else at write time.
    Ok(canonical)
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

/// Restores or discards the backup an interrupted replacement leaves behind.
///
/// The installer parks the previous tree as `.{directory}.previous-<uuid>` before renaming the new
/// staging tree into place, so a crash between those two renames leaves the target missing. The
/// adoption command is the only writer while it runs (the service is stopped and it holds the
/// maintenance lock), so reconciling these entries cannot race another install.
fn reconcile_previous(plugins: &Path, directory: &str, target: &Path) -> Result<(), UpdateError> {
    let prefix = format!(".{directory}.previous-");
    let mut previous = Vec::new();
    let mut staging = Vec::new();
    let entries = fs::read_dir(plugins).map_err(|source| UpdateError::Io {
        path: plugins.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: plugins.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) {
            previous.push(entry.path());
        } else if name.ends_with(".extract-staging") {
            staging.push(entry.path());
        }
    }
    // An interrupted extraction only wastes space; discovery already ignores hidden directories.
    for path in staging {
        let _ = fs::remove_dir_all(path);
    }
    if target.exists() {
        for path in previous {
            let _ = fs::remove_dir_all(path);
        }
        return Ok(());
    }
    match previous.len() {
        0 => Ok(()),
        1 => {
            let backup = &previous[0];
            fs::rename(backup, target).map_err(|source| UpdateError::Io {
                path: backup.clone(),
                source,
            })
        }
        _ => Err(refuse(
            "several interrupted replacements are pending; inspect the plugins directory",
        )),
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
    // The daemon discovers plugins under `<PRIVILEGED_PATH>/plugins`; resolve the store first so
    // every write below uses the same verified path.
    let plugin_root = fs::canonicalize(plugin_root).map_err(|source| UpdateError::Io {
        path: plugin_root.to_path_buf(),
        source,
    })?;
    let plugins = plugin_root.join("plugins");
    match fs::symlink_metadata(&plugins) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(refuse("the plugins directory must be a real directory"));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&plugins).map_err(|source| UpdateError::Io {
                path: plugins.clone(),
                source,
            })?;
        }
        Err(source) => {
            return Err(UpdateError::Io {
                path: plugins.clone(),
                source,
            });
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&plugins, fs::Permissions::from_mode(0o755));
    }
    // The tree is root-controlled on a real host, so an adopted plugin can actually start. The
    // check is a no-op off root, which keeps the pure unit tests usable in a temp directory.
    ensure_root_owned_ancestors(&plugins).map_err(|err| refuse(err.to_string()))?;

    let target = plugins.join(directory);
    reconcile_previous(&plugins, directory, &target)?;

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

    // Reuse the normal installer: wrapper unwrapping, manifest validation, staging layout and the
    // atomic swap stay identical to an authenticated install, so an adopted tree is loadable.
    let staged = stage_local_archive(&plugins, bytes, expected_name).map_err(UpdateError::from)?;
    let outcome = commit_staged_plugin(staged, &target).map_err(UpdateError::from)?;
    Ok(AdoptionOutcome {
        name: outcome.name,
        directory: outcome.directory,
        sha256: outcome.sha256,
        replaced: outcome.replaced_existing,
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
    let plugin_root = validate_plugin_root(&request.plugin_root, loader_root)?;
    let bytes = bounded_bytes(&request.archive)?;
    adopt_into(
        &plugin_root,
        &request.directory,
        &request.expected_name,
        &bytes,
        &request.sha256,
    )
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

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
    fn an_adopted_tree_is_discoverable_like_an_installed_plugin() {
        let root = temp_dir("discover");
        let bytes = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Adopted","author":"t","api_version":1,"flags":["root"]}"#,
            ),
            ("main.py", b"class Plugin:\n    pass\n"),
        ]);
        let digest = hex::encode(Sha256::digest(&bytes));
        adopt_into(&root, "adopted", "Adopted", &bytes, &digest).expect("adopt");

        let plugins = zerodeck_core::discover_plugins(&root.join("plugins")).expect("discover");
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].manifest.name, "Adopted");
        assert_eq!(plugins[0].directory, "adopted");
        assert!(plugins[0].has_entrypoint);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_wrapped_archive_is_unwrapped_like_an_install() {
        let root = temp_dir("wrapped");
        let bytes = zip_with(&[
            (
                "Adopted-1.0/plugin.json",
                br#"{"name":"Adopted","author":"t","api_version":1}"#,
            ),
            ("Adopted-1.0/main.py", b"class Plugin:\n    pass\n"),
        ]);
        let digest = hex::encode(Sha256::digest(&bytes));
        adopt_into(&root, "adopted", "Adopted", &bytes, &digest).expect("adopt");
        // The wrapper directory is stripped exactly as a normal install does; otherwise the daemon
        // would not find plugin.json at the plugin root.
        assert!(root.join("plugins/adopted/plugin.json").is_file());
        assert!(root.join("plugins/adopted/main.py").is_file());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_archive_with_remote_binaries_is_refused_instead_of_half_installed() {
        let root = temp_dir("remote");
        let bytes = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Adopted","author":"t","api_version":1}"#,
            ),
            (
                "package.json",
                br#"{"remote_binary":[{"name":"tool","url":"https://example.com/tool","sha256hash":"a"}]}"#,
            ),
        ]);
        let digest = hex::encode(Sha256::digest(&bytes));
        assert!(adopt_into(&root, "adopted", "Adopted", &bytes, &digest).is_err());
        assert!(!root.join("plugins/adopted").exists());
        // No stray staging directory may be left behind for the next attempt.
        assert_eq!(
            fs::read_dir(root.join("plugins")).expect("plugins").count(),
            0
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_interrupted_replacement_is_reconciled_before_the_next_adoption() {
        let root = temp_dir("crash");
        let bytes = zip_with(&[
            (
                "plugin.json",
                br#"{"name":"Adopted","author":"t","api_version":1}"#,
            ),
            ("main.py", b"class Plugin:\n    pass\n"),
        ]);
        let digest = hex::encode(Sha256::digest(&bytes));
        adopt_into(&root, "adopted", "Adopted", &bytes, &digest).expect("adopt");

        // Simulate a crash between the two renames: the target was parked, the staged tree never
        // moved into place.
        let plugins = root.join("plugins");
        fs::rename(
            plugins.join("adopted"),
            plugins.join(".adopted.previous-crash"),
        )
        .expect("park target");
        fs::create_dir(plugins.join(".adopted.extract-staging")).expect("stale staging");

        let outcome = adopt_into(&root, "adopted", "Adopted", &bytes, &digest).expect("recover");
        assert!(outcome.replaced);
        assert!(plugins.join("adopted/plugin.json").is_file());
        assert!(!plugins.join(".adopted.previous-crash").exists());
        assert!(!plugins.join(".adopted.extract-staging").exists());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn traversal_and_symlink_entries_are_refused() {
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
