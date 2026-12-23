//! Independent regression suite for finding 04 (backup/restore mixing snapshots).
//!
//! Every test asserts the desired full-replacement semantics from ADR 0004, so each one fails on
//! the unpatched implementation and records the observed defect in its assertion message.
//! Fault injection uses an `LD_PRELOAD` shim (`tests/fixtures/found04_fault.c`) against the real
//! `zerodeckctl` binary; no production code is modified.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use tar::{Archive, Builder, Header};
use uuid::Uuid;
use zerodeck_updater::{create_backup, restore_backup};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("zerodeck-found04-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, content: &[u8]) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write fixture");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(work: &TempDir) -> Command {
    fs::create_dir_all(work.path().join("root")).expect("root dir");
    let systemctl = work.path().join("systemctl");
    fs::write(&systemctl, "#!/bin/sh\nexit 3\n").expect("systemctl stub");
    let mut perms = fs::metadata(&systemctl).expect("stub meta").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&systemctl, perms).expect("stub mode");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"));
    cmd.arg("--root")
        .arg(work.path().join("root"))
        .env("ZERODECK_SYSTEMCTL", &systemctl)
        .env("ZERODECK_READY_URL", "http://127.0.0.1:1");
    cmd
}

fn run(cmd: &mut Command) -> Output {
    cmd.output().expect("run zerodeckctl")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn sha256_file(path: &Path) -> String {
    hex::encode(Sha256::digest(fs::read(path).expect("read archive")))
}

fn archive_entries(path: &Path) -> Vec<String> {
    let file = fs::File::open(path).expect("open archive");
    let mut archive = Archive::new(GzDecoder::new(file));
    archive
        .entries()
        .expect("entries")
        .map(|entry| {
            entry
                .expect("entry")
                .path()
                .expect("path")
                .display()
                .to_string()
        })
        .collect()
}

/// Relative file paths and their contents, so tree equality is byte-exact.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    if !dir.exists() {
        return out;
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current).expect("read_dir") {
            let entry = entry.expect("dir entry");
            let ty = entry.file_type().expect("file type");
            let path = entry.path();
            let rel = path
                .strip_prefix(dir)
                .expect("prefix")
                .to_string_lossy()
                .into_owned();
            if ty.is_dir() {
                stack.push(path);
            } else if ty.is_file() {
                out.insert(rel, fs::read(&path).expect("read file"));
            }
        }
    }
    out
}

fn prefix_entries(map: &BTreeMap<String, Vec<u8>>, root: &str) -> BTreeMap<String, Vec<u8>> {
    map.iter()
        .filter_map(|(path, data)| {
            path.strip_prefix(&format!("{root}/"))
                .map(|rest| (rest.to_owned(), data.clone()))
        })
        .collect()
}

fn extra_entries(path: &Path, prefix: &str) -> Vec<String> {
    fs::read_dir(path)
        .expect("read homebrew")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with(prefix))
        .collect()
}

fn restore_artifacts(home: &Path) -> Vec<String> {
    let mut artifacts = Vec::new();
    for prefix in [
        ".restore-staging-",
        ".restore-staged-",
        ".restore-confirm-",
        ".restore-abort-",
        ".settings.previous-",
        ".data.previous-",
        ".settings.rollback-",
        ".data.rollback-",
    ] {
        artifacts.extend(extra_entries(home, prefix));
    }
    artifacts.sort();
    artifacts
}

fn write_archive(path: &Path, manifest: &[u8], entries: &[(&str, &[u8])]) {
    let file = fs::File::create(path).expect("archive");
    let mut builder = Builder::new(GzEncoder::new(file, Compression::default()));
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(manifest.len()).expect("len"));
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "manifest.json", Cursor::new(manifest))
        .expect("manifest");
    for (name, data) in entries {
        let mut header = Header::new_gnu();
        header.set_size(u64::try_from(data.len()).expect("len"));
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, *name, Cursor::new(*data))
            .expect("entry");
    }
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip");
}

fn compile_shim(work: &TempDir) -> PathBuf {
    let so = work.path().join("found04_fault.so");
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/found04_fault.c"
    );
    let status = Command::new("cc")
        .args(["-shared", "-fPIC", "-O2", "-o"])
        .arg(&so)
        .arg(source)
        .arg("-ldl")
        .status()
        .expect("compile LD_PRELOAD shim");
    assert!(status.success(), "failed to compile fault shim");
    so
}

#[derive(Clone, Copy, Debug)]
enum RootState {
    Absent,
    Empty,
    Populated,
}

fn set_root(home: &Path, root: &str, state: RootState) {
    let dir = home.join(root);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove root");
    }
    match state {
        RootState::Absent => {}
        RootState::Empty => {
            fs::create_dir_all(&dir).expect("create empty root");
        }
        RootState::Populated => {
            fs::create_dir_all(dir.join("sub")).expect("create populated root");
            fs::write(dir.join("marker.txt"), format!("{root}-at-backup")).expect("write marker");
            fs::write(dir.join("sub/nested.txt"), format!("{root}-nested")).expect("write nested");
        }
    }
}

fn root_matches(dir: &Path, state: RootState) -> bool {
    match state {
        RootState::Absent => !dir.exists(),
        RootState::Empty => dir.is_dir() && fs::read_dir(dir).expect("read_dir").count() == 0,
        RootState::Populated => {
            let name = dir
                .file_name()
                .expect("root name")
                .to_string_lossy()
                .into_owned();
            dir.join("marker.txt").is_file()
                && fs::read_to_string(dir.join("marker.txt")).expect("marker")
                    == format!("{name}-at-backup")
                && fs::read_to_string(dir.join("sub/nested.txt")).expect("nested")
                    == format!("{name}-nested")
                && fs::read_dir(dir).expect("read_dir").count() == 2
        }
    }
}

/// F04-01: main reported scenario via the real CLI.
#[test]
fn found04_01_empty_data_root_is_not_restored_and_later_data_survives() {
    let work = TempDir::new("main");
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    fs::create_dir_all(home.join("settings")).expect("settings dir");
    fs::create_dir_all(home.join("data")).expect("empty data dir");
    work.write(
        "homebrew/settings/loader.json",
        br#"{"pluginOrder":["earlier"]}"#,
    );
    home.join("data").read_dir().expect("empty data");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    fs::write(
        home.join("settings/loader.json"),
        r#"{"pluginOrder":["later"]}"#,
    )
    .expect("later settings");
    fs::write(home.join("data/later.bin"), b"NEWER-DATA-AFTER-BACKUP").expect("later data");

    let restore = run(cli(&work)
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(restore.status.success(), "restore: {}", stderr(&restore));

    let entries = archive_entries(&archive);
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("loader.json");
    let later_survived = home.join("data/later.bin").exists();
    assert!(
        !later_survived && settings == r#"{"pluginOrder":["earlier"]}"#,
        "ADR 0004 requires whole-tree replacement: observed stdout={:?}, archive entries={:?}, \
         settings={:?}, data/later.bin exists={}",
        stdout(&restore).trim(),
        entries,
        settings,
        later_survived
    );
}

/// F04-02: full 3x3 matrix (absent / empty / populated) for both roots, backup vs restore time.
#[test]
fn found04_02_absent_empty_populated_matrix_for_both_roots() {
    let states = [RootState::Absent, RootState::Empty, RootState::Populated];
    let mut failures = Vec::new();
    let mut total = 0;

    for target in ["settings", "data"] {
        let other = if target == "settings" {
            "data"
        } else {
            "settings"
        };
        for backup_state in states {
            for current_state in states {
                total += 1;
                let work = TempDir::new("matrix");
                let home = work.path().join("homebrew");
                let archive = work.path().join("backup.tar.gz");
                fs::create_dir_all(&home).expect("home");

                set_root(&home, target, backup_state);
                set_root(&home, other, RootState::Populated);
                let outcome = create_backup(&home, &archive).expect("create backup");
                let expected_other = snapshot(&home.join(other));

                set_root(&home, target, current_state);
                let outcome =
                    restore_backup(&home, &archive, &outcome.sha256, None).expect("restore backup");

                let actual_target = snapshot(&home.join(target));
                let actual_other = prefix_entries(&snapshot(&home), other);
                let target_ok = match backup_state {
                    RootState::Absent => actual_target.is_empty() && !home.join(target).exists(),
                    RootState::Empty => actual_target.is_empty() && home.join(target).is_dir(),
                    RootState::Populated => root_matches(&home.join(target), backup_state),
                };
                if !target_ok || actual_other != expected_other {
                    failures.push(format!(
                        "{target}: backup={backup_state:?} current={current_state:?} \
                         => replaced={:?} target_files={:?} target_state_ok={target_ok} \
                         other_root_preserved={}",
                        outcome.replaced,
                        actual_target.keys().collect::<Vec<_>>(),
                        actual_other == expected_other
                    ));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{}/{} combinations violate whole-tree replacement:\n{}",
        failures.len(),
        total,
        failures.join("\n")
    );
}

/// F04-03: `read_dir` entry errors must fail the backup, not silently truncate it.
#[test]
fn found04_03_readdir_error_aborts_backup_instead_of_silently_truncating() {
    let work = TempDir::new("readdir");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/a.txt", b"A");
    work.write("homebrew/settings/b.txt", b"B");
    work.write("homebrew/settings/c.txt", b"C");
    work.write("homebrew/data/d.txt", b"D");

    // EIO on the 4th readdir64() call inside the backup process.
    let output = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "readdir_fail_nth")
        .env("ZERODECK_F04_N", "4")
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));

    let present: Vec<String> = fs::read_dir(home.join("settings"))
        .expect("settings")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !output.status.success() && !archive.exists(),
        "a read_dir EIO must abort the backup: exit={}, stdout={:?}, stderr={:?}, \
         archive_exists={}, archived={:?}, on-disk settings={:?}",
        output.status,
        stdout(&output).trim(),
        stderr(&output).trim(),
        archive.exists(),
        archive.exists().then(|| archive_entries(&archive)),
        present
    );
}

/// F04-04: a failure on the second root's swap must not leave a mixed tree or deleted backup.
#[test]
fn found04_04_failure_after_first_swap_keeps_previous_settings_tree() {
    let work = TempDir::new("swapfail");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");
    work.write("homebrew/data/state.bin", b"BACKUP-DATA");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    // Fail `data -> .data.previous-<tx>` after `settings` was already replaced.
    let output = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "rename_fail_nth")
        .env("ZERODECK_F04_MATCH_NEW", ".data.previous-")
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(
        !output.status.success(),
        "rename fault did not fail restore: stdout={:?}, stderr={:?}",
        stdout(&output).trim(),
        stderr(&output).trim()
    );
    assert!(
        stderr(&output).contains("F04 EIO on rename"),
        "fault injection did not fire: {}",
        stderr(&output).trim()
    );
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("settings");
    let data = fs::read_to_string(home.join("data/state.bin")).expect("data");
    let artifacts = restore_artifacts(&home);

    assert!(
        settings == "CURRENT-SETTINGS" && data == "CURRENT-DATA" && artifacts.is_empty(),
        "a failed restore left a mixed tree: exit={}, stderr={:?}, settings={:?}, data={:?}, \
         leftover artifacts={:?}",
        output.status,
        stderr(&output).trim(),
        settings,
        data,
        artifacts
    );
}

/// F04-05: abrupt process death between swaps, followed by a normal re-execution.
#[test]
fn found04_05_crash_between_swaps_rerun_leaves_orphan_staging() {
    let work = TempDir::new("crash");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");
    work.write("homebrew/data/state.bin", b"BACKUP-DATA");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    // _exit(137) before `data -> .data.previous-<tx>`, i.e. after settings was already swapped
    // but before the transaction was confirmed.
    let crashed = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "rename_exit_nth")
        .env("ZERODECK_F04_MATCH_NEW", ".data.previous-")
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert_eq!(
        crashed.status.code(),
        Some(137),
        "crash injection did not fire: stderr={}",
        stderr(&crashed)
    );
    let artifacts_after_crash = restore_artifacts(&home);

    let rerun = run(cli(&work)
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(rerun.status.success(), "rerun: {}", stderr(&rerun));
    let artifacts_after_rerun = restore_artifacts(&home);
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("settings");
    let data = fs::read_to_string(home.join("data/state.bin")).expect("data");

    assert!(
        artifacts_after_rerun.is_empty() && settings == "BACKUP-SETTINGS" && data == "BACKUP-DATA",
        "crash + rerun left orphan staging or mixed state: crash stderr={:?}, \
         rerun stdout={:?}, settings={:?}, data={:?}, artifacts after crash={:?}, \
         artifacts after rerun={:?}",
        stderr(&crashed).trim(),
        stdout(&rerun).trim(),
        settings,
        data,
        artifacts_after_crash,
        artifacts_after_rerun
    );
}

/// F04-08: crash + rerun with an ambiguous empty `data/` still mixes the two snapshots.
#[test]
fn found04_08_crash_rerun_with_empty_data_root_still_mixes_snapshots() {
    let work = TempDir::new("crash-empty");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    fs::create_dir_all(home.join("settings")).expect("settings");
    fs::create_dir_all(home.join("data")).expect("empty data");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/later.bin", b"NEWER-DATA");

    // _exit(137) before `.restore-staged-<tx>-settings -> settings`: settings was already moved
    // to `.settings.previous-<tx>` and no transaction confirmation exists yet.
    let crashed = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "rename_exit_nth")
        .env("ZERODECK_F04_MATCH_OLD", ".restore-staged-")
        .env("ZERODECK_F04_MATCH_NEW", home.join("settings"))
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert_eq!(
        crashed.status.code(),
        Some(137),
        "crash injection did not fire: stderr={}",
        stderr(&crashed)
    );
    assert!(
        !home.join("settings").exists(),
        "crash should happen after settings was parked; settings still exists"
    );

    let rerun = run(cli(&work)
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(rerun.status.success(), "rerun: {}", stderr(&rerun));
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("settings");
    let later_survived = home.join("data/later.bin").exists();
    let artifacts = restore_artifacts(&home);

    assert!(
        !later_survived && artifacts.is_empty() && settings == "BACKUP-SETTINGS",
        "crash + rerun with empty data/ mixed snapshots: crash stderr={:?}, rerun stdout={:?}, \
         settings={:?}, data/later.bin exists={}, leftover artifacts={:?}",
        stderr(&crashed).trim(),
        stdout(&rerun).trim(),
        settings,
        later_survived,
        artifacts
    );
}

/// Crash after parking `settings` and rerun with a schema 1 archive omitting `settings` must not
/// leave `settings/` missing (nor delete `.settings.previous-*` without confirmation).
#[test]
fn found04_09_crash_then_legacy_restore_omitting_settings_preserves_settings() {
    let work = TempDir::new("legacy-crash");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");
    work.write("homebrew/data/state.bin", b"BACKUP-DATA");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    let crashed = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "rename_exit_nth")
        .env("ZERODECK_F04_MATCH_OLD", ".restore-staged-")
        .env("ZERODECK_F04_MATCH_NEW", home.join("settings"))
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert_eq!(
        crashed.status.code(),
        Some(137),
        "crash injection did not fire: stderr={}",
        stderr(&crashed)
    );
    assert!(
        !home.join("settings").exists(),
        "settings must be parked before the crash for this scenario"
    );

    let legacy = work.path().join("legacy.tar.gz");
    write_archive(
        &legacy,
        br#"{"schema":1,"created_unix":0,"source":"legacy","roots":["settings","data"]}"#,
        &[("data/state.bin", b"LEGACY-DATA")],
    );
    let legacy_digest = sha256_file(&legacy);
    let rerun = run(cli(&work)
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&legacy)
        .arg("--sha256")
        .arg(&legacy_digest));
    assert!(rerun.status.success(), "rerun: {}", stderr(&rerun));
    let settings = fs::read_to_string(home.join("settings/loader.json"))
        .expect("settings must be recovered, not lost");
    let data = fs::read_to_string(home.join("data/state.bin")).expect("legacy data");
    let artifacts = restore_artifacts(&home);

    assert!(
        settings == "CURRENT-SETTINGS" && data == "LEGACY-DATA" && artifacts.is_empty(),
        "crash + legacy rerun lost settings or left artifacts: crash stderr={:?}, \
         rerun stderr={:?}, settings={:?}, data={:?}, leftover artifacts={:?}",
        stderr(&crashed).trim(),
        stderr(&rerun).trim(),
        settings,
        data,
        artifacts
    );
}

/// F04-06: manifest `roots` is parsed but ignored by restore; archive layout alone drives swaps.
#[test]
fn found04_06_manifest_roots_are_not_authoritative_for_restore() {
    let work = TempDir::new("manifest");
    let home = work.path().join("homebrew");
    let archive = work.path().join("handcrafted.tar.gz");
    fs::create_dir_all(home.join("settings")).expect("settings");
    fs::create_dir_all(home.join("data")).expect("data");
    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    let file = fs::File::create(&archive).expect("archive");
    let mut builder = Builder::new(GzEncoder::new(file, Compression::default()));
    let body = br#"{"schema":1,"created_unix":0,"source":"handcrafted","roots":["settings"]}"#;
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(body.len()).expect("len"));
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "manifest.json", Cursor::new(&body[..]))
        .expect("manifest");
    let data = b"ARCHIVE-DATA";
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(data.len()).expect("len"));
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "data/state.bin", Cursor::new(&data[..]))
        .expect("data entry");
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip");

    let digest = sha256_file(&archive);
    let outcome = restore_backup(&home, &archive, &digest, None).expect("restore");
    let current_data = fs::read_to_string(home.join("data/state.bin")).expect("data");

    assert!(
        !outcome.replaced.contains(&"data".to_owned()) && current_data == "CURRENT-DATA",
        "restore ignored manifest.roots=[\"settings\"] and swapped data anyway: \
         replaced={:?}, data={:?}",
        outcome.replaced,
        current_data
    );
}

/// F04-07 (additional risk): `swap_tree` cleanup of the previous tree for non-directory targets.
#[test]
fn found04_07_previous_non_directory_tree_cleanup() {
    let mut findings = Vec::new();
    for kind in ["symlink-to-dir", "regular-file"] {
        let work = TempDir::new("previous");
        let home = work.path().join("homebrew");
        let archive = work.path().join("backup.tar.gz");
        fs::create_dir_all(home.join("settings")).expect("settings");
        match kind {
            "symlink-to-dir" => {
                fs::create_dir_all(home.join("external-data")).expect("external target");
                std::os::unix::fs::symlink(home.join("external-data"), home.join("data"))
                    .expect("data symlink");
            }
            _ => {
                fs::write(home.join("data"), b"OLD-FILE-DATA").expect("data file");
            }
        }
        // Hand-craft the archive: create_backup refuses symlinks and non-dir roots.
        let file = fs::File::create(&archive).expect("archive");
        let mut builder = Builder::new(GzEncoder::new(file, Compression::default()));
        let body =
            br#"{"schema":1,"created_unix":0,"source":"handcrafted","roots":["settings","data"]}"#;
        let mut header = Header::new_gnu();
        header.set_size(u64::try_from(body.len()).expect("len"));
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "manifest.json", Cursor::new(&body[..]))
            .expect("manifest");
        let data = b"ARCHIVE-DATA";
        let mut header = Header::new_gnu();
        header.set_size(u64::try_from(data.len()).expect("len"));
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "data/state.bin", Cursor::new(&data[..]))
            .expect("data entry");
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip");

        let digest = sha256_file(&archive);
        let outcome = restore_backup(&home, &archive, &digest, None).expect("restore");
        let orphans = extra_entries(&home, ".data.previous-");
        if !orphans.is_empty() {
            findings.push(format!(
                "{kind}: replaced={:?} orphans={:?}",
                outcome.replaced, orphans
            ));
        }
    }
    assert!(
        findings.is_empty(),
        "swap_tree left orphan `.data.previous-*` entries:\n{}",
        findings.join("\n")
    );
}

/// F04-10: a directory fsync failure right after parking the first root must roll the rename back.
#[test]
fn found04_10_dir_fsync_failure_after_parking_root_rolls_back() {
    let work = TempDir::new("fsync-swap");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");
    work.write("homebrew/data/state.bin", b"BACKUP-DATA");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    // The rename `settings -> .settings.previous-<tx>` succeeds, then its directory fsync fails.
    let output = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "fsync_after_rename_fail")
        .env("ZERODECK_F04_MATCH_NEW", ".settings.previous-")
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(
        !output.status.success(),
        "fsync fault did not fail restore: stdout={:?}, stderr={:?}",
        stdout(&output).trim(),
        stderr(&output).trim()
    );
    assert!(
        stderr(&output).contains("F04 EIO on directory fsync"),
        "fault injection did not fire: {}",
        stderr(&output).trim()
    );
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("settings");
    let data = fs::read_to_string(home.join("data/state.bin")).expect("data");
    let artifacts = restore_artifacts(&home);

    assert!(
        settings == "CURRENT-SETTINGS" && data == "CURRENT-DATA" && artifacts.is_empty(),
        "a post-rename fsync failure broke rollback: exit={}, stderr={:?}, settings={:?}, \
         data={:?}, leftover artifacts={:?}",
        output.status,
        stderr(&output).trim(),
        settings,
        data,
        artifacts
    );
}

/// F04-11: a directory fsync failure after renaming the confirmation marker must not confirm the
/// aborted transaction; rollback restores both roots and no marker survives.
#[test]
fn found04_11_dir_fsync_failure_after_confirmation_marker_rolls_back() {
    let work = TempDir::new("fsync-marker");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");
    work.write("homebrew/data/state.bin", b"BACKUP-DATA");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    // The rename of `.restore-confirm-<tx>.tmp` to `.restore-confirm-<tx>` succeeds, then its
    // directory fsync fails.
    let output = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "fsync_after_rename_fail")
        .env("ZERODECK_F04_MATCH_NEW", ".restore-confirm-")
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(
        !output.status.success(),
        "fsync fault did not fail restore: stdout={:?}, stderr={:?}",
        stdout(&output).trim(),
        stderr(&output).trim()
    );
    assert!(
        stderr(&output).contains("F04 EIO on directory fsync"),
        "fault injection did not fire: {}",
        stderr(&output).trim()
    );
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("settings");
    let data = fs::read_to_string(home.join("data/state.bin")).expect("data");
    let confirms = extra_entries(&home, ".restore-confirm-");
    let artifacts = restore_artifacts(&home);

    assert!(
        settings == "CURRENT-SETTINGS"
            && data == "CURRENT-DATA"
            && confirms.is_empty()
            && artifacts.is_empty(),
        "a post-marker fsync failure left the transaction confirmed: exit={}, stderr={:?}, \
         settings={:?}, data={:?}, confirm markers={:?}, leftover artifacts={:?}",
        output.status,
        stderr(&output).trim(),
        settings,
        data,
        confirms,
        artifacts
    );
}

/// F04-12: a directory fsync failure right after installing the staged root must remove the new
/// tree and restore the parked previous tree.
#[test]
fn found04_12_dir_fsync_failure_after_install_rolls_back_to_previous() {
    let work = TempDir::new("fsync-install");
    let shim = compile_shim(&work);
    let home = work.path().join("homebrew");
    let archive = work.path().join("backup.tar.gz");
    work.write("homebrew/settings/loader.json", b"BACKUP-SETTINGS");
    work.write("homebrew/data/state.bin", b"BACKUP-DATA");

    let backup = run(cli(&work)
        .arg("backup")
        .arg("--homebrew")
        .arg(&home)
        .arg("--output")
        .arg(&archive));
    assert!(backup.status.success(), "backup: {}", stderr(&backup));
    let digest = sha256_file(&archive);

    work.write("homebrew/settings/loader.json", b"CURRENT-SETTINGS");
    work.write("homebrew/data/state.bin", b"CURRENT-DATA");

    // `.restore-staged-<tx>-settings -> settings` succeeds, then its directory fsync fails.
    let output = run(cli(&work)
        .env("LD_PRELOAD", &shim)
        .env("ZERODECK_F04_FAULT", "fsync_after_rename_fail")
        .env("ZERODECK_F04_MATCH_OLD", ".restore-staged-")
        .env("ZERODECK_F04_MATCH_NEW", home.join("settings"))
        .arg("restore")
        .arg("--homebrew")
        .arg(&home)
        .arg("--archive")
        .arg(&archive)
        .arg("--sha256")
        .arg(&digest));
    assert!(
        !output.status.success(),
        "fsync fault did not fail restore: stdout={:?}, stderr={:?}",
        stdout(&output).trim(),
        stderr(&output).trim()
    );
    assert!(
        stderr(&output).contains("F04 EIO on directory fsync"),
        "fault injection did not fire: {}",
        stderr(&output).trim()
    );
    let settings = fs::read_to_string(home.join("settings/loader.json")).expect("settings");
    let data = fs::read_to_string(home.join("data/state.bin")).expect("data");
    let artifacts = restore_artifacts(&home);

    assert!(
        settings == "CURRENT-SETTINGS" && data == "CURRENT-DATA" && artifacts.is_empty(),
        "a post-install fsync failure kept the new tree: exit={}, stderr={:?}, settings={:?}, \
         data={:?}, leftover artifacts={:?}",
        output.status,
        stderr(&output).trim(),
        settings,
        data,
        artifacts
    );
}
