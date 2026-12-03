//! Plugin discovery from `plugin.json` / `package.json`.

use super::*;

#[test]
fn discover_plugins_detects_esmodule_legacy_and_passive() {
    let dir = TestDir::new("discover");

    let esm = dir.0.join("esm-plugin");
    fs::create_dir_all(&esm).expect("create esm dir");
    fs::write(
        esm.join("plugin.json"),
        r#"{"name": "ESM Plugin", "author": "Alice", "api_version": 1}"#,
    )
    .expect("write esm plugin.json");
    fs::write(
        esm.join("package.json"),
        r#"{"version": "2.0.0", "type": "module"}"#,
    )
    .expect("write esm package.json");
    fs::write(esm.join("main.py"), "class Plugin: pass").expect("write main.py");

    let legacy = dir.0.join("legacy-plugin");
    fs::create_dir_all(&legacy).expect("create legacy dir");
    fs::write(
        legacy.join("plugin.json"),
        r#"{"name": "Legacy Plugin", "author": "Bob", "flags": ["root"]}"#,
    )
    .expect("write legacy plugin.json");
    fs::write(legacy.join("main.py"), "class Plugin: pass").expect("write legacy main.py");

    let passive = dir.0.join("passive-plugin");
    fs::create_dir_all(&passive).expect("create passive dir");
    fs::write(
        passive.join("plugin.json"),
        r#"{"name": "Passive Plugin", "author": "Carol"}"#,
    )
    .expect("write passive plugin.json");

    let mut plugins = discover_plugins(&dir.0).expect("discover plugins");
    plugins.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));

    assert_eq!(plugins.len(), 3);
    assert_eq!(plugins[0].manifest.name, "ESM Plugin");
    assert_eq!(plugins[0].load_type, PluginLoadType::EsModuleV1);
    assert!(!plugins[0].passive);
    assert!(plugins[0].has_entrypoint);

    assert_eq!(plugins[1].manifest.name, "Legacy Plugin");
    assert_eq!(plugins[1].load_type, PluginLoadType::LegacyEvalIife);
    assert!(!plugins[1].passive);
    assert!(plugins[1].manifest.requires_root());

    assert_eq!(plugins[2].manifest.name, "Passive Plugin");
    assert!(plugins[2].passive);
    assert!(!plugins[2].has_entrypoint);
}

#[test]
fn discover_plugins_skips_invalid_manifests_and_keeps_valid_plugins() {
    let dir = TestDir::new("discover-invalid");

    let good = dir.0.join("good-plugin");
    fs::create_dir_all(&good).expect("create good dir");
    fs::write(
        good.join("plugin.json"),
        r#"{"name": "Good Plugin", "author": "Alice"}"#,
    )
    .expect("write good plugin.json");

    let bad_plugin_json = dir.0.join("bad-plugin-json");
    fs::create_dir_all(&bad_plugin_json).expect("create bad plugin.json dir");
    fs::write(bad_plugin_json.join("plugin.json"), "{not json").expect("write bad plugin.json");

    let bad_package_json = dir.0.join("bad-package-json");
    fs::create_dir_all(&bad_package_json).expect("create bad package.json dir");
    fs::write(
        bad_package_json.join("plugin.json"),
        r#"{"name": "Bad Package", "author": "Bob"}"#,
    )
    .expect("write plugin.json");
    fs::write(bad_package_json.join("package.json"), "[1, 2").expect("write bad package.json");

    let plugins = discover_plugins(&dir.0).expect("discovery must tolerate invalid plugins");
    let names: Vec<&str> = plugins.iter().map(|p| p.manifest.name.as_str()).collect();
    assert_eq!(names, vec!["Good Plugin"]);
}

#[test]
fn discover_plugins_returns_plugins_sorted_by_directory() {
    let dir = TestDir::new("discover-order");
    let names = [
        "zeta", "alpha", "Mid", "beta-2", "beta-10", "omega", "kappa", "delta",
    ];
    for name in names {
        let plugin = dir.0.join(name);
        fs::create_dir_all(&plugin).expect("create plugin dir");
        fs::write(
            plugin.join("plugin.json"),
            format!(r#"{{"name": "{name}", "author": "Alice"}}"#),
        )
        .expect("write plugin.json");
    }

    let plugins = discover_plugins(&dir.0).expect("discover plugins");
    let found: Vec<&str> = plugins.iter().map(|p| p.directory.as_str()).collect();
    let mut expected = names.to_vec();
    expected.sort_unstable();
    assert_eq!(found, expected);
}

#[test]
fn discover_plugins_skips_duplicate_names_keeping_first_directory() {
    let dir = TestDir::new("discover-duplicate-name");
    for directory in ["b-orig", "a-copy"] {
        let plugin = dir.0.join(directory);
        fs::create_dir_all(&plugin).expect("create plugin dir");
        fs::write(
            plugin.join("plugin.json"),
            r#"{"name": "Same", "author": "Alice"}"#,
        )
        .expect("write plugin.json");
    }

    let plugins = discover_plugins(&dir.0).expect("discover plugins");
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].manifest.name, "Same");
    assert_eq!(plugins[0].directory, "a-copy");
}

#[cfg(unix)]
fn write_executable(path: &std::path::Path, contents: &str) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(path.parent().expect("executable parent")).expect("create executable dir");
    fs::write(path, contents).expect("write executable");
    let mut permissions = fs::metadata(path).expect("stat executable").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).expect("chmod executable");
}

#[cfg(unix)]
fn write_native_plugin(root: &std::path::Path, directory: &str, backend: &str) {
    let plugin = root.join(directory);
    fs::create_dir_all(&plugin).expect("create native plugin dir");
    fs::write(
        plugin.join("plugin.json"),
        format!(r#"{{"name": "{directory}", "author": "Alice", "backend": "{backend}"}}"#),
    )
    .expect("write native plugin.json");
}

#[cfg(unix)]
#[test]
fn discover_plugins_accepts_valid_native_backend() {
    let dir = TestDir::new("discover-native");
    write_native_plugin(&dir.0, "native-plugin", "bin/backend");
    write_executable(
        &dir.0.join("native-plugin/bin/backend"),
        "#!/bin/sh\necho native\n",
    );

    let plugins = discover_plugins(&dir.0).expect("discover native plugin");
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].manifest.backend.as_deref(), Some("bin/backend"));
    assert_eq!(
        plugins[0].backend.as_deref(),
        Some(dir.0.join("native-plugin/bin/backend").as_path())
    );
    assert!(!plugins[0].passive);
    assert!(plugins[0].has_entrypoint);
}

#[cfg(unix)]
#[test]
fn discover_plugins_skips_missing_native_backend_even_with_main_py() {
    let dir = TestDir::new("discover-native-missing");
    write_native_plugin(&dir.0, "missing-backend", "bin/backend");
    fs::write(dir.0.join("missing-backend/main.py"), "class Plugin: pass").expect("write main.py");

    let plugins = discover_plugins(&dir.0).expect("discovery must tolerate a missing backend");
    assert_eq!(plugins.len(), 0);
}

#[cfg(unix)]
#[test]
fn discover_plugins_skips_absolute_native_backend() {
    let dir = TestDir::new("discover-native-absolute");
    write_native_plugin(&dir.0, "absolute-backend", "/bin/sh");

    let plugins = discover_plugins(&dir.0).expect("discovery must tolerate an absolute backend");
    assert_eq!(plugins.len(), 0);
}

#[cfg(unix)]
#[test]
fn discover_plugins_skips_traversal_native_backend() {
    let dir = TestDir::new("discover-native-traversal");
    write_native_plugin(&dir.0, "traversal-backend", "../outside-backend");
    write_executable(&dir.0.join("outside-backend"), "#!/bin/sh\n");

    let plugins = discover_plugins(&dir.0).expect("discovery must tolerate a traversal backend");
    assert_eq!(plugins.len(), 0);
}

#[cfg(unix)]
#[test]
fn discover_plugins_skips_symlinked_native_backend_components() {
    let dir = TestDir::new("discover-native-symlink");
    let outside = dir.0.join("outside");
    fs::create_dir_all(&outside).expect("create outside dir");
    write_executable(&outside.join("backend"), "#!/bin/sh\n");

    let final_link = dir.0.join("final-link");
    fs::create_dir_all(&final_link).expect("create final link plugin");
    fs::write(
        final_link.join("plugin.json"),
        r#"{"name": "FinalLink", "author": "Alice", "backend": "bin/backend"}"#,
    )
    .expect("write plugin.json");
    fs::create_dir_all(final_link.join("bin")).expect("create bin");
    std::os::unix::fs::symlink(outside.join("backend"), final_link.join("bin/backend"))
        .expect("symlink final backend");

    let directory_link = dir.0.join("directory-link");
    fs::create_dir_all(&directory_link).expect("create directory link plugin");
    fs::write(
        directory_link.join("plugin.json"),
        r#"{"name": "DirectoryLink", "author": "Alice", "backend": "bin/backend"}"#,
    )
    .expect("write plugin.json");
    std::os::unix::fs::symlink(outside, directory_link.join("bin"))
        .expect("symlink backend directory");

    let plugins = discover_plugins(&dir.0).expect("discovery must tolerate symlinked backends");
    assert_eq!(plugins.len(), 0);
}

#[cfg(unix)]
#[test]
fn discover_plugins_skips_non_executable_native_backend() {
    let dir = TestDir::new("discover-native-mode");
    write_native_plugin(&dir.0, "not-executable", "bin/backend");
    let backend = dir.0.join("not-executable/bin/backend");
    fs::create_dir_all(backend.parent().expect("backend parent")).expect("create bin");
    fs::write(&backend, "#!/bin/sh\n").expect("write backend");

    let plugins =
        discover_plugins(&dir.0).expect("discovery must tolerate a non-executable backend");
    assert_eq!(plugins.len(), 0);
}

#[cfg(unix)]
#[test]
fn discover_plugins_refuses_root_flagged_native_backend() {
    let dir = TestDir::new("discover-native-root");
    let plugin = dir.0.join("root-native");
    fs::create_dir_all(&plugin).expect("create root native plugin dir");
    fs::write(
        plugin.join("plugin.json"),
        r#"{"name": "RootNative", "author": "Alice", "flags": ["root"], "backend": "bin/backend"}"#,
    )
    .expect("write plugin.json");
    write_executable(&plugin.join("bin/backend"), "#!/bin/sh\n");

    let plugins = discover_plugins(&dir.0).expect("discovery must tolerate a root native plugin");
    assert_eq!(plugins.len(), 0);
}

#[test]
fn discover_plugins_ignores_hidden_staging_directories() {
    let dir = TestDir::new("discover-hidden");
    for name in ["visible", ".visible.staging-1234"] {
        let plugin = dir.0.join(name);
        fs::create_dir_all(&plugin).expect("create plugin dir");
        fs::write(
            plugin.join("plugin.json"),
            format!(r#"{{"name": "{name}", "author": "Alice"}}"#),
        )
        .expect("write plugin.json");
    }

    let plugins = discover_plugins(&dir.0).expect("discover plugins");
    let dirs: Vec<&str> = plugins.iter().map(|p| p.directory.as_str()).collect();
    assert_eq!(dirs, vec!["visible"]);
}
