//! Offline preview leave: restore the anchor generation/selection and, for full scope, the anchor host.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use zerodeck_updater::{
    ConfirmedGeneration, GenerationId, HostIdentity, PreviewScope, PreviewSession, Selection,
    StateStore, UpdateState,
};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-preview-switch-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("temp");
        let systemctl = path.join("systemctl");
        fs::write(
            &systemctl,
            b"#!/bin/sh\ncase $1 in is-active) exit 3;; daemon-reload) exit 0;; *) exit 1;; esac\n",
        )
        .expect("fake systemctl");
        fs::set_permissions(systemctl, fs::Permissions::from_mode(0o755)).expect("mode");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn generation(root: &Path, fill: char, version: &str) -> GenerationId {
    let digest = GenerationId::new(fill.to_string().repeat(64)).expect("digest");
    let directory = root.join("generations").join(digest.as_str());
    for sub in ["bin", "python", "frontend"] {
        fs::create_dir_all(directory.join(sub)).expect("layout");
    }
    let daemon = directory.join("bin/zerodeckd");
    fs::write(&daemon, b"#!/bin/sh\nexit 0\n").expect("daemon");
    fs::set_permissions(&daemon, fs::Permissions::from_mode(0o755)).expect("mode");
    fs::write(
        directory.join("release.json"),
        format!(r#"{{"schema":1,"version":"{version}","build_id":"build-{fill}"}}"#),
    )
    .expect("release");
    digest
}

fn write_state(root: &Path, state: &UpdateState) {
    let store = StateStore::new(root.join("state/update.json"));
    store.write(state).expect("state");
}

#[test]
fn switch_back_restores_the_managed_anchor_and_selection_offline() {
    let temp = Temp::new("managed");
    let anchor = generation(&temp.0, 'a', "0.1.6");
    let preview = generation(&temp.0, 'b', "0.1.7");
    fs::write(temp.0.join("current"), preview.as_str()).expect("current");
    let mut state = UpdateState::new();
    state.set_confirmed(
        preview.clone(),
        Selection::Pinned(zerodeck_updater::ReleaseIdentity::new(
            semver::Version::parse("0.1.7").expect("version"),
            "build-b".to_owned(),
        )),
        1,
    );
    state.preview = Some(PreviewSession {
        schema: zerodeck_updater::PREVIEW_SESSION_SCHEMA,
        pr: 7,
        tested_sha: "c".repeat(40),
        scope: PreviewScope::Managed,
        version: "0.1.7".to_owned(),
        build_id: "build-b".to_owned(),
        digest: preview,
        assets: None,
        anchor: Some(ConfirmedGeneration {
            generation: anchor.clone(),
            selection: Selection::Follow(zerodeck_updater::Channel::Beta),
            data_schema: 1,
        }),
        anchor_host: None,
        anchor_host_backup: None,
        previous_preview: None,
        entered_at: 1,
        expires: u64::MAX,
    });
    write_state(&temp.0, &state);

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env("ZERODECK_SYSTEMCTL", temp.0.join("systemctl"))
        .env("ZERODECK_READY_URL", "http://127.0.0.1:9")
        .args(["--root", temp.0.to_str().expect("root"), "switch", "back"])
        .output()
        .expect("switch back");
    assert!(
        output.status.success(),
        "switch back failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state = StateStore::new(temp.0.join("state/update.json"))
        .read()
        .expect("state");
    assert!(state.preview.is_none());
    assert_eq!(state.confirmed_generation(), Some(&anchor));
    assert_eq!(
        state.confirmed.as_ref().expect("confirmed").selection,
        Selection::Follow(zerodeck_updater::Channel::Beta)
    );
    assert_eq!(
        fs::read_to_string(temp.0.join("current"))
            .expect("current")
            .trim(),
        anchor.as_str()
    );
}

#[test]
fn switch_stable_is_idempotent_without_network_when_already_selected() {
    let temp = Temp::new("switch-idempotent");
    let current = generation(&temp.0, 'd', "0.1.6");
    fs::write(temp.0.join("current"), current.as_str()).expect("current");
    let mut state = UpdateState::new();
    state.set_confirmed(
        current.clone(),
        Selection::Follow(zerodeck_updater::Channel::Stable),
        1,
    );
    write_state(&temp.0, &state);

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env("ZERODECK_SYSTEMCTL", temp.0.join("systemctl"))
        .env("ZERODECK_READY_URL", "http://127.0.0.1:9")
        .args(["--root", temp.0.to_str().expect("root"), "switch", "stable"])
        .env(
            "ZERODECK_UPDATE_METADATA_URL",
            "http://127.0.0.1:9/channels",
        )
        .env("ZERODECK_UPDATE_TARGETS_URL", "http://127.0.0.1:9/releases")
        .output()
        .expect("switch");
    assert!(
        output.status.success(),
        "idempotent switch failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state = StateStore::new(temp.0.join("state/update.json"))
        .read()
        .expect("state");
    assert_eq!(state.confirmed_generation(), Some(&current));
    assert_eq!(
        state.confirmed.as_ref().expect("confirmed").selection,
        Selection::Follow(zerodeck_updater::Channel::Stable)
    );
}

#[test]
fn switch_stable_keeps_the_selection_when_the_catalog_fails() {
    let temp = Temp::new("selection-rollback");
    let current = generation(&temp.0, 'c', "0.1.6");
    fs::write(temp.0.join("current"), current.as_str()).expect("current");
    let mut state = UpdateState::new();
    state.set_confirmed(
        current.clone(),
        Selection::Follow(zerodeck_updater::Channel::Beta),
        1,
    );
    write_state(&temp.0, &state);
    let keys = temp.0.join("trusted-root.json");
    fs::write(&keys, br#"{"schema":1,"keys":[]}"#).expect("keys");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env("ZERODECK_SYSTEMCTL", temp.0.join("systemctl"))
        .env("ZERODECK_READY_URL", "http://127.0.0.1:9")
        .args(["--root", temp.0.to_str().expect("root"), "switch", "stable"])
        .env(
            "ZERODECK_UPDATE_METADATA_URL",
            "http://127.0.0.1:9/channels",
        )
        .env("ZERODECK_UPDATE_TARGETS_URL", "http://127.0.0.1:9/releases")
        .env("ZERODECK_UPDATE_TRUSTED_ROOT", &keys)
        .output()
        .expect("switch");
    assert!(!output.status.success());
    let state = StateStore::new(temp.0.join("state/update.json"))
        .read()
        .expect("state");
    assert_eq!(state.confirmed_generation(), Some(&current));
    assert_eq!(
        state.confirmed.as_ref().expect("confirmed").selection,
        Selection::Follow(zerodeck_updater::Channel::Beta)
    );
}

#[test]
fn upgrade_refuses_a_pinned_selection() {
    let temp = Temp::new("pinned");
    let current = generation(&temp.0, 'f', "0.1.7");
    fs::write(temp.0.join("current"), current.as_str()).expect("current");
    let mut state = UpdateState::new();
    state.set_confirmed(
        current,
        Selection::Pinned(zerodeck_updater::ReleaseIdentity::new(
            semver::Version::parse("0.1.7").expect("version"),
            "build-f".to_owned(),
        )),
        1,
    );
    write_state(&temp.0, &state);

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env("ZERODECK_SYSTEMCTL", temp.0.join("systemctl"))
        .env("ZERODECK_READY_URL", "http://127.0.0.1:9")
        .args(["--root", temp.0.to_str().expect("root"), "upgrade"])
        .output()
        .expect("upgrade");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("pinned"));
}

#[test]
fn switch_back_restores_a_full_preview_anchor_host_files() {
    let temp = Temp::new("full");
    let anchor = generation(&temp.0, 'd', "0.1.6");
    let preview = generation(&temp.0, 'e', "0.1.7");
    fs::write(temp.0.join("current"), preview.as_str()).expect("current");
    let controller_root = temp.0.join("controller");
    fs::create_dir_all(controller_root.join("bin")).expect("controller");
    fs::write(
        controller_root.join("bin/zerodeckctl"),
        b"preview-controller",
    )
    .expect("preview");
    let backup = temp.0.join("previews/anchor-host");
    fs::create_dir_all(&backup).expect("backup");
    fs::write(backup.join("zerodeckctl"), b"anchor-controller").expect("anchor");
    let host = HostIdentity {
        version: semver::Version::parse("0.1.6").expect("version"),
        digest: anchor.clone(),
        units_digest: "f".repeat(64),
        min_controller: semver::Version::parse("0.1.6").expect("version"),
    };
    let mut state = UpdateState::new();
    state.set_confirmed(preview.clone(), Selection::Unknown, 1);
    state.preview = Some(PreviewSession {
        schema: zerodeck_updater::PREVIEW_SESSION_SCHEMA,
        pr: 8,
        tested_sha: "e".repeat(40),
        scope: PreviewScope::Full,
        version: "0.1.7".to_owned(),
        build_id: "build-e".to_owned(),
        digest: preview,
        assets: None,
        anchor: Some(ConfirmedGeneration::unknown(anchor.clone())),
        anchor_host: Some(host.clone()),
        anchor_host_backup: Some(backup),
        previous_preview: None,
        entered_at: 1,
        expires: u64::MAX,
    });
    write_state(&temp.0, &state);

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env("ZERODECK_SYSTEMCTL", temp.0.join("systemctl"))
        .env("ZERODECK_READY_URL", "http://127.0.0.1:9")
        .args(["--root", temp.0.to_str().expect("root"), "switch", "back"])
        .env("ZERODECK_CONTROLLER_ROOT", &controller_root)
        .env("ZERODECK_SYSTEMD_DIR", temp.0.join("units"))
        .env("ZERODECK_CONFIG_DIR", temp.0.join("config"))
        .output()
        .expect("switch back");
    assert!(
        output.status.success(),
        "switch back failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(controller_root.join("bin/zerodeckctl")).expect("controller"),
        b"anchor-controller"
    );
    let state = StateStore::new(temp.0.join("state/update.json"))
        .read()
        .expect("state");
    assert_eq!(state.host, Some(host));
    assert_eq!(state.confirmed_generation(), Some(&anchor));
}
