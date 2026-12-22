//! Release archive validation and mutation tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest as _, Sha256};
use zerodeck_release::archive::{self, ArchiveMode, REQUIRED_UNITS};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("zerodeck-archive-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Builder {
    inner: tar::Builder<GzEncoder<Vec<u8>>>,
}

impl Builder {
    fn new() -> Self {
        Self {
            inner: tar::Builder::new(GzEncoder::new(Vec::new(), Compression::new(1))),
        }
    }

    fn dir(&mut self, name: &str, mode: u32) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(mode);
        header.set_mtime(0);
        header.set_cksum();
        self.inner
            .append_data(&mut header, format!("{name}/"), &[][..])
            .expect("append directory");
    }

    fn file(&mut self, name: &str, mode: u32, data: &[u8]) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_mtime(0);
        header.set_cksum();
        self.inner
            .append_data(&mut header, name, data)
            .expect("append file");
    }

    fn finish(self) -> Vec<u8> {
        self.inner
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip")
    }
}

const RELEASE_JSON: &[u8] =
    b"{\"schema\":1,\"build_id\":\"fixture-build\",\"version\":\"0.1.0\"}\n";

fn manual_archive() -> Vec<u8> {
    let wrapper = "zerodeck-v0.1.0-linux-x86_64";
    let mut builder = Builder::new();
    builder.dir(wrapper, 0o755);
    builder.dir(&format!("{wrapper}/bin"), 0o755);
    builder.dir(&format!("{wrapper}/python"), 0o755);
    builder.dir(&format!("{wrapper}/python/zerodeck_py_host"), 0o755);
    builder.dir(&format!("{wrapper}/frontend"), 0o755);
    builder.dir(&format!("{wrapper}/systemd"), 0o755);
    builder.dir(&format!("{wrapper}/docs"), 0o755);
    builder.dir(&format!("{wrapper}/docs/guides"), 0o755);
    for binary in [
        "zerodeckd",
        "zerodeckctl",
        "zerodeck-install",
        "zerodeck-recover",
        "zerodeck",
    ] {
        builder.file(
            &format!("{wrapper}/bin/{binary}"),
            0o755,
            b"#!/usr/bin/env bash\nexit 0\n",
        );
    }
    builder.file(&format!("{wrapper}/install.sh"), 0o755, b"#!/bin/sh\n");
    builder.file(&format!("{wrapper}/trusted-root.json"), 0o644, b"{}\n");
    builder.file(&format!("{wrapper}/LICENSE"), 0o644, b"MIT\n");
    builder.file(&format!("{wrapper}/README.md"), 0o644, b"# fixture\n");
    builder.file(&format!("{wrapper}/docs/RELEASE.md"), 0o644, b"# release\n");
    builder.file(&format!("{wrapper}/docs/README.md"), 0o644, b"# docs\n");
    builder.file(
        &format!("{wrapper}/docs/guides/steamdeck.md"),
        0o644,
        b"# steam deck\n",
    );
    builder.file(
        &format!("{wrapper}/docs/PERFORMANCE.md"),
        0o644,
        b"# performance\n",
    );
    builder.file(
        &format!("{wrapper}/ZeroDeck-Install.desktop"),
        0o644,
        b"[Desktop Entry]\n",
    );
    builder.file(
        &format!("{wrapper}/python/zerodeck_py_host/__init__.py"),
        0o644,
        b"# fixture\n",
    );
    builder.file(
        &format!("{wrapper}/frontend/index.js"),
        0o644,
        b"export default {};\n",
    );
    for unit in REQUIRED_UNITS {
        builder.file(
            &format!("{wrapper}/systemd/{unit}"),
            0o644,
            b"[Unit]\nDescription=fixture\n",
        );
    }
    builder.file(&format!("{wrapper}/release.json"), 0o644, RELEASE_JSON);
    builder.finish()
}

fn managed_archive() -> Vec<u8> {
    let mut builder = Builder::new();
    builder.dir("bin", 0o755);
    builder.dir("python", 0o755);
    builder.dir("python/zerodeck_py_host", 0o755);
    builder.dir("frontend", 0o755);
    builder.file("bin/zerodeckd", 0o755, b"#!/usr/bin/env bash\nexit 0\n");
    builder.file("python/zerodeck_py_host/__init__.py", 0o644, b"# fixture\n");
    builder.file("frontend/index.js", 0o644, b"export default {};\n");
    builder.file("release.json", 0o644, RELEASE_JSON);
    builder.finish()
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn write_sums(directory: &Path, names: &[&str]) {
    let mut text = String::new();
    for name in names {
        let bytes = fs::read(directory.join(name)).expect("read archive");
        text.push_str(&sha256(&bytes));
        text.push_str("  ");
        text.push_str(name);
        text.push('\n');
    }
    fs::write(directory.join("SHA256SUMS.txt"), text).expect("write checksums");
}

fn write_pair(root: &Path) -> (PathBuf, PathBuf) {
    let manual_name = "zerodeck-v0.1.0-linux-x86_64.tar.gz";
    let managed_name = "zerodeck-v0.1.0-linux-x86_64.managed.tar.gz";
    let manual = root.join(manual_name);
    let managed = root.join(managed_name);
    fs::write(&manual, manual_archive()).expect("write manual");
    fs::write(&managed, managed_archive()).expect("write managed");
    write_sums(root, &[manual_name, managed_name]);
    (manual, managed)
}

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_zerodeck-release")
}

#[test]
fn validates_manual_and_managed_pair_and_reports_cli_output() {
    let temp = Temp::new("valid");
    let (manual, managed) = write_pair(temp.path());
    assert_eq!(
        archive::validate(&manual, ArchiveMode::Manual, false).expect("manual"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );
    assert_eq!(
        archive::validate(&manual, ArchiveMode::Manual, true).expect("current manual"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );
    assert_eq!(
        archive::validate(&managed, ArchiveMode::Managed, false).expect("managed"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );
    assert_eq!(
        archive::identity(&manual, ArchiveMode::Manual).expect("manual identity"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );

    let output = Command::new(binary())
        .args([
            "archive",
            "validate",
            managed.to_str().expect("path"),
            "managed",
        ])
        .env_remove("ZERODECK_EXPECTED_VERSION")
        .env_remove("ZERODECK_EXPECTED_BUILD_ID")
        .env_remove("ZERODECK_SKIP_CHECKSUMS")
        .output()
        .expect("run archive validate");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "release archive valid: zerodeck-v0.1.0-linux-x86_64.managed.tar.gz version=0.1.0 build_id=fixture-build"
    );
    let usage = Command::new(binary())
        .args(["archive", "validate"])
        .output()
        .expect("run usage");
    assert_eq!(usage.status.code(), Some(2));
}

#[test]
fn rejects_invalid_archive_mutations() {
    let temp = Temp::new("mutations");
    let (manual, managed) = write_pair(temp.path());
    let cases: &[(&str, ArchiveMode, &Path, &str)] = &[
        (
            "link",
            ArchiveMode::Managed,
            &managed,
            "links are not allowed",
        ),
        (
            "device",
            ArchiveMode::Managed,
            &managed,
            "unsupported archive entry type",
        ),
        (
            "duplicate",
            ArchiveMode::Managed,
            &managed,
            "duplicate archive entry",
        ),
        (
            "parent",
            ArchiveMode::Managed,
            &managed,
            "parent-traversing archive path",
        ),
        (
            "missing-release",
            ArchiveMode::Manual,
            &manual,
            "missing required release manifest",
        ),
        (
            "missing-controller",
            ArchiveMode::Manual,
            &manual,
            "missing required file",
        ),
        (
            "missing-component",
            ArchiveMode::Manual,
            &manual,
            "missing required directory",
        ),
    ];
    for (kind, mode, source, expected) in cases {
        let directory = temp.path().join("negative").join(kind);
        let destination = directory.join(source.file_name().expect("source file name"));
        archive::mutate(source, &destination, kind, *mode).expect("mutate");
        let error = archive::validate(&destination, *mode, false).expect_err(kind);
        assert!(
            error.to_string().contains(expected),
            "{kind}: unexpected error: {error}"
        );
    }

    let mismatch_dir = temp.path().join("negative").join("build-id-mismatch");
    let mismatch = mismatch_dir.join(managed.file_name().expect("managed file name"));
    archive::mutate(
        &managed,
        &mismatch,
        "build-id-mismatch",
        ArchiveMode::Managed,
    )
    .expect("mutate build id");
    let output = Command::new(binary())
        .args([
            "archive",
            "validate",
            mismatch.to_str().expect("path"),
            "managed",
        ])
        .env("ZERODECK_EXPECTED_BUILD_ID", "fixture-build")
        .output()
        .expect("run archive validate");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("release archive invalid:"), "{stderr}");
    assert!(stderr.contains("does not match expected"), "{stderr}");
}

#[test]
fn legacy_docs_manual_archive_still_validates() {
    let temp = Temp::new("legacy");
    let (manual, _) = write_pair(temp.path());
    let directory = temp.path().join("legacy-docs");
    let destination = directory.join(manual.file_name().expect("manual name"));
    archive::mutate(&manual, &destination, "legacy-docs", ArchiveMode::Manual)
        .expect("mutate legacy docs");
    write_sums(
        &directory,
        &[destination
            .file_name()
            .expect("destination name")
            .to_str()
            .expect("utf8")],
    );
    assert_eq!(
        archive::validate(&destination, ArchiveMode::Manual, false).expect("legacy manual"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );
    assert_eq!(
        archive::validate(&destination, ArchiveMode::Manual, true).expect("legacy current"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );
}
