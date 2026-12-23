use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use zerodeck_updater::public_status::{
    PUBLIC_STATUS_SCHEMA, PublicStatus, root_public_path, write_status,
};
use zerodeck_updater::{GenerationId, QamMode, QamModeStore, UpdateState};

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
        confirmed: Some(zerodeck_updater::ConfirmedGeneration::unknown(
            generation.clone(),
        )),
        ..UpdateState::new()
    };
    let status = PublicStatus {
        schema: PUBLIC_STATUS_SCHEMA,
        controller_version: "0.1.3".to_owned(),
        current: Some(generation.clone()),
        last_confirmed: Some(generation.clone()),
        rollback: None,
        installed_version: None,
        installed_build_id: None,
        installed_digest: None,
        selected_channel: None,
        pinned: false,
        pending: None,
        preview: None,
        update: None,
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
    assert_eq!(document["current"], generation.to_string());
    assert_eq!(document["controller_version"], "0.1.3");
}

#[test]
fn status_uses_the_public_snapshot_when_private_state_is_absent() {
    let root = TempRoot::new("absent");
    let generation = GenerationId::new("b".repeat(64)).expect("generation");
    let status = PublicStatus {
        schema: PUBLIC_STATUS_SCHEMA,
        controller_version: "0.1.3".to_owned(),
        current: Some(generation.clone()),
        last_confirmed: Some(generation.clone()),
        rollback: None,
        installed_version: None,
        installed_build_id: None,
        installed_digest: None,
        selected_channel: None,
        pinned: false,
        pending: None,
        preview: None,
        update: None,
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
    assert_eq!(document["current"], generation.to_string());
}

#[test]
fn the_shipped_0700_state_layout_still_allows_public_status() {
    let root = TempRoot::new("layout");
    let state_dir = root.0.join("state");
    fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o700)).expect("state mode");
    let generation = GenerationId::new("c".repeat(64)).expect("generation");
    let status = PublicStatus {
        schema: PUBLIC_STATUS_SCHEMA,
        controller_version: "0.1.3".to_owned(),
        current: Some(generation.clone()),
        last_confirmed: Some(generation.clone()),
        rollback: None,
        installed_version: None,
        installed_build_id: None,
        installed_digest: None,
        selected_channel: None,
        pinned: false,
        pending: None,
        preview: None,
        update: None,
        quarantined: 0,
        updated_at: 1,
    };
    write_status(&status, &root_public_path(&root.0)).expect("public snapshot");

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
    assert_eq!(document["current"], generation.to_string());
}

#[test]
fn check_only_while_a_preview_is_active_does_not_load_or_write_channel_state() {
    let root = TempRoot::new("preview-check");
    let digest = GenerationId::new("d".repeat(64)).expect("generation");
    let mut state = UpdateState::new();
    state.preview = Some(zerodeck_updater::PreviewSession {
        schema: zerodeck_updater::PREVIEW_SESSION_SCHEMA,
        pr: 9,
        tested_sha: "e".repeat(40),
        scope: zerodeck_updater::PreviewScope::Managed,
        version: "0.1.4".to_owned(),
        build_id: "build".to_owned(),
        digest: digest.clone(),
        assets: None,
        anchor: None,
        anchor_host: None,
        anchor_host_backup: None,
        previous_preview: None,
        entered_at: 1,
        expires: u64::MAX,
    });
    let store = zerodeck_updater::StateStore::new(root.0.join("state/update.json"));
    store.write(&state).expect("state");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .args([
            "--root",
            root.0.to_str().expect("path"),
            "update",
            "--check-only",
        ])
        .output()
        .expect("run update");
    assert!(
        output.status.success(),
        "update failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("preview"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        !root.0.join("state/catalog.json").exists(),
        "a timer check must not load or persist channel metadata during a preview"
    );
    assert!(
        !root.0.join("state/trust.json").exists(),
        "a timer check must not move the trusted sequence floor during a preview"
    );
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

#[test]
fn logs_redact_tokens_and_cdp_endpoints_from_the_journal() {
    let root = TempRoot::new("logs");
    let bin = root.0.join("bin");
    fs::create_dir_all(&bin).expect("bin");
    let journalctl = bin.join("journalctl");
    fs::write(
        &journalctl,
        "#!/bin/sh\nprintf '%s\\n' 'zerodeckd: GET /cef/status?auth=deadbeef X-Decky-Auth: abc123 token=supersecret http://127.0.0.1:8080/json'\n",
    )
    .expect("journalctl");
    fs::set_permissions(&journalctl, fs::Permissions::from_mode(0o755)).expect("mode");

    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .args([
            "--root",
            root.0.to_str().expect("path"),
            "logs",
            "--lines",
            "10",
        ])
        .env("PATH", path)
        .output()
        .expect("run logs");
    assert!(
        output.status.success(),
        "logs failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for secret in ["deadbeef", "abc123", "supersecret"] {
        assert!(!stdout.contains(secret), "leaked {secret}: {stdout}");
    }
    assert!(!stdout.contains("127.0.0.1:8080"), "leaked CDP: {stdout}");
    assert!(
        stdout.contains("/cef/status"),
        "dropped the diagnostic: {stdout}"
    );
}

#[test]
fn logs_queries_daemon_apply_and_recovery_units() {
    let root = TempRoot::new("logs-units");
    let bin = root.0.join("bin");
    fs::create_dir_all(&bin).expect("bin");
    let args_log = root.0.join("journalctl-args.txt");
    let journalctl = bin.join("journalctl");
    fs::write(
        &journalctl,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" > \"{}\"\n",
            args_log.display()
        ),
    )
    .expect("journalctl");
    fs::set_permissions(&journalctl, fs::Permissions::from_mode(0o755)).expect("mode");

    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .args([
            "--root",
            root.0.to_str().expect("path"),
            "logs",
            "--lines",
            "5",
        ])
        .env("PATH", path)
        .output()
        .expect("run logs");
    assert!(
        output.status.success(),
        "logs failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let recorded = fs::read_to_string(&args_log).expect("read journalctl args");
    for unit in [
        "zerodeck.service",
        "zerodeck-apply.service",
        "zerodeck-admin.service",
        "zerodeck-recovery.service",
    ] {
        assert!(
            recorded.contains(&format!("--unit {unit}")),
            "missing unit `{unit}` in `{recorded}`"
        );
    }
}

#[test]
fn qam_status_reports_a_confirmed_daemon_state_without_pending() {
    let root = TempRoot::new("qam-status");
    let store = QamModeStore::for_root(&root.0);
    store.write(QamMode::Auto).expect("write qam mode");
    let runtime = zerodeck_protocol::QamRuntimeStatus {
        schema: 1,
        pid: std::process::id(),
        daemon_instance: "daemon-1".to_owned(),
        updated_at: 1_700_000_000,
        mode: Some("auto".to_owned()),
        desired: "auto".to_owned(),
        pending: false,
        surface: "native".to_owned(),
        phase: "ready".to_owned(),
        state: "active".to_owned(),
    };
    fs::write(
        store.runtime_path(),
        serde_json::to_vec(&runtime).expect("runtime json"),
    )
    .expect("write runtime");

    let output = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env_remove("ZERODECK_QAM_NATIVE")
        .args([
            "--root",
            root.0.to_str().expect("path"),
            "qam",
            "status",
            "--json",
        ])
        .output()
        .expect("run qam status --json");
    assert!(
        output.status.success(),
        "qam status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("qam status json");
    assert_eq!(document["pending"], false, "{document}");
    assert_eq!(document["active"]["mode"], "auto", "{document}");
    assert_eq!(document["active"]["state"], "active", "{document}");
    assert_eq!(document["effective_surface"], "native", "{document}");

    let text = Command::new(env!("CARGO_BIN_EXE_zerodeckctl"))
        .env_remove("ZERODECK_QAM_NATIVE")
        .args(["--root", root.0.to_str().expect("path"), "qam", "status"])
        .output()
        .expect("run qam status");
    assert!(text.status.success());
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("application pending: no"), "{stdout}");
}
