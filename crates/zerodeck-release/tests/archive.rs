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

const MANUAL_WRAPPER: &str = "zerodeck-v0.1.0-linux-x86_64";
const MANUAL_NAME: &str = "zerodeck-v0.1.0-linux-x86_64.tar.gz";
const MANAGED_NAME: &str = "zerodeck-v0.1.0-linux-x86_64.managed.tar.gz";

fn add_manual_file(
    builder: &mut Builder,
    excluded: &[&str],
    relative: &str,
    mode: u32,
    data: &[u8],
) {
    if excluded.contains(&relative) {
        return;
    }
    builder.file(&format!("{MANUAL_WRAPPER}/{relative}"), mode, data);
}

fn manual_archive() -> Vec<u8> {
    manual_archive_excluding(&[])
}

fn manual_archive_excluding(excluded: &[&str]) -> Vec<u8> {
    let mut builder = Builder::new();
    builder.dir(MANUAL_WRAPPER, 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/bin"), 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/python"), 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/python/zerodeck_py_host"), 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/frontend"), 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/systemd"), 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/docs"), 0o755);
    builder.dir(&format!("{MANUAL_WRAPPER}/docs/guides"), 0o755);
    for binary in [
        "zerodeckd",
        "zerodeckctl",
        "zerodeck-install",
        "zerodeck-recover",
        "zerodeck",
    ] {
        add_manual_file(
            &mut builder,
            excluded,
            &format!("bin/{binary}"),
            0o755,
            b"#!/usr/bin/env bash\nexit 0\n",
        );
    }
    add_manual_file(&mut builder, excluded, "install.sh", 0o755, b"#!/bin/sh\n");
    add_manual_file(&mut builder, excluded, "trusted-root.json", 0o644, b"{}\n");
    add_manual_file(&mut builder, excluded, "LICENSE", 0o644, b"MIT\n");
    add_manual_file(&mut builder, excluded, "README.md", 0o644, b"# fixture\n");
    add_manual_file(
        &mut builder,
        excluded,
        "docs/RELEASE.md",
        0o644,
        b"# release\n",
    );
    add_manual_file(&mut builder, excluded, "docs/README.md", 0o644, b"# docs\n");
    add_manual_file(
        &mut builder,
        excluded,
        "docs/guides/steamdeck.md",
        0o644,
        b"# steam deck\n",
    );
    add_manual_file(
        &mut builder,
        excluded,
        "docs/PERFORMANCE.md",
        0o644,
        b"# performance\n",
    );
    add_manual_file(
        &mut builder,
        excluded,
        "ZeroDeck-Install.desktop",
        0o644,
        b"[Desktop Entry]\n",
    );
    add_manual_file(
        &mut builder,
        excluded,
        "python/zerodeck_py_host/__init__.py",
        0o644,
        b"# fixture\n",
    );
    add_manual_file(
        &mut builder,
        excluded,
        "frontend/index.js",
        0o644,
        b"export default {};\n",
    );
    for unit in REQUIRED_UNITS {
        add_manual_file(
            &mut builder,
            excluded,
            &format!("systemd/{unit}"),
            0o644,
            b"[Unit]\nDescription=fixture\n",
        );
    }
    add_manual_file(&mut builder, excluded, "release.json", 0o644, RELEASE_JSON);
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
    let manual = root.join(MANUAL_NAME);
    let managed = root.join(MANAGED_NAME);
    fs::write(&manual, manual_archive()).expect("write manual");
    fs::write(&managed, managed_archive()).expect("write managed");
    write_sums(root, &[MANUAL_NAME, MANAGED_NAME]);
    (manual, managed)
}

fn write_archive(directory: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(directory).expect("create archive directory");
    let path = directory.join(name);
    fs::write(&path, bytes).expect("write archive");
    path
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
            "parent-long",
            ArchiveMode::Managed,
            &managed,
            "parent-traversing archive path",
        ),
        (
            "mixed-wrapper",
            ArchiveMode::Managed,
            &managed,
            "managed archive must contain exactly",
        ),
        (
            "mixed-wrapper",
            ArchiveMode::Manual,
            &manual,
            "manual archive must contain exactly one wrapper directory",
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

    let managed_destination = temp.path().join("legacy-managed").join(MANAGED_NAME);
    let error = archive::mutate(
        &manual,
        &managed_destination,
        "legacy-docs",
        ArchiveMode::Managed,
    )
    .expect_err("legacy docs are manual-only");
    assert!(
        error
            .to_string()
            .contains("legacy docs only make sense for a manual archive"),
        "{error}"
    );
}

#[test]
fn rejects_missing_malformed_and_tampered_checksums() {
    let temp = Temp::new("checksums");

    let missing_dir = temp.path().join("missing");
    let missing = write_archive(&missing_dir, MANUAL_NAME, &manual_archive());
    let error =
        archive::validate(&missing, ArchiveMode::Manual, false).expect_err("missing checksums");
    assert!(
        error.to_string().contains("missing checksum manifest"),
        "{error}"
    );

    let malformed_dir = temp.path().join("malformed");
    let malformed = write_archive(&malformed_dir, MANUAL_NAME, &manual_archive());
    fs::write(
        malformed_dir.join("SHA256SUMS.txt"),
        "not a checksum line\n",
    )
    .expect("write malformed sums");
    let error =
        archive::validate(&malformed, ArchiveMode::Manual, false).expect_err("malformed sums");
    assert!(
        error.to_string().contains("malformed checksum line"),
        "{error}"
    );

    let tampered_dir = temp.path().join("tampered");
    let tampered = write_archive(&tampered_dir, MANUAL_NAME, &manual_archive());
    write_sums(&tampered_dir, &[MANUAL_NAME]);
    let sums = fs::read_to_string(tampered_dir.join("SHA256SUMS.txt")).expect("read sums");
    let (_, name) = sums.split_once("  ").expect("checksum separator");
    fs::write(
        tampered_dir.join("SHA256SUMS.txt"),
        format!("{}  {}", "0".repeat(64), name),
    )
    .expect("write tampered sums");
    let error = archive::validate(&tampered, ArchiveMode::Manual, false).expect_err("tampered sum");
    assert!(error.to_string().contains("checksum mismatch"), "{error}");
}

#[test]
fn rejects_checksum_entries_outside_the_release_directory() {
    let temp = Temp::new("checksum-paths");
    let archive = manual_archive();
    for (label, bad_name) in [("parent", "../outside"), ("absolute", "/etc/passwd")] {
        let directory = temp.path().join(label);
        let path = write_archive(&directory, MANUAL_NAME, &archive);
        let digest = sha256(fs::read(&path).expect("read").as_slice());
        fs::write(
            directory.join("SHA256SUMS.txt"),
            format!("{digest}  {MANUAL_NAME}\n{}  {bad_name}\n", "0".repeat(64)),
        )
        .expect("write hostile sums");
        let error = archive::validate(&path, ArchiveMode::Manual, false).expect_err(label);
        assert!(
            error
                .to_string()
                .contains("checksum entry must stay inside the release directory"),
            "{label}: {error}"
        );
    }
}

#[test]
fn current_manual_requires_the_docs_map() {
    let temp = Temp::new("current-docs");
    let directory = temp.path().join("without-readme");
    let archive = write_archive(
        &directory,
        MANUAL_NAME,
        &manual_archive_excluding(&["docs/README.md"]),
    );
    write_sums(&directory, &[MANUAL_NAME]);
    assert_eq!(
        archive::validate(&archive, ArchiveMode::Manual, false).expect("legacy validation"),
        ("0.1.0".to_owned(), "fixture-build".to_owned())
    );
    let error = archive::validate(&archive, ArchiveMode::Manual, true)
        .expect_err("--current requires docs/README.md");
    assert!(
        error
            .to_string()
            .contains("missing required file: zerodeck-v0.1.0-linux-x86_64/docs/README.md"),
        "{error}"
    );
}

#[test]
fn cli_archive_identity_and_mutate_commands() {
    let temp = Temp::new("cli");
    let (manual, managed) = write_pair(temp.path());

    let identity = Command::new(binary())
        .args([
            "archive",
            "identity",
            manual.to_str().expect("manual path"),
            "manual",
        ])
        .output()
        .expect("run archive identity");
    assert!(
        identity.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&identity.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&identity.stdout),
        "0.1.0\nfixture-build\n"
    );

    let destination = temp.path().join("mutated").join(MANAGED_NAME);
    let mutate = Command::new(binary())
        .args([
            "archive",
            "mutate",
            managed.to_str().expect("managed path"),
            destination.to_str().expect("destination path"),
            "missing-release",
            "managed",
        ])
        .output()
        .expect("run archive mutate");
    assert!(
        mutate.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&mutate.stderr)
    );
    let invalid = Command::new(binary())
        .args([
            "archive",
            "validate",
            destination.to_str().expect("destination path"),
            "managed",
        ])
        .output()
        .expect("run archive validate");
    assert_eq!(invalid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("release archive invalid:"));
}
