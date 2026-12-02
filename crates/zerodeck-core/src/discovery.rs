use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use tracing::warn;
use zerodeck_protocol::{PackageManifest, PluginLoadType, PluginManifest};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::CoreError;

/// Hidden file recording the artifact identity of an installed plugin.
pub(crate) const PLUGIN_REVISION_FILE: &str = ".zerodeck-revision";

/// Metadata discovered for an installed plugin directory under `plugins/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPlugin {
    pub directory: String,
    pub manifest: PluginManifest,
    pub package: Option<PackageManifest>,
    pub load_type: PluginLoadType,
    pub passive: bool,
    pub has_entrypoint: bool,
    /// Absolute path to the validated native backend executable, when `plugin.json` declares one.
    pub backend: Option<PathBuf>,
    /// Artifact identity written at install time, when the plugin was installed by `ZeroDeck`.
    pub revision: Option<String>,
}

/// Scans `plugins_dir` for non-hidden subdirectories containing a valid `plugin.json`, sorted by
/// directory name. At most one plugin is returned per manifest name: later directories declaring a
/// name already claimed by an earlier directory are logged and skipped.
///
/// A plugin whose `plugin.json` or `package.json` cannot be read or parsed is logged and skipped,
/// so one broken plugin never prevents the remaining plugins (or the daemon) from loading.
pub fn discover_plugins(plugins_dir: &Path) -> Result<Vec<DiscoveredPlugin>, CoreError> {
    if !plugins_dir.exists() {
        return Ok(Vec::new());
    }

    let entries = fs::read_dir(plugins_dir).map_err(|source| CoreError::Io {
        path: plugins_dir.to_path_buf(),
        source,
    })?;

    let mut plugins = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|source| CoreError::Io {
            path: plugins_dir.to_path_buf(),
            source,
        })?;
        let directory = entry.file_name().to_string_lossy().into_owned();
        // Hidden entries include in-progress install staging and parked previous installs.
        if directory.starts_with('.') {
            continue;
        }
        let dir_path = entry.path();
        if !dir_path.is_dir() || !dir_path.join("plugin.json").is_file() {
            continue;
        }

        match discover_single_plugin(&dir_path, directory) {
            Ok(plugin) => plugins.push(plugin),
            Err(err) => {
                warn!(plugin_dir = %dir_path.display(), error = %err, "skipping invalid plugin");
            }
        }
    }

    // `read_dir` order is filesystem-dependent; sort so load order and listings are stable.
    plugins.sort_by(|a, b| a.directory.cmp(&b.directory));

    // Workers are keyed by manifest name, so keep the first directory (sorted order) per name and
    // skip the rest; `kept_dirs` maps each kept name to its owning directory for the warning.
    let mut kept_dirs: HashMap<String, String> = HashMap::new();
    let mut unique = Vec::with_capacity(plugins.len());
    for plugin in plugins {
        if let Some(first_dir) = kept_dirs.get(&plugin.manifest.name) {
            warn!(
                plugin = %plugin.manifest.name,
                kept = %first_dir,
                skipped = %plugin.directory,
                "duplicate plugin name"
            );
            continue;
        }
        kept_dirs.insert(plugin.manifest.name.clone(), plugin.directory.clone());
        unique.push(plugin);
    }
    Ok(unique)
}

pub(crate) fn discover_single_plugin(
    dir_path: &Path,
    directory: String,
) -> Result<DiscoveredPlugin, CoreError> {
    let plugin_json_path = dir_path.join("plugin.json");
    let plugin_raw = fs::read_to_string(&plugin_json_path).map_err(|source| CoreError::Io {
        path: plugin_json_path.clone(),
        source,
    })?;
    let manifest: PluginManifest =
        serde_json::from_str(&plugin_raw).map_err(|source| CoreError::ManifestParse {
            path: plugin_json_path,
            source,
        })?;

    let package_json_path = dir_path.join("package.json");
    let package = if package_json_path.is_file() {
        let pkg_raw = fs::read_to_string(&package_json_path).map_err(|source| CoreError::Io {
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
    } else {
        None
    };

    let load_type = package
        .as_ref()
        .map_or(PluginLoadType::LegacyEvalIife, PackageManifest::load_type);
    let backend = manifest.backend.as_deref().map_or(Ok(None), |raw| {
        if manifest.requires_root() {
            return Err(CoreError::InvalidBackend {
                path: PathBuf::from(raw),
                reason: "`root` plugins cannot declare a native backend".to_owned(),
            });
        }
        resolve_backend(dir_path, raw).map(Some)
    })?;
    let has_entrypoint = dir_path.join("main.py").is_file() || backend.is_some();
    let revision = fs::read_to_string(dir_path.join(PLUGIN_REVISION_FILE))
        .ok()
        .map(|raw| raw.trim().to_owned())
        .filter(|value| !value.is_empty() && value.len() <= 128);

    if load_type == PluginLoadType::LegacyEvalIife {
        warn!(plugin = %manifest.name, "discovered legacy IIFE plugin");
    }

    Ok(DiscoveredPlugin {
        directory,
        manifest,
        package,
        load_type,
        passive: !has_entrypoint,
        has_entrypoint,
        backend,
        revision,
    })
}

/// Resolves a manifest-declared native backend against the plugin directory.
///
/// The backend must stay inside the plugin tree: it is relative, contains no `..`, NUL or
/// backslash, and no component may be a symlink. The final component must be a regular executable
/// file on Unix.
fn resolve_backend(dir_path: &Path, raw: &str) -> Result<PathBuf, CoreError> {
    let invalid = |path: &Path, reason: &str| CoreError::InvalidBackend {
        path: path.to_path_buf(),
        reason: reason.to_owned(),
    };

    if raw.is_empty() {
        return Err(invalid(dir_path, "backend path is empty"));
    }
    if raw.contains('\0') {
        return Err(invalid(Path::new(raw), "backend path contains a NUL byte"));
    }
    if raw.contains('\\') {
        return Err(invalid(Path::new(raw), "backend path contains a backslash"));
    }

    let relative = Path::new(raw);
    if relative.is_absolute() {
        return Err(invalid(relative, "backend path must be relative"));
    }

    let mut components = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => components.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(invalid(relative, "backend path must not contain `..`"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(invalid(relative, "backend path must be relative"));
            }
        }
    }
    if components.is_empty() {
        return Err(invalid(relative, "backend path does not name a file"));
    }

    let mut current = dir_path.to_path_buf();
    let mut components = components.into_iter().peekable();
    while let Some(name) = components.next() {
        current.push(name);
        let metadata =
            fs::symlink_metadata(&current).map_err(|source| CoreError::InvalidBackend {
                path: current.clone(),
                reason: source.to_string(),
            })?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(invalid(&current, "backend path component is a symlink"));
        }
        if components.peek().is_some() {
            if !file_type.is_dir() {
                return Err(invalid(
                    &current,
                    "backend path component is not a directory",
                ));
            }
        } else {
            if !file_type.is_file() {
                return Err(invalid(&current, "backend is not a regular file"));
            }
            #[cfg(unix)]
            if metadata.permissions().mode() & 0o111 == 0 {
                return Err(invalid(&current, "backend is not executable"));
            }
        }
    }

    Ok(current)
}
