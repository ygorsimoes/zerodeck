use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::json;
use uuid::Uuid;
use zerodeck_protocol::update::UPDATE_STATUS_SCHEMA;
use zerodeck_protocol::{
    ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminCancelResult, AdminCheckResult,
    AdminOperation, AdminPhase, AdminPlan, CefClientStatus, CefFailure, CefMarkerState, CefStatus,
    CefStatusReply, InstalledIdentity, InstalledInfo, PlannedTarget, PluginHealthEntry,
    PluginLoadType, PluginState, PluginSummary, PreviewIdentity, PreviewScope, QamPhase, QamStatus,
    QamSurface, ReleaseTarget, SteamEnvironment, SteamOsRelease, SystemStatus, UpdateCheckFailure,
    UpdateCheckReport, UpdateNeverOutcome, UpdateOutcome, UpdateStatus, UpdateStatusNever,
    UpdateStatusReply, UpdateStatusUnreadable, UpdateUnreadableOutcome,
};

const PLAN_ID: &str = "7a2c9f15-3b62-4f1e-9f3a-45c2b6d8a1e4";
const OPERATION_ID: &str = "0b3a8e11-2c44-4f72-b0f8-62d8f8a9c111";

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/tests/fixtures/protocol")
}

fn pretty<T: serde::Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("serialize fixture");
    text.push('\n');
    text
}

fn update_available() -> UpdateStatus {
    UpdateStatus {
        schema: UPDATE_STATUS_SCHEMA,
        checked_at: 1_700_000_000,
        channel: "stable".to_owned(),
        outcome: UpdateOutcome::Available,
        available: Some(zerodeck_protocol::AvailableUpdate {
            version: "0.2.0".to_owned(),
            digest: "d".repeat(64),
            channel: "stable".to_owned(),
        }),
        valid_until: Some(1_700_086_400),
        failure: None,
    }
}

fn update_failed() -> UpdateStatus {
    UpdateStatus {
        schema: UPDATE_STATUS_SCHEMA,
        checked_at: 1_700_000_000,
        channel: "testing".to_owned(),
        outcome: UpdateOutcome::Failed,
        available: None,
        valid_until: None,
        failure: Some(UpdateCheckFailure::Unreachable),
    }
}

fn operation_succeeded() -> AdminOperation {
    AdminOperation {
        schema: ADMIN_SCHEMA,
        id: Uuid::parse_str(OPERATION_ID).expect("operation uuid"),
        plan_id: Uuid::parse_str(PLAN_ID).expect("plan uuid"),
        action: AdminAction::Upgrade {
            channel: Some("stable".to_owned()),
        },
        phase: AdminPhase::Succeeded,
        progress: Some(100),
        message: Some("activated".to_owned()),
        started_at: 1_700_000_020,
        finished_at: Some(1_700_000_045),
        error: None,
    }
}

fn plan_minimal() -> AdminPlan {
    AdminPlan {
        schema: ADMIN_SCHEMA,
        id: Uuid::parse_str(PLAN_ID).expect("plan uuid"),
        operation_id: Uuid::parse_str(OPERATION_ID).expect("operation uuid"),
        action: AdminAction::CheckUpdates { channel: None },
        from: None,
        target: None,
        source_generation: None,
        source_anchor: None,
        authorization: AdminAuthorization::CliOnly,
        created_at: 1_700_000_000,
        expires_at: 1_700_000_300,
        authorized_at: None,
        consumed: false,
    }
}

fn plan_full() -> AdminPlan {
    AdminPlan {
        schema: ADMIN_SCHEMA,
        id: Uuid::parse_str(PLAN_ID).expect("plan uuid"),
        operation_id: Uuid::parse_str(OPERATION_ID).expect("operation uuid"),
        action: AdminAction::Switch {
            target: ReleaseTarget::Preview {
                pr: 123,
                full: true,
            },
        },
        from: Some(InstalledIdentity {
            version: "0.1.7".to_owned(),
            build_id: "build-a".to_owned(),
            channel: Some("stable".to_owned()),
            digest: Some("a".repeat(64)),
        }),
        target: Some(PlannedTarget {
            version: "0.2.0-preview.1".to_owned(),
            channel: Some("stable".to_owned()),
            digest: Some("b".repeat(64)),
            host_digest: Some("c".repeat(64)),
            preview: Some(PreviewIdentity {
                pr: 123,
                commit: "e".repeat(40),
                scope: PreviewScope::Full,
            }),
        }),
        source_generation: Some("f".repeat(64)),
        source_anchor: Some("1".repeat(64)),
        authorization: AdminAuthorization::CliOnly,
        created_at: 1_700_000_000,
        expires_at: 1_700_000_300,
        authorized_at: Some(1_700_000_010),
        consumed: false,
    }
}

fn plan_u64_max() -> AdminPlan {
    AdminPlan {
        created_at: u64::MAX,
        expires_at: u64::MAX,
        authorized_at: Some(u64::MAX),
        ..plan_minimal()
    }
}

fn summary(name: &str, state: PluginState) -> PluginSummary {
    PluginSummary {
        name: name.to_owned(),
        version: Some("1.0.0".to_owned()),
        load_type: PluginLoadType::EsModuleV1,
        disabled: false,
        loadable: true,
        passive: false,
        state,
        failure_reason: None,
        revision: Some(format!("rev-{name}")),
    }
}

fn steam_environment() -> SteamEnvironment {
    SteamEnvironment {
        os: Some(SteamOsRelease {
            id: "steamos".to_owned(),
            version_id: Some("3.9.5".to_owned()),
            build_id: Some("20261023.100".to_owned()),
            variant_id: Some("steamdeck".to_owned()),
            release_type: None,
        }),
        client_channel: Some("stable".to_owned()),
        client_running: true,
        cef_marker: CefMarkerState::Present,
    }
}

fn cef_status_full() -> CefStatus {
    CefStatus {
        state: "active".to_owned(),
        reason: Some("waiting for qam mount".to_owned()),
        reason_code: Some("waiting_for_qam_mount".to_owned()),
        attempt: Some("attempt-1".to_owned()),
        context: Some("ctx-1".to_owned()),
        qam_ready: true,
        qam: QamStatus {
            surface: QamSurface::Native,
            phase: QamPhase::Ready,
            registered: true,
            mounted: true,
            visible: true,
            reason: Some("qam open".to_owned()),
        },
        consecutive_failures: 0,
        retry_in_ms: Some(1_500),
        client: CefClientStatus {
            runtime: "ready".to_owned(),
            strategy: Some("esm".to_owned()),
            reason: None,
        },
        last_failure: Some(CefFailure {
            code: "bootstrap_failed".to_owned(),
            reason: Some("React missing".to_owned()),
            count: 1,
            at: 1_700_000_000,
        }),
    }
}

fn cef_status_minimal() -> CefStatus {
    CefStatus {
        state: "waiting_for_steam".to_owned(),
        reason: None,
        reason_code: None,
        attempt: None,
        context: None,
        qam_ready: false,
        qam: QamStatus::default(),
        consecutive_failures: 0,
        retry_in_ms: None,
        client: CefClientStatus::default(),
        last_failure: None,
    }
}

#[allow(clippy::too_many_lines)]
fn expected_fixtures() -> BTreeMap<&'static str, String> {
    let mut fixtures = BTreeMap::new();

    fixtures.insert("admin_plan.json", pretty(&plan_full()));
    fixtures.insert("admin_plan_minimal.json", pretty(&plan_minimal()));
    fixtures.insert(
        "admin_plan_missing_options.json",
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "id": PLAN_ID,
                "operation_id": OPERATION_ID,
                "action": { "kind": "check_updates" },
                "authorization": "cli-only",
                "created_at": 1_700_000_000,
                "expires_at": 1_700_000_300,
                "consumed": false,
            }))
            .expect("serialize missing-options fixture")
        ),
    );
    fixtures.insert(
        "admin_action_check_updates_missing_channel.json",
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({ "kind": "check_updates" }))
                .expect("serialize action fixture")
        ),
    );
    fixtures.insert(
        "admin_action_switch_exact.json",
        pretty(&AdminAction::Switch {
            target: ReleaseTarget::ExactVersion {
                version: "v0.1.8".to_owned(),
            },
        }),
    );
    fixtures.insert("admin_plan_u64_max.json", pretty(&plan_u64_max()));
    fixtures.insert(
        "admin_operation.json",
        pretty(&AdminOperation {
            schema: ADMIN_SCHEMA,
            id: Uuid::parse_str(OPERATION_ID).expect("operation uuid"),
            plan_id: Uuid::parse_str(PLAN_ID).expect("plan uuid"),
            action: AdminAction::Upgrade {
                channel: Some("stable".to_owned()),
            },
            phase: AdminPhase::Downloading,
            progress: Some(42),
            message: Some("downloading archive".to_owned()),
            started_at: 1_700_000_000,
            finished_at: None,
            error: None,
        }),
    );
    fixtures.insert(
        "admin_check_result.json",
        pretty(&AdminCheckResult {
            update: update_available(),
            operation: Some(operation_succeeded()),
        }),
    );
    fixtures.insert(
        "system_status.json",
        pretty(&SystemStatus {
            schema: ADMIN_SCHEMA,
            installed: Some(InstalledIdentity {
                version: "0.1.7".to_owned(),
                build_id: "build-a".to_owned(),
                channel: Some("stable".to_owned()),
                digest: Some("a".repeat(64)),
            }),
            selected_channel: Some("stable".to_owned()),
            available: Some(PlannedTarget {
                version: "0.2.0".to_owned(),
                channel: Some("stable".to_owned()),
                digest: Some("b".repeat(64)),
                host_digest: None,
                preview: None,
            }),
            rollback_available: true,
            pinned: false,
            preview: Some(PreviewIdentity {
                pr: 123,
                commit: "e".repeat(40),
                scope: PreviewScope::Managed,
            }),
            operation: Some(operation_succeeded()),
            pending_plan: Some(plan_full()),
            qam: QamStatus {
                surface: QamSurface::Native,
                phase: QamPhase::Ready,
                registered: true,
                mounted: true,
                visible: true,
                reason: Some("qam open".to_owned()),
            },
            admin_authorization: AdminAuthorization::Polkit,
            capabilities: vec!["qam-status-v2".to_owned(), "qam-admin-v1".to_owned()],
        }),
    );
    fixtures.insert(
        "system_status_null_options.json",
        pretty(&SystemStatus {
            schema: ADMIN_SCHEMA,
            installed: None,
            selected_channel: None,
            available: None,
            rollback_available: false,
            pinned: false,
            preview: None,
            operation: None,
            pending_plan: None,
            qam: QamStatus::default(),
            admin_authorization: AdminAuthorization::Unavailable,
            capabilities: Vec::new(),
        }),
    );
    fixtures.insert("update_status_available.json", pretty(&update_available()));
    fixtures.insert("update_status_failed.json", pretty(&update_failed()));
    fixtures.insert(
        "update_status_reply.json",
        pretty(&UpdateStatusReply {
            installed: InstalledInfo {
                version: "1.2.3".to_owned(),
                build_id: "build-1".to_owned(),
                safe_mode: true,
                python_host_ready: true,
            },
            update: UpdateCheckReport::Checked(update_available()),
        }),
    );
    fixtures.insert(
        "update_status_reply_never.json",
        pretty(&UpdateStatusReply {
            installed: InstalledInfo {
                version: "1.2.3".to_owned(),
                build_id: "build-1".to_owned(),
                safe_mode: false,
                python_host_ready: false,
            },
            update: UpdateCheckReport::Never(UpdateStatusNever {
                outcome: UpdateNeverOutcome::Never,
            }),
        }),
    );
    fixtures.insert(
        "update_status_reply_unreadable.json",
        pretty(&UpdateStatusReply {
            installed: InstalledInfo {
                version: "1.2.3".to_owned(),
                build_id: "build-1".to_owned(),
                safe_mode: false,
                python_host_ready: false,
            },
            update: UpdateCheckReport::Unreadable(UpdateStatusUnreadable {
                outcome: UpdateUnreadableOutcome::Unreadable,
            }),
        }),
    );
    fixtures.insert(
        "plugin_summary_running.json",
        pretty(&PluginSummary {
            name: "Demo".to_owned(),
            version: Some("1.2.3".to_owned()),
            load_type: PluginLoadType::EsModuleV1,
            disabled: false,
            loadable: true,
            passive: false,
            state: PluginState::Running,
            failure_reason: None,
            revision: Some("rev-1".to_owned()),
        }),
    );
    fixtures.insert(
        "plugin_summary_static.json",
        pretty(&PluginSummary {
            name: "StaticDemo".to_owned(),
            version: None,
            load_type: PluginLoadType::LegacyEvalIife,
            disabled: false,
            loadable: true,
            passive: false,
            state: PluginState::Stopped,
            failure_reason: None,
            revision: None,
        }),
    );
    fixtures.insert(
        "plugin_summaries_all_states.json",
        pretty(&vec![
            summary("StoppedPlugin", PluginState::Stopped),
            summary("StartingPlugin", PluginState::Starting),
            summary("RunningPlugin", PluginState::Running),
            summary("BackingOffPlugin", PluginState::BackingOff),
            summary("FailedPlugin", PluginState::Failed),
            summary("StoppingPlugin", PluginState::Stopping),
        ]),
    );
    fixtures.insert(
        "plugin_health_entries.json",
        pretty(&vec![
            PluginHealthEntry {
                name: "RunningPlugin".to_owned(),
                state: PluginState::Running,
                pid: Some(4_321),
                rss_bytes: Some(1_048_576),
                cpu_seconds: Some(1.5),
            },
            PluginHealthEntry {
                name: "StoppedPlugin".to_owned(),
                state: PluginState::Stopped,
                pid: None,
                rss_bytes: None,
                cpu_seconds: None,
            },
        ]),
    );
    fixtures.insert(
        "cef_status.json",
        pretty(&CefStatusReply {
            status: cef_status_full(),
            environment: Some(steam_environment()),
        }),
    );
    fixtures.insert(
        "cef_status_minimal.json",
        pretty(&CefStatusReply {
            status: cef_status_minimal(),
            environment: None,
        }),
    );
    fixtures.insert(
        "cancel_result.json",
        pretty(&AdminCancelResult { cancelled: true }),
    );
    fixtures
}

#[test]
fn fixture_files_match_rust_serialization() {
    let expected = expected_fixtures();
    let dir = fixture_dir();
    let update = std::env::var_os("ZERODECK_UPDATE_PROTOCOL_FIXTURES").is_some();
    if update {
        std::fs::create_dir_all(&dir).expect("create fixture directory");
        for (name, content) in &expected {
            let path = dir.join(name);
            if std::fs::read_to_string(&path).ok().as_deref() != Some(content.as_str()) {
                std::fs::write(&path, content).expect("write fixture");
            }
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default()
                    .to_owned();
                if !expected.contains_key(name.as_str()) {
                    std::fs::remove_file(path).expect("remove stale fixture");
                }
            }
        }
        return;
    }
    for (name, content) in &expected {
        let path = dir.join(name);
        let actual = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "missing fixture {name}: {error}; regenerate with \
                 `ZERODECK_UPDATE_PROTOCOL_FIXTURES=1 cargo test -p zerodeck-protocol --test wire_dto --locked`"
            )
        });
        assert_eq!(
            &actual, content,
            "fixture {name} is stale; regenerate with \
             `ZERODECK_UPDATE_PROTOCOL_FIXTURES=1 cargo test -p zerodeck-protocol --test wire_dto --locked`"
        );
    }
}

#[test]
fn admin_plan_roundtrips_full_minimal_and_missing_options() {
    let full = plan_full();
    let encoded = serde_json::to_string(&full).expect("serialize full plan");
    let decoded: AdminPlan = serde_json::from_str(&encoded).expect("deserialize full plan");
    assert_eq!(decoded, full);

    let minimal = plan_minimal();
    let minimal_json = serde_json::to_string(&minimal).expect("serialize minimal plan");
    let decoded: AdminPlan = serde_json::from_str(&minimal_json).expect("deserialize minimal");
    assert_eq!(decoded, minimal);

    let expected = expected_fixtures();
    let missing: AdminPlan =
        serde_json::from_str(expected["admin_plan_missing_options.json"].as_str())
            .expect("deserialize missing options");
    assert_eq!(missing, minimal);
    let nulls: AdminPlan = serde_json::from_str(expected["admin_plan_minimal.json"].as_str())
        .expect("deserialize null options");
    assert_eq!(nulls, minimal);
}

#[test]
fn admin_action_accepts_missing_channel_without_wire_change_to_known_shape() {
    let expected = expected_fixtures();
    let action: AdminAction =
        serde_json::from_str(expected["admin_action_check_updates_missing_channel.json"].as_str())
            .expect("missing channel defaults to none");
    assert_eq!(action, AdminAction::CheckUpdates { channel: None });
    assert_eq!(
        serde_json::to_value(&action).expect("serialize action"),
        json!({ "kind": "check_updates", "channel": null })
    );

    let exact: AdminAction =
        serde_json::from_str(expected["admin_action_switch_exact.json"].as_str())
            .expect("exact version action");
    assert_eq!(
        exact,
        AdminAction::Switch {
            target: ReleaseTarget::ExactVersion {
                version: "v0.1.8".to_owned()
            }
        }
    );
}

#[test]
fn admin_plan_u64_limits_roundtrip_as_json_numbers() {
    let expected = expected_fixtures();
    let raw = &expected["admin_plan_u64_max.json"];
    assert!(
        raw.contains("18446744073709551615"),
        "u64::MAX must stay exact"
    );
    let plan: AdminPlan = serde_json::from_str(raw).expect("deserialize u64::MAX plan");
    assert_eq!(plan.created_at, u64::MAX);
    assert_eq!(plan.expires_at, u64::MAX);
    assert_eq!(plan.authorized_at, Some(u64::MAX));
    assert_eq!(
        serde_json::to_value(&plan).expect("serialize"),
        json!({
            "schema": ADMIN_SCHEMA,
            "id": PLAN_ID,
            "operation_id": OPERATION_ID,
            "action": { "kind": "check_updates", "channel": null },
            "from": null,
            "target": null,
            "source_generation": null,
            "source_anchor": null,
            "authorization": "cli-only",
            "created_at": u64::MAX,
            "expires_at": u64::MAX,
            "authorized_at": u64::MAX,
            "consumed": false,
        })
    );
}

#[test]
fn plugin_states_serialize_the_existing_wire_strings_and_reject_unknown() {
    for (state, wire) in [
        (PluginState::Stopped, "Stopped"),
        (PluginState::Starting, "Starting"),
        (PluginState::Running, "Running"),
        (PluginState::BackingOff, "BackingOff"),
        (PluginState::Failed, "Failed"),
        (PluginState::Stopping, "Stopping"),
    ] {
        assert_eq!(
            serde_json::to_value(state).expect("serialize state"),
            json!(wire)
        );
        assert_eq!(
            serde_json::from_value::<PluginState>(json!(wire)).expect("deserialize state"),
            state
        );
    }
    assert!(serde_json::from_value::<PluginState>(json!("Mystery")).is_err());
}

#[test]
fn static_plugin_summary_defaults_to_stopped_not_running() {
    let legacy_static =
        r#"{"name":"Legacy","version":null,"load_type":0,"disabled":false,"revision":null}"#;
    let summary: PluginSummary = serde_json::from_str(legacy_static).expect("static summary");
    assert_eq!(summary.state, PluginState::Stopped);
    assert!(!summary.passive);
    assert_eq!(summary.failure_reason, None);
    let encoded = serde_json::to_value(&summary).expect("serialize static summary");
    assert_eq!(encoded["state"], json!("Stopped"));
    assert_eq!(encoded["passive"], json!(false));
    assert!(encoded.get("failure_reason").is_some());
    assert!(encoded.get("version").is_some());
    assert!(encoded.get("revision").is_some());

    let expected = expected_fixtures();
    let fixture: PluginSummary =
        serde_json::from_str(expected["plugin_summary_static.json"].as_str())
            .expect("static fixture");
    assert_eq!(fixture.state, PluginState::Stopped);
}

#[test]
fn health_entries_roundtrip_null_metrics_and_reject_unknown_state() {
    let expected = expected_fixtures();
    let entries: Vec<PluginHealthEntry> =
        serde_json::from_str(expected["plugin_health_entries.json"].as_str())
            .expect("health entries");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].state, PluginState::Running);
    assert_eq!(entries[0].pid, Some(4_321));
    assert_eq!(entries[0].rss_bytes, Some(1_048_576));
    assert_eq!(entries[0].cpu_seconds, Some(1.5));
    assert_eq!(entries[1].state, PluginState::Stopped);
    assert_eq!(entries[1].pid, None);
    assert_eq!(entries[1].rss_bytes, None);
    assert_eq!(entries[1].cpu_seconds, None);

    let raw = serde_json::to_value(&entries[1]).expect("serialize health entry");
    assert_eq!(raw["pid"], json!(null));
    assert_eq!(raw["rss_bytes"], json!(null));
    assert_eq!(raw["cpu_seconds"], json!(null));

    let unknown = json!({
        "name": "Broken",
        "state": "Mystery",
        "pid": null,
        "rss_bytes": null,
        "cpu_seconds": null
    });
    assert!(serde_json::from_value::<PluginHealthEntry>(unknown).is_err());
}

#[test]
fn update_status_reports_preserve_panel_only_never_and_unreadable_shapes() {
    let expected = expected_fixtures();
    let never: UpdateStatusReply =
        serde_json::from_str(expected["update_status_reply_never.json"].as_str())
            .expect("never reply");
    assert_eq!(
        serde_json::to_value(&never.update).expect("serialize never"),
        json!({ "outcome": "never" })
    );
    let unreadable: UpdateStatusReply =
        serde_json::from_str(expected["update_status_reply_unreadable.json"].as_str())
            .expect("unreadable reply");
    assert_eq!(
        serde_json::to_value(&unreadable.update).expect("serialize unreadable"),
        json!({ "outcome": "unreadable" })
    );
    let reply: UpdateStatusReply =
        serde_json::from_str(expected["update_status_reply.json"].as_str()).expect("checked reply");
    assert!(
        matches!(reply.update, UpdateCheckReport::Checked(ref status) if status.outcome == UpdateOutcome::Available)
    );
    assert!(reply.installed.safe_mode);
    assert!(reply.installed.python_host_ready);
}

#[test]
fn cef_status_reply_maps_status_and_optional_environment() {
    let expected = expected_fixtures();
    let full: CefStatusReply =
        serde_json::from_str(expected["cef_status.json"].as_str()).expect("full cef status");
    assert_eq!(full.status, cef_status_full());
    assert_eq!(full.environment, Some(steam_environment()));

    let minimal: CefStatusReply =
        serde_json::from_str(expected["cef_status_minimal.json"].as_str())
            .expect("minimal cef status");
    assert_eq!(minimal.status, cef_status_minimal());
    assert_eq!(minimal.environment, None);
    let raw = serde_json::to_value(&minimal).expect("serialize minimal cef status");
    assert!(raw.get("environment").is_none());
    assert_eq!(raw["qam"]["surface"], json!("none"));
    assert_eq!(raw["client"]["runtime"], json!("unknown"));
}
