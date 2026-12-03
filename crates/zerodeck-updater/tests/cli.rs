use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use zerodeck_updater::public_status::{
    PUBLIC_STATUS_SCHEMA, PublicStatus, root_public_path, write_status,
};
use zerodeck_updater::{GenerationId, UpdateState};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("zerodeck-cli-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("state")).expect("state dir");
        Self(path)
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn status_falls_back_to_the_public_snapshot_when_private_state_is_unreadable() {
    let root = TempRoot::new("public");
    let generation = GenerationId::new("a".repeat(64)).expect("generation");
    let state = UpdateState {
        last_confirmed: Some(generation.clone()),
        ..UpdateState::new()
    };
    let status = PublicStatus {
        schema: PUBLIC_STATUS_SCHEMA,
        controller_version: "0.1.3".to_owned(),
        active: Some(generation.clone()),
        last_confirmed: Some(generation.clone()),
        rollback: None,
        pending: None,
        preview: None,
        quarantined: 0,
        updated_at: 1,
    };
    write_status(&status, &root_public_path(&root.0)).expect("public snapshot");
    let private = root.0.join("state/update.json");
    fs::write(&private, serde_json::to_vec(&state).expect("json")).expect("private state");
    fs::set_permissions(&private, fs::Permissions::from_mode(0o000)).expect("private mode");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .args(["--root", root.0.to_str().expect("path"), "status", "--json"])
        .output()
        .expect("run status");
    assert!(
        output.status.success(),
        "status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).expect("status json");
    assert_eq!(document["active"], generation.to_string());
    assert_eq!(document["controller_version"], "0.1.3");
}

#[test]
fn status_uses_the_public_snapshot_when_private_state_is_absent() {
    let root = TempRoot::new("absent");
    let generation = GenerationId::new("b".repeat(64)).expect("generation");
    let status = PublicStatus {
        schema: PUBLIC_STATUS_SCHEMA,
        controller_version: "0.1.3".to_owned(),
        active: Some(generation.clone()),
        last_confirmed: Some(generation.clone()),
        rollback: None,
        pending: None,
        preview: None,
        quarantined: 0,
        updated_at: 1,
    };
    write_status(&status, &root_public_path(&root.0)).expect("public snapshot");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .args(["--root", root.0.to_str().expect("path"), "status", "--json"])
        .output()
        .expect("run status");
    assert!(output.status.success());
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).expect("status json");
    assert_eq!(document["active"], generation.to_string());
}

#[test]
fn status_reports_unavailable_without_leaking_private_state() {
    let root = TempRoot::new("missing");
    let private = root.0.join("state/update.json");
    fs::write(&private, b"{\"schema\":1}").expect("private state");
    fs::set_permissions(&private, fs::Permissions::from_mode(0o000)).expect("private mode");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .args(["--root", root.0.to_str().expect("path"), "status", "--json"])
        .output()
        .expect("run status");
    assert!(output.status.success());
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).expect("status json");
    assert_eq!(document["available"], false);
}
