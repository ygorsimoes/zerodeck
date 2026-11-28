//! Root-only adoption tests. Run with `just test-privileged`.
use std::fs;
use std::io::{Cursor, Write};

use zerodeck_updater::{AdoptPluginRequest, UpdateError, adopt_plugin};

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

fn root_dir(label: &str) -> std::path::PathBuf {
    // `/tmp` is world-writable, and the adoption guard correctly refuses it as an ancestor. Use a
    // root-owned directory instead.
    let path = std::path::PathBuf::from(format!(
        "/var/lib/zerodeck-adopt-priv-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir(&path).expect("create root dir");
    path
}

#[test]
#[ignore = "requires root; run with just test-privileged"]
fn privileged_adoption_installs_and_replaces_verified_code() {
    assert_eq!(rustix::process::geteuid().as_raw(), 0);
    let root = root_dir("install");
    let bytes = zip_with(&[
        (
            "plugin.json",
            br#"{"name":"Privileged","author":"t","api_version":1,"flags":["root"]}"#,
        ),
        ("main.py", b"class Plugin:\n    pass\n"),
    ]);
    let digest = zerodeck_updater::adoption_digest(&bytes);
    let request = AdoptPluginRequest {
        plugin_root: root.clone(),
        archive: root.join("plugin.zip"),
        sha256: digest.clone(),
        directory: "privileged".to_owned(),
        expected_name: "Privileged".to_owned(),
    };
    fs::write(&request.archive, &bytes).expect("write archive");

    let first = adopt_plugin(&request, None, false).expect("adopt");
    assert!(!first.replaced);
    assert!(root.join("plugins/privileged/main.py").is_file());

    let second = adopt_plugin(&request, None, false).expect("replace");
    assert!(second.replaced);

    let error = adopt_plugin(&request, None, true).expect_err("an active service must refuse");
    assert!(matches!(error, UpdateError::UnsafeRoot(_)));

    let _ = fs::remove_dir_all(root);
}

#[test]
#[ignore = "requires root; run with just test-privileged"]
fn privileged_adoption_refuses_the_loader_generations() {
    assert_eq!(rustix::process::geteuid().as_raw(), 0);
    let root = root_dir("generations");
    let loader = root.join("loader/generations");
    fs::create_dir_all(&loader).expect("create generations");
    let archive = root.join("plugin.zip");
    fs::write(
        &archive,
        zip_with(&[
            (
                "plugin.json",
                br#"{"name":"P","author":"t","api_version":1}"#,
            ),
            ("main.py", b"x = 1\n"),
        ]),
    )
    .expect("write archive");
    let request = AdoptPluginRequest {
        plugin_root: loader,
        archive,
        sha256: zerodeck_updater::adoption_digest(b"x"),
        directory: "p".to_owned(),
        expected_name: "P".to_owned(),
    };
    let error = adopt_plugin(&request, Some(&root.join("loader")), false)
        .expect_err("generations must be refused");
    assert!(matches!(error, UpdateError::UnsafeRoot(_)));
    let _ = fs::remove_dir_all(root);
}
