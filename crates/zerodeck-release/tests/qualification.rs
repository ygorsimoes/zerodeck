//! Qualification predicate tests: the trusted v2 evidence is built from exact bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest as _, Sha256};
use zerodeck_release::{Predicate, PredicateInput, Profile};

fn temp_dir(label: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("zerodeck-release-{label}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn write_assets(dist: &Path, tag: &str) {
    let assets = [
        (
            format!("zerodeck-{tag}-linux-x86_64.tar.gz"),
            b"manual".as_slice(),
        ),
        (
            format!("zerodeck-{tag}-linux-x86_64.managed.tar.gz"),
            b"managed".as_slice(),
        ),
        (
            "zerodeck-install-linux-x86_64".to_owned(),
            b"installer".as_slice(),
        ),
        (
            "ZeroDeck-Install.desktop".to_owned(),
            b"launcher".as_slice(),
        ),
        ("install.sh".to_owned(), b"install-script".as_slice()),
    ];
    for (name, bytes) in assets {
        fs::write(dist.join(name), bytes).expect("write asset");
    }
}

fn input(dist: &Path, tag: &str) -> PredicateInput {
    PredicateInput {
        dist: dist.to_path_buf(),
        tag: tag.to_owned(),
        profile: Profile::Full,
        source_sha: "a".repeat(40),
        source_ref: format!("refs/tags/{tag}"),
        release_id: "123".to_owned(),
        run_id: 456,
        run_attempt: 2,
        scenarios: vec!["clean-install".to_owned(), "upgrade".to_owned()],
        completed_at: 1_800_000_000,
    }
}

#[test]
fn builds_a_complete_predicate_from_exact_bytes() {
    let dist = temp_dir("complete");
    let tag = "v0.2.0";
    write_assets(&dist, tag);

    let predicate = Predicate::build(input(&dist, tag)).expect("predicate");

    assert_eq!(predicate.schema, 2);
    assert_eq!(predicate.tag, tag);
    assert_eq!(predicate.source_sha, "a".repeat(40));
    assert_eq!(predicate.source_ref, format!("refs/tags/{tag}"));
    assert_eq!(predicate.release_id, "123");
    assert_eq!(predicate.run_id, 456);
    assert_eq!(predicate.run_attempt, 2);
    assert_eq!(predicate.platform, "linux-x86_64");
    assert_eq!(predicate.suite, "lifecycle-v2");
    assert_eq!(predicate.profile, Profile::Full);
    assert_eq!(predicate.scenarios, ["clean-install", "upgrade"]);
    assert_eq!(predicate.completed_at, 1_800_000_000);
    assert_eq!(predicate.manual_sha256, digest(b"manual"));
    assert_eq!(predicate.managed_sha256, digest(b"managed"));
    assert_eq!(predicate.installer_sha256, digest(b"installer"));
    assert_eq!(predicate.launcher_sha256, digest(b"launcher"));
    assert_eq!(predicate.install_sha256, digest(b"install-script"));
    assert_eq!(predicate.recover_sha256, None);
}

#[test]
fn includes_the_recover_binary_when_present() {
    let dist = temp_dir("recover");
    let tag = "v0.2.0";
    write_assets(&dist, tag);
    fs::write(dist.join("zerodeck-recover-linux-x86_64"), b"recover").expect("recover");

    let predicate = Predicate::build(input(&dist, tag)).expect("predicate");

    assert_eq!(predicate.recover_sha256, Some(digest(b"recover")));
}

#[test]
fn rejects_a_missing_required_asset() {
    let dist = temp_dir("missing");
    let tag = "v0.2.0";
    write_assets(&dist, tag);
    fs::remove_file(dist.join(format!("zerodeck-{tag}-linux-x86_64.managed.tar.gz")))
        .expect("remove managed");

    let error = Predicate::build(input(&dist, tag)).expect_err("missing asset");
    assert!(error.to_string().contains("managed"), "{error}");
}

#[test]
fn rejects_an_invalid_tag() {
    let dist = temp_dir("tag");
    write_assets(&dist, "v0.2.0");
    let mut request = input(&dist, "v0.2.0");
    request.tag = "0.2.0".to_owned();
    request.source_ref = "refs/tags/0.2.0".to_owned();

    let error = Predicate::build(request).expect_err("invalid tag");
    assert!(error.to_string().contains("tag"), "{error}");
}

#[test]
fn rejects_an_invalid_source_sha() {
    let dist = temp_dir("sha");
    let tag = "v0.2.0";
    write_assets(&dist, tag);
    let mut request = input(&dist, tag);
    request.source_sha = "ABC".to_owned();

    let error = Predicate::build(request).expect_err("invalid sha");
    assert!(error.to_string().contains("source SHA"), "{error}");
}

#[test]
fn rejects_a_mismatched_source_ref() {
    let dist = temp_dir("ref");
    let tag = "v0.2.0";
    write_assets(&dist, tag);
    let mut request = input(&dist, tag);
    request.source_ref = "refs/heads/main".to_owned();

    let error = Predicate::build(request).expect_err("mismatched ref");
    assert!(error.to_string().contains("source ref"), "{error}");
}

#[test]
fn rejects_an_unknown_profile() {
    assert_eq!(Profile::parse("nightly"), None);
    assert_eq!(Profile::parse("pr"), Some(Profile::Pr));
    assert_eq!(Profile::parse("full"), Some(Profile::Full));
}

#[test]
fn the_cli_writes_the_predicate_json() {
    let dist = temp_dir("cli");
    let tag = "v0.2.0";
    write_assets(&dist, tag);
    let output = dist.join("predicate.json");

    let status = Command::new(env!("CARGO_BIN_EXE_zerodeck-release"))
        .args([
            "qualify",
            "--dist",
            dist.to_str().expect("dist"),
            "--tag",
            tag,
            "--profile",
            "full",
            "--source-sha",
            &"a".repeat(40),
            "--source-ref",
            &format!("refs/tags/{tag}"),
            "--release-id",
            "123",
            "--run-id",
            "456",
            "--run-attempt",
            "2",
            "--scenario",
            "clean-install",
            "--completed-at",
            "1800000000",
            "--output",
            output.to_str().expect("output"),
        ])
        .status()
        .expect("run cli");
    assert!(status.success());

    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(output).expect("read output")).expect("json");
    assert_eq!(document["schema"], 2);
    assert_eq!(document["tag"], tag);
    assert_eq!(document["profile"], "full");
    assert_eq!(document["scenarios"][0], "clean-install");
    assert_eq!(document["managedSha256"], digest(b"managed"));
}
