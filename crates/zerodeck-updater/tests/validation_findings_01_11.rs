//! Independent validation tests for findings 01 (backup --check writes) and 11 (CLI/release notes).
//!
//! Each test asserts the corrected contract, so it fails on the current implementation.

#![cfg(unix)]
#![allow(clippy::too_many_lines)]

use std::fs::{self, File, FileTimes};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-validation-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("temp");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, contents: &[u8], mode: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, contents).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

fn dir_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

fn render_output(output: &Output) -> String {
    format!(
        "status={:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn backup_command(root: &Path, output: &Path, homebrew: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zerodeck"));
    command
        .arg("--controller")
        .arg(env!("CARGO_BIN_EXE_zerodeckctl"))
        .arg("--root")
        .arg(root)
        .arg("--check")
        .arg("backup")
        .arg("--output")
        .arg(output)
        .arg("--homebrew")
        .arg(homebrew);
    command
}

#[test]
fn finding_01_backup_check_does_not_replace_an_existing_output() {
    let temp = Temp::new("backup-check-existing");
    let root = temp.0.join("root");
    let homebrew = temp.0.join("homebrew");
    fs::create_dir_all(&root).expect("root");
    write_file(
        &homebrew.join("settings/plugin/settings.json"),
        br#"{"token":"do-not-touch"}"#,
        0o644,
    );
    write_file(
        &homebrew.join("data/plugin/state.bin"),
        b"state-bytes",
        0o600,
    );

    let out = temp.0.join("out-existing");
    fs::create_dir_all(&out).expect("out");
    let sentinel = out.join("backup.tar.gz");
    let sentinel_bytes = b"SENTINEL: backup --check must not replace this file";
    write_file(&sentinel, sentinel_bytes, 0o640);
    let sentinel_file = File::options().write(true).open(&sentinel).expect("open");
    sentinel_file
        .set_times(
            FileTimes::new()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
        )
        .expect("set mtime");
    drop(sentinel_file);
    let before_metadata = fs::metadata(&sentinel).expect("metadata before");
    let before_entries = dir_entries(&out);

    let output = backup_command(&root, &sentinel, &homebrew)
        .output()
        .expect("run zerodeck backup --check");
    let rendered = render_output(&output);

    let after_bytes = fs::read(&sentinel).expect("read sentinel after");
    let after_metadata = fs::metadata(&sentinel).expect("metadata after");
    let after_entries = dir_entries(&out);
    let mut violations = Vec::new();
    if after_bytes != sentinel_bytes {
        violations.push(format!(
            "sentinel bytes changed: before={} bytes after={} bytes (prefix={:?})",
            sentinel_bytes.len(),
            after_bytes.len(),
            &after_bytes[..after_bytes.len().min(8)]
        ));
    }
    if after_entries != before_entries {
        violations.push(format!(
            "output directory changed: before={before_entries:?} after={after_entries:?}"
        ));
    }
    for (field, before, after) in [
        (
            "mode",
            u128::from(before_metadata.mode()),
            u128::from(after_metadata.mode()),
        ),
        (
            "len",
            u128::from(before_metadata.len()),
            u128::from(after_metadata.len()),
        ),
        (
            "uid",
            u128::from(before_metadata.uid()),
            u128::from(after_metadata.uid()),
        ),
        (
            "gid",
            u128::from(before_metadata.gid()),
            u128::from(after_metadata.gid()),
        ),
        (
            "ino",
            u128::from(before_metadata.ino()),
            u128::from(after_metadata.ino()),
        ),
        (
            "mtime",
            u128::from(
                before_metadata
                    .modified()
                    .expect("mtime before")
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .expect("epoch")
                    .as_secs(),
            ),
            u128::from(
                after_metadata
                    .modified()
                    .expect("mtime after")
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .expect("epoch")
                    .as_secs(),
            ),
        ),
    ] {
        if before != after {
            violations.push(format!(
                "sentinel metadata {field} changed: {before} -> {after}"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "backup --check wrote with an existing output:\n{}\n{rendered}",
        violations.join("\n")
    );
}

#[test]
fn finding_01_backup_check_does_not_create_an_absent_output() {
    let temp = Temp::new("backup-check-absent");
    let root = temp.0.join("root");
    let homebrew = temp.0.join("homebrew");
    fs::create_dir_all(&root).expect("root");
    write_file(
        &homebrew.join("settings/plugin/settings.json"),
        br#"{"token":"do-not-touch"}"#,
        0o644,
    );
    write_file(
        &homebrew.join("data/plugin/state.bin"),
        b"state-bytes",
        0o600,
    );

    let out_absent = temp.0.join("out-absent");
    fs::create_dir_all(&out_absent).expect("out absent");
    let missing = out_absent.join("backup.tar.gz");
    let before_absent_entries = dir_entries(&out_absent);
    let output = backup_command(&root, &missing, &homebrew)
        .output()
        .expect("run zerodeck backup --check without output");
    let rendered = render_output(&output);
    let after_absent_entries = dir_entries(&out_absent);
    let mut violations = Vec::new();
    if missing.exists() {
        violations.push(format!(
            "backup --check created {} ({} bytes, prefix={:?})",
            missing.display(),
            fs::metadata(&missing).map_or(0, |meta| meta.len()),
            fs::read(&missing)
                .map_or_else(|_| Vec::new(), |bytes| bytes[..bytes.len().min(8)].to_vec())
        ));
    }
    if after_absent_entries != before_absent_entries {
        violations.push(format!(
            "output directory changed: before={before_absent_entries:?} after={after_absent_entries:?}"
        ));
    }
    assert!(
        violations.is_empty(),
        "backup --check wrote without a prior output:\n{}\n{rendered}",
        violations.join("\n")
    );
}

#[test]
fn finding_11a_upgrade_check_reads_protected_state_through_the_privileged_path() {
    let temp = Temp::new("upgrade-check-privileged");
    let bin = temp.0.join("bin");
    let root = temp.0.join("root");
    fs::create_dir_all(&bin).expect("bin");
    fs::create_dir_all(&root).expect("root");
    let controller = bin.join("zerodeckctl");
    let args_log = temp.0.join("controller.args");
    let sudo_log = temp.0.join("sudo.log");

    write_file(
        &bin.join("sudo"),
        br#"#!/bin/sh
printf '%s\n' "$@" >> "$ZERODECK_SUDO_LOG"
while [ $# -gt 0 ]; do
  case "$1" in
    --preserve-env=*) shift ;;
    --*) shift ;;
    *) break ;;
  esac
done
export ZERODECK_VIA_SUDO=1
exec "$@"
"#,
        0o755,
    );
    write_file(
        &controller,
        br#"#!/bin/sh
printf '%s\n' "$@" > "$ZERODECK_ARGS"
if [ "${ZERODECK_VIA_SUDO:-}" != "1" ]; then
  echo "zerodeckctl: cannot read state/update.json: Permission denied (os error 13)" >&2
  exit 1
fi
echo '{"available":null}'
"#,
        0o755,
    );

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeck"))
        .arg("--controller")
        .arg(&controller)
        .arg("--root")
        .arg(&root)
        .args(["--json", "--check", "upgrade"])
        .env(
            "PATH",
            format!(
                "{}:{}",
                bin.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .env("ZERODECK_SUDO_LOG", &sudo_log)
        .env("ZERODECK_ARGS", &args_log)
        .output()
        .expect("run zerodeck upgrade --check --json");
    let rendered = render_output(&output);
    let sudo = fs::read_to_string(&sudo_log).unwrap_or_default();

    assert!(
        output.status.success(),
        "upgrade --check --json did not request the privileged controller path:\nsudo log:\n{sudo}\n{rendered}"
    );
    let document: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!("upgrade --check --json did not print JSON ({error}):\n{sudo}\n{rendered}")
        });
    assert!(
        document.is_object(),
        "expected a JSON object, got {document}"
    );
    assert!(
        sudo.contains("zerodeckctl"),
        "the controller was not invoked through sudo:\n{sudo}\n{rendered}"
    );
}

#[test]
fn finding_11b_update_check_offline_json_with_preview_active_emits_json() {
    let temp = Temp::new("preview-offline-json");
    let root = temp.0.join("root");
    fs::create_dir_all(root.join("state")).expect("state");
    let digest = zerodeck_updater::GenerationId::new("d".repeat(64)).expect("digest");
    let mut state = zerodeck_updater::UpdateState::new();
    state.preview = Some(zerodeck_updater::PreviewSession {
        schema: zerodeck_updater::PREVIEW_SESSION_SCHEMA,
        pr: 11,
        tested_sha: "e".repeat(40),
        scope: zerodeck_updater::PreviewScope::Managed,
        version: "0.1.4".to_owned(),
        build_id: "build".to_owned(),
        digest,
        assets: None,
        anchor: None,
        anchor_host: None,
        anchor_host_backup: None,
        previous_preview: None,
        entered_at: 1,
        expires: u64::MAX,
    });
    zerodeck_updater::StateStore::new(root.join("state/update.json"))
        .write(&state)
        .expect("write state");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .arg("--root")
        .arg(&root)
        .args([
            "update",
            "--check-only",
            "--read-only",
            "--offline",
            "--json",
        ])
        .output()
        .expect("run zerodeckctl update --check-only --read-only --offline --json");
    let rendered = render_output(&output);
    assert!(
        output.status.success(),
        "offline JSON check failed unexpectedly:\n{rendered}"
    );
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "update --check-only --read-only --offline --json emitted non-JSON stdout ({error}):\n{rendered}"
        )
    });
    assert!(
        document.is_object(),
        "expected one JSON object, got {document}:\n{rendered}"
    );
}
