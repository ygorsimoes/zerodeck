//! Qualification predicate tests: trusted v2 evidence is built from exact bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest as _, Sha256};
use zerodeck_release::{
    FULL_SCENARIOS, PR_SCENARIOS, Predicate, PredicateInput, Profile, managed_asset, manual_asset,
};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("zerodeck-release-{label}-{}", uuid::Uuid::new_v4()));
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

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn archive(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for (name, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, bytes.as_slice())
            .expect("append");
    }
    builder.into_inner().expect("tar").finish().expect("gzip")
}

fn write_assets(dist: &Path, tag: &str) -> (String, String) {
    let wrapper = format!("zerodeck-{tag}-linux-x86_64");
    let manual = archive(&[
        (
            format!("{wrapper}/release.json"),
            br#"{"schema":1,"build_id":"build","version":"0.2.0"}"#.to_vec(),
        ),
        (
            format!("{wrapper}/systemd/zerodeck.service"),
            b"[Unit]\nDescription=test\n".to_vec(),
        ),
        (
            format!("{wrapper}/systemd/zerodeck-check.timer"),
            b"[Timer]\nOnCalendar=daily\n".to_vec(),
        ),
    ]);
    let managed = archive(&[(
        "release.json".to_owned(),
        br#"{"schema":1,"build_id":"build","version":"0.2.0"}"#.to_vec(),
    )]);
    fs::write(dist.join(manual_asset(tag)), &manual).expect("manual");
    fs::write(dist.join(managed_asset(tag)), &managed).expect("managed");
    fs::write(dist.join("zerodeck-install-linux-x86_64"), b"installer").expect("installer");
    fs::write(dist.join("ZeroDeck-Install.desktop"), b"launcher").expect("launcher");
    fs::write(dist.join("install.sh"), b"install-script").expect("install");
    let manual_digest = digest(&manual);
    let managed_digest = digest(&managed);
    let units = zerodeck_release::preview_units_digest(&dist.join(manual_asset(tag)))
        .expect("units digest");
    let candidate = serde_json::json!({
        "schema": 1,
        "tag": tag,
        "unitsSha256": units,
        "assets": {
            manual_asset(tag): {"size": manual.len(), "sha256": manual_digest},
            managed_asset(tag): {"size": managed.len(), "sha256": managed_digest},
            "zerodeck-install-linux-x86_64": {"size": 9, "sha256": digest(b"installer")},
            "ZeroDeck-Install.desktop": {"size": 8, "sha256": digest(b"launcher")},
            "install.sh": {"size": 14, "sha256": digest(b"install-script")},
        },
    });
    fs::write(
        dist.join("candidate.json"),
        serde_json::to_vec(&candidate).expect("candidate"),
    )
    .expect("candidate");
    (manual_digest, managed_digest)
}

fn input(dist: &Path, tag: &str, manual: &str, managed: &str) -> PredicateInput {
    PredicateInput {
        dist: dist.to_path_buf(),
        tag: tag.to_owned(),
        profile: Profile::Full,
        source_sha: "a".repeat(40),
        source_ref: format!("refs/tags/{tag}"),
        release_id: "123".to_owned(),
        run_id: 456,
        run_attempt: 2,
        harness_sha: "b".repeat(40),
        scenarios: FULL_SCENARIOS
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
        completed_at: 1_800_000_000,
        expected_manual_sha256: manual.to_owned(),
        expected_managed_sha256: managed.to_owned(),
    }
}

#[test]
fn builds_a_complete_predicate_from_exact_bytes() {
    let temp = Temp::new("complete");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);

    let predicate =
        Predicate::build(input(temp.path(), tag, &manual, &managed)).expect("predicate");
    predicate.verify().expect("valid");

    assert_eq!(predicate.schema, 2);
    assert_eq!(predicate.tag, tag);
    assert_eq!(predicate.source_sha, "a".repeat(40));
    assert_eq!(predicate.source_ref, format!("refs/tags/{tag}"));
    assert_eq!(predicate.release_id, "123");
    assert_eq!(predicate.run_id, 456);
    assert_eq!(predicate.run_attempt, 2);
    assert_eq!(predicate.harness_sha, "b".repeat(40));
    assert_eq!(predicate.platform, "linux-x86_64");
    assert_eq!(predicate.suite, "lifecycle-v2");
    assert_eq!(predicate.profile, Profile::Full);
    assert_eq!(predicate.manual_sha256, manual);
    assert_eq!(predicate.managed_sha256, managed);
    assert_eq!(predicate.installer_sha256, digest(b"installer"));
    assert_eq!(predicate.launcher_sha256, digest(b"launcher"));
    assert_eq!(predicate.install_sha256, digest(b"install-script"));
    assert_eq!(predicate.host_sha256, digest(b"installer"));
    assert_ne!(predicate.units_sha256, "0".repeat(64));
    assert_eq!(predicate.recover_sha256, None);
}

#[test]
fn rejects_digests_that_differ_from_signed_evidence() {
    let temp = Temp::new("digest");
    let tag = "v0.2.0";
    let (_manual, managed) = write_assets(temp.path(), tag);
    let mut request = input(temp.path(), tag, &"c".repeat(64), &managed);
    request.expected_manual_sha256 = "c".repeat(64);
    let error = Predicate::build(request).expect_err("mismatch");
    assert!(error.to_string().contains("digest mismatch"), "{error}");
}

#[test]
fn rejects_unknown_duplicate_and_incomplete_scenarios() {
    let temp = Temp::new("scenarios");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let base = input(temp.path(), tag, &manual, &managed);

    let mut unknown = base.clone();
    unknown.scenarios.push("made-up".to_owned());
    assert!(Predicate::build(unknown).is_err());

    let mut duplicate = base.clone();
    duplicate.scenarios.push("install".to_owned());
    assert!(Predicate::build(duplicate).is_err());

    let mut incomplete = base.clone();
    incomplete.scenarios = PR_SCENARIOS
        .iter()
        .map(|value| (*value).to_owned())
        .collect();
    incomplete.profile = Profile::Full;
    let error = Predicate::build(incomplete).expect_err("incomplete");
    assert!(error.to_string().contains("missing"), "{error}");
}

#[test]
fn rejects_invalid_identity_fields() {
    let temp = Temp::new("identity");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let base = input(temp.path(), tag, &manual, &managed);

    let mut zero = base.clone();
    zero.source_sha = "0".repeat(40);
    assert!(Predicate::build(zero).is_err());

    let mut sentinel = base.clone();
    sentinel.tag = "v0.0.0".to_owned();
    sentinel.source_ref = "refs/tags/v0.0.0".to_owned();
    assert!(Predicate::build(sentinel).is_err());

    let mut release = base.clone();
    release.release_id = "draft".to_owned();
    assert!(Predicate::build(release).is_err());

    let mut run = base;
    run.run_id = 0;
    assert!(Predicate::build(run).is_err());
}

#[test]
fn rejects_a_missing_required_asset() {
    let temp = Temp::new("missing");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    fs::remove_file(temp.path().join(managed_asset(tag))).expect("remove managed");

    let error =
        Predicate::build(input(temp.path(), tag, &manual, &managed)).expect_err("missing asset");
    assert!(error.to_string().contains("managed"), "{error}");
}

#[test]
fn rejects_an_invalid_tag() {
    let temp = Temp::new("tag");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let mut request = input(temp.path(), tag, &manual, &managed);
    request.tag = "0.2.0".to_owned();
    request.source_ref = "refs/tags/0.2.0".to_owned();

    let error = Predicate::build(request).expect_err("invalid tag");
    assert!(error.to_string().contains("tag"), "{error}");
}

#[test]
fn rejects_an_invalid_source_sha() {
    let temp = Temp::new("sha");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let mut request = input(temp.path(), tag, &manual, &managed);
    request.source_sha = "ABC".to_owned();

    let error = Predicate::build(request).expect_err("invalid sha");
    assert!(error.to_string().contains("source SHA"), "{error}");
}

#[test]
fn rejects_a_mismatched_source_ref() {
    let temp = Temp::new("ref");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let mut request = input(temp.path(), tag, &manual, &managed);
    request.source_ref = "refs/heads/main".to_owned();

    let error = Predicate::build(request).expect_err("mismatched ref");
    assert!(error.to_string().contains("source ref"), "{error}");
}

#[test]
fn rejects_a_tampered_predicate_document() {
    let temp = Temp::new("tamper");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let predicate =
        Predicate::build(input(temp.path(), tag, &manual, &managed)).expect("predicate");
    let mut document: serde_json::Value =
        serde_json::from_slice(&predicate.to_json().expect("json")).expect("value");

    document["schema"] = 3.into();
    let tampered: Predicate = serde_json::from_value(document.clone()).expect("schema");
    assert!(tampered.verify().is_err());

    document["schema"] = 2.into();
    document["managedSha256"] = "0".repeat(64).into();
    let tampered: Predicate = serde_json::from_value(document).expect("digest");
    assert!(tampered.verify().is_err());
}

#[test]
fn writes_the_predicate_atomically() {
    let temp = Temp::new("atomic");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let predicate =
        Predicate::build(input(temp.path(), tag, &manual, &managed)).expect("predicate");
    let output = temp.path().join("nested/predicate.json");
    predicate.write(&output).expect("write");
    let read: Predicate =
        serde_json::from_slice(&fs::read(&output).expect("read")).expect("predicate");
    assert_eq!(read, predicate);
    assert_eq!(
        fs::read_dir(output.parent().expect("parent"))
            .expect("entries")
            .count(),
        1,
        "atomic write must not leave a temporary file"
    );
}

#[test]
fn the_cli_writes_and_verifies_the_predicate_json() {
    let temp = Temp::new("cli");
    let tag = "v0.2.0";
    let (manual, managed) = write_assets(temp.path(), tag);
    let output = temp.path().join("predicate.json");

    let status = Command::new(env!("CARGO_BIN_EXE_zerodeck-release"))
        .args([
            "qualify",
            "--dist",
            temp.path().to_str().expect("dist"),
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
            "--harness-sha",
            &"b".repeat(40),
            "--expected-manual-sha256",
            &manual,
            "--expected-managed-sha256",
            &managed,
            "--scenario",
            "install",
            "--scenario",
            "confirm",
            "--scenario",
            "baseline",
            "--scenario",
            "upgrade",
            "--scenario",
            "rollback",
            "--scenario",
            "recovery",
            "--scenario",
            "negative-identity",
            "--completed-at",
            "1800000000",
            "--output",
            output.to_str().expect("output"),
        ])
        .status()
        .expect("run cli");
    assert!(status.success());

    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(&output).expect("read output")).expect("json");
    assert_eq!(document["schema"], 2);
    assert_eq!(document["tag"], tag);
    assert_eq!(document["harnessSha"], "b".repeat(40));
    assert_eq!(document["profile"], "full");
    assert_eq!(document["scenarios"][0], "install");
    assert_eq!(document["managedSha256"], managed);

    let verify = Command::new(env!("CARGO_BIN_EXE_zerodeck-release"))
        .args([
            "verify-predicate",
            "--input",
            output.to_str().expect("output"),
        ])
        .status()
        .expect("verify cli");
    assert!(verify.success());
}

#[test]
fn rejects_an_unknown_profile() {
    assert_eq!(Profile::parse("nightly"), None);
    assert_eq!(Profile::parse("pr"), Some(Profile::Pr));
    assert_eq!(Profile::parse("full"), Some(Profile::Full));
}
