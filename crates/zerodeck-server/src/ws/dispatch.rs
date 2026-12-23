//! Route table for WebSocket `CALL` messages.

use std::sync::Arc;

use serde::Serialize;
use serde_json::{Map, Value, json};
use zerodeck_cef::{CefConfirmation, CefError};
use zerodeck_core::{CoreError, PluginManager, PluginSummary as CorePluginSummary};
use zerodeck_plugin_host::PluginState as HostPluginState;
use zerodeck_protocol::{
    InstalledInfo, PluginHealthEntry, PluginState, PluginSummary, UpdateCheckReport,
    UpdateNeverOutcome, UpdateStatusNever, UpdateStatusReply, UpdateStatusUnreadable,
    UpdateUnreadableOutcome, WsCallPayload, WsServerMessage,
};

use crate::state::AppState;
use crate::state::PluginBackend;
use crate::ws::args::parse_filepicker_query;
use crate::ws::args::parse_get_settings_key;
use crate::ws::args::parse_install_request;
use crate::ws::args::parse_plugin_name_arg;
use crate::ws::args::parse_plugin_order_args;
use crate::ws::args::parse_set_setting_args;
use crate::ws::args::parse_uninstall_args;
use crate::ws::errors::core_error_to_ws;
use crate::ws::errors::ws_error;

/// Returns `true` only for routes whose execution is side-effect free.
///
/// `FULL_SYNC` may run one of these routes again when the daemon lost the recorded outcome.
/// Every other route, including arbitrary plugin methods, is conservatively treated as potentially
/// mutating and is never re-executed without a recorded outcome.
pub(crate) fn is_replay_safe(route: &str) -> bool {
    matches!(
        route,
        "utilities/ping"
            | "utilities/filepicker"
            | "loader/get_plugins"
            | "loader/get_settings"
            | "zerodeck/health"
            | "zerodeck/update_status"
            | "zerodeck/system/status"
            | "zerodeck/system/operation"
    )
}

pub(crate) async fn dispatch_call(state: AppState, call: WsCallPayload) -> WsServerMessage {
    match call.route.as_str() {
        "utilities/ping" => WsServerMessage::Reply {
            id: call.id,
            result: json!("pong"),
        },
        "utilities/filepicker" => dispatch_filepicker(&state, &call).await,
        "loader/get_plugins" => WsServerMessage::Reply {
            id: call.id,
            result: get_plugins_result(&state, &call),
        },
        "loader/call_plugin_method" => dispatch_plugin_rpc(&state, &call, false).await,
        "loader/call_legacy_plugin_method" => dispatch_plugin_rpc(&state, &call, true).await,
        "loader/reload_plugin" => dispatch_reload_plugin(&state, &call).await,
        "loader/install_plugin" | "utilities/install_plugin" => {
            dispatch_install_plugin(&state, &call).await
        }
        "loader/uninstall_plugin" => dispatch_uninstall_plugin(&state, &call).await,
        "loader/enable_plugin" => dispatch_enable_plugin(&state, &call).await,
        "loader/disable_plugin" => dispatch_disable_plugin(&state, &call).await,
        "loader/set_plugin_order" => dispatch_set_plugin_order(&state, &call).await,
        "loader/get_settings" => dispatch_get_settings(&state, &call),
        "loader/set_setting" => dispatch_set_setting(&state, &call).await,
        "zerodeck/health" => dispatch_health(&state, &call),
        "zerodeck/update_status" => dispatch_update_status(&state, &call).await,
        "zerodeck/system/status"
        | "zerodeck/system/check"
        | "zerodeck/system/plan"
        | "zerodeck/system/authorize"
        | "zerodeck/system/apply"
        | "zerodeck/system/operation"
        | "zerodeck/system/cancel" => crate::ws::admin::dispatch_admin(&state, &call).await,
        "zerodeck/cef/confirm" => dispatch_cef_confirm(&state, &call),
        "zerodeck/cef/heartbeat" => dispatch_cef_heartbeat(&state, &call),
        other => ws_error(
            call.id,
            "RouteNotFoundError",
            format!("Route {other} does not exist."),
            None,
        ),
    }
}

const fn wire_plugin_state(state: HostPluginState) -> PluginState {
    match state {
        HostPluginState::Stopped => PluginState::Stopped,
        HostPluginState::Starting => PluginState::Starting,
        HostPluginState::Running => PluginState::Running,
        HostPluginState::BackingOff => PluginState::BackingOff,
        HostPluginState::Failed => PluginState::Failed,
        HostPluginState::Stopping => PluginState::Stopping,
    }
}

pub(crate) fn plugin_summary_dto(plugin: &CorePluginSummary) -> PluginSummary {
    PluginSummary {
        name: plugin.name.clone(),
        version: plugin.version.clone(),
        load_type: plugin.load_type,
        disabled: plugin.disabled,
        loadable: plugin.loadable,
        passive: plugin.passive,
        state: wire_plugin_state(plugin.state),
        failure_reason: plugin.failure_reason.clone(),
        revision: plugin.revision.clone(),
    }
}

pub(crate) fn static_plugin_summary(
    plugin: &zerodeck_core::DiscoveredPlugin,
    safe_mode: bool,
) -> PluginSummary {
    PluginSummary {
        name: plugin.manifest.name.clone(),
        version: plugin
            .package
            .as_ref()
            .and_then(|package| package.version.clone()),
        load_type: plugin.load_type,
        disabled: false,
        loadable: !safe_mode,
        passive: plugin.passive,
        // Static mode has no live supervisor: the plugin is not running.
        state: PluginState::Stopped,
        failure_reason: None,
        revision: plugin.revision.clone(),
    }
}

pub(crate) fn serialize_plugin_summaries(plugins: &[CorePluginSummary]) -> Value {
    let summaries: Vec<PluginSummary> = plugins.iter().map(plugin_summary_dto).collect();
    serde_json::to_value(summaries).unwrap_or_else(|_| Value::Array(Vec::new()))
}

pub(crate) fn plugins_changed_event(
    revision: u64,
    summaries: &[CorePluginSummary],
) -> WsServerMessage {
    WsServerMessage::Event {
        event: "loader/plugins_changed".to_owned(),
        args: vec![
            serialize_plugin_summaries(summaries),
            json!({ "revision": revision }),
        ],
    }
}

pub(crate) fn plugins_changed_event_from_snapshot(
    revision: u64,
    plugins: &[PluginSummary],
    resync: bool,
    skipped: u64,
) -> WsServerMessage {
    let mut meta = serde_json::Map::new();
    meta.insert("revision".to_owned(), json!(revision));
    if resync {
        meta.insert("resync".to_owned(), json!(true));
        meta.insert("skipped".to_owned(), json!(skipped));
    }
    WsServerMessage::Event {
        event: "loader/plugins_changed".to_owned(),
        args: vec![
            serde_json::to_value(plugins).unwrap_or_else(|_| Value::Array(Vec::new())),
            Value::Object(meta),
        ],
    }
}

/// Returns the inventory reply for `loader/get_plugins`.
///
/// The default shape stays the legacy `PluginSummary[]` array for compatibility. Passing
/// `{ "include_revision": true }` returns `{ "revision": u64, "plugins": PluginSummary[] }` so a
/// client refresh can order its result against revisioned events and drop a snapshot that is older
/// than an event already applied.
fn get_plugins_result(state: &AppState, call: &WsCallPayload) -> Value {
    let include_revision = call
        .args
        .first()
        .and_then(Value::as_object)
        .and_then(|options| options.get("include_revision"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !include_revision {
        return serialize_plugins_list(state);
    }
    let (revision, plugins) = state.inventory_snapshot();
    json!({ "revision": revision, "plugins": plugins })
}

fn serialize_plugins_list(state: &AppState) -> Value {
    match state.backend() {
        PluginBackend::Static(plugins) => {
            let safe_mode = state.config().safe_mode;
            let summaries: Vec<PluginSummary> = plugins
                .iter()
                .map(|plugin| static_plugin_summary(plugin, safe_mode))
                .collect();
            serde_json::to_value(summaries).unwrap_or_else(|_| Value::Array(Vec::new()))
        }
        PluginBackend::Live(manager) => serialize_plugin_summaries(&manager.list_plugins()),
    }
}

fn require_manager(state: &AppState, id: u64) -> Result<&Arc<PluginManager>, WsServerMessage> {
    match state.backend() {
        PluginBackend::Live(manager) => Ok(manager),
        PluginBackend::Static(_) => Err(ws_error(
            id,
            "BackendError",
            "plugin manager is not initialized",
            None,
        )),
    }
}

async fn dispatch_plugin_rpc(
    state: &AppState,
    call: &WsCallPayload,
    legacy: bool,
) -> WsServerMessage {
    let Some(plugin_name) = call.args.first().and_then(Value::as_str) else {
        return ws_error(call.id, "ValueError", "missing plugin_name argument", None);
    };
    let Some(method_name) = call.args.get(1).and_then(Value::as_str) else {
        return ws_error(call.id, "ValueError", "missing method_name argument", None);
    };
    if plugin_name.is_empty() || method_name.is_empty() || method_name.starts_with('_') {
        return ws_error(
            call.id,
            "PermissionError",
            format!("cannot call private or empty plugin method `{method_name}`"),
            None,
        );
    }

    let payload_args = if legacy {
        match call.args.get(2) {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(Value::Object(obj)) => Value::Object(obj.clone()),
            Some(_) => {
                return ws_error(
                    call.id,
                    "ValueError",
                    "legacy plugin call kwargs must be a JSON object",
                    None,
                );
            }
        }
    } else {
        Value::Array(call.args.iter().skip(2).cloned().collect())
    };

    let PluginBackend::Live(manager) = state.backend() else {
        return ws_error(
            call.id,
            "PluginNotFoundError",
            format!("plugin `{plugin_name}` is not loaded"),
            None,
        );
    };

    // Plugin results are already JSON; hand them over without re-serializing a copy.
    match manager
        .call_plugin_method(plugin_name, method_name, payload_args, legacy)
        .await
    {
        Ok(result) => WsServerMessage::Reply {
            id: call.id,
            result,
        },
        Err(err) => core_error_to_ws(call.id, err),
    }
}

async fn dispatch_reload_plugin(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let plugin_name = match parse_plugin_name_arg(&call.args) {
        Ok(name) => name,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    let PluginBackend::Live(manager) = state.backend() else {
        return ws_error(
            call.id,
            "PluginNotFoundError",
            format!("plugin `{plugin_name}` is not loaded"),
            None,
        );
    };
    reply_done(call.id, manager.reload_plugin(&plugin_name).await)
}

async fn dispatch_filepicker(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let query = match parse_filepicker_query(&call.args) {
        Ok(q) => q,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply(call.id, manager.list_files(query).await)
}

async fn dispatch_install_plugin(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let req = match parse_install_request(&call.args) {
        Ok(r) => r,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply(call.id, manager.install_plugin(req).await)
}

async fn dispatch_uninstall_plugin(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let (plugin_name, purge_data) = match parse_uninstall_args(&call.args) {
        Ok(v) => v,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply_done(
        call.id,
        manager.uninstall_plugin(&plugin_name, purge_data).await,
    )
}

async fn dispatch_enable_plugin(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let plugin_name = match parse_plugin_name_arg(&call.args) {
        Ok(n) => n,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply_done(call.id, manager.enable_plugin(&plugin_name).await)
}

async fn dispatch_disable_plugin(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let plugin_name = match parse_plugin_name_arg(&call.args) {
        Ok(n) => n,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply_done(call.id, manager.disable_plugin(&plugin_name).await)
}

async fn dispatch_set_plugin_order(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let order = match parse_plugin_order_args(&call.args) {
        Ok(o) => o,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply_done(call.id, manager.set_plugin_order(order).await)
}

/// Reports each plugin's state plus its worker's RSS and cumulative CPU time when the platform
/// exposes them. This is a read-only route, safe to replay.
fn dispatch_health(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(manager) => manager,
        Err(error) => return error,
    };
    let resources: std::collections::HashMap<_, _> =
        manager.worker_resources().into_iter().collect();
    let entries: Vec<PluginHealthEntry> = manager
        .list_plugins()
        .into_iter()
        .map(|plugin| {
            let sample = resources.get(&plugin.name);
            PluginHealthEntry {
                name: plugin.name,
                state: wire_plugin_state(plugin.state),
                pid: sample.map(|sample| sample.pid),
                rss_bytes: sample.and_then(|sample| sample.rss_bytes),
                cpu_seconds: sample.and_then(|sample| sample.cpu_seconds),
            }
        })
        .collect();
    WsServerMessage::Reply {
        id: call.id,
        result: serde_json::to_value(entries).unwrap_or_else(|_| Value::Array(Vec::new())),
    }
}

/// Reports the installed identity plus the last signed update check the controller recorded.
///
/// The route is read-only: it never fetches a channel, stages or activates anything, and it never
/// returns a path. A missing snapshot is `never`; a malformed or unknown schema is `unreadable`, so
/// the panel cannot mistake it for "up to date".
async fn dispatch_update_status(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let config = state.config();
    let update = match crate::update_status::read_update_check_async(
        config.update_status_path.clone(),
    )
    .await
    {
        crate::UpdateCheckRead::Missing => UpdateCheckReport::Never(UpdateStatusNever {
            outcome: UpdateNeverOutcome::Never,
        }),
        crate::UpdateCheckRead::Unreadable => {
            UpdateCheckReport::Unreadable(UpdateStatusUnreadable {
                outcome: UpdateUnreadableOutcome::Unreadable,
            })
        }
        crate::UpdateCheckRead::Present(status) => UpdateCheckReport::Checked(status),
    };
    let reply = UpdateStatusReply {
        installed: InstalledInfo {
            version: config.version.clone(),
            build_id: config.build_id.clone(),
            safe_mode: config.safe_mode,
            python_host_ready: config.python_host_ready,
        },
        update,
    };
    WsServerMessage::Reply {
        id: call.id,
        result: serde_json::to_value(reply).unwrap_or(Value::Null),
    }
}

fn dispatch_cef_confirm(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let Some(supervisor) = state.cef_supervisor() else {
        return ws_error(
            call.id,
            "CefUnavailableError",
            "the CEF supervisor is not running",
            None,
        );
    };
    let Some(value) = call.args.first() else {
        return ws_error(call.id, "ValueError", "missing confirmation object", None);
    };
    let confirmation: CefConfirmation = match serde_json::from_value(value.clone()) {
        Ok(confirmation) => confirmation,
        Err(err) => {
            return ws_error(
                call.id,
                "ValueError",
                format!("invalid CEF confirmation: {err}"),
                None,
            );
        }
    };
    match supervisor.confirm(&confirmation) {
        Ok(()) => WsServerMessage::Reply {
            id: call.id,
            result: json!(true),
        },
        Err(CefError::StaleConfirmation) => ws_error(
            call.id,
            "StaleCefConfirmation",
            "confirmation does not match the current daemon instance, context and attempt",
            None,
        ),
        Err(err) => ws_error(call.id, "CefError", err.to_string(), None),
    }
}

fn dispatch_cef_heartbeat(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let Some(supervisor) = state.cef_supervisor() else {
        return ws_error(
            call.id,
            "CefUnavailableError",
            "the CEF supervisor is not running",
            None,
        );
    };
    let Some(value) = call.args.first() else {
        return ws_error(call.id, "ValueError", "missing heartbeat object", None);
    };
    let confirmation: CefConfirmation = match serde_json::from_value(value.clone()) {
        Ok(confirmation) => confirmation,
        Err(err) => {
            return ws_error(
                call.id,
                "ValueError",
                format!("invalid CEF heartbeat: {err}"),
                None,
            );
        }
    };
    match supervisor.heartbeat(&confirmation) {
        Ok(()) => WsServerMessage::Reply {
            id: call.id,
            result: json!(true),
        },
        Err(CefError::StaleConfirmation) => ws_error(
            call.id,
            "StaleCefConfirmation",
            "heartbeat does not match the current daemon instance, context and attempt",
            None,
        ),
        Err(err) => ws_error(call.id, "CefError", err.to_string(), None),
    }
}

fn dispatch_get_settings(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let key = match parse_get_settings_key(&call.args) {
        Ok(k) => k,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    WsServerMessage::Reply {
        id: call.id,
        result: manager.get_setting(key.as_deref()),
    }
}

async fn dispatch_set_setting(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let manager = match require_manager(state, call.id) {
        Ok(m) => m,
        Err(err_msg) => return err_msg,
    };
    let (key, value) = match parse_set_setting_args(&call.args) {
        Ok(pair) => pair,
        Err(msg) => return ws_error(call.id, "ValueError", msg, None),
    };
    reply_done(call.id, manager.set_setting(&key, value).await)
}

/// Turns a manager result into a `REPLY` carrying the serialized value, or an `ERROR` frame.
pub(crate) fn reply<T: Serialize>(id: u64, result: Result<T, CoreError>) -> WsServerMessage {
    match result.map(serde_json::to_value) {
        Ok(Ok(result)) => WsServerMessage::Reply { id, result },
        Ok(Err(err)) => ws_error(id, "BackendError", err.to_string(), None),
        Err(err) => core_error_to_ws(id, err),
    }
}

/// [`reply`] for mutations that return nothing: a successful call answers `true`.
pub(crate) fn reply_done(id: u64, result: Result<(), CoreError>) -> WsServerMessage {
    reply(id, result.map(|()| true))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zerodeck_core::{CoreError, DiscoveredPlugin};
    use zerodeck_plugin_host::HostError;
    use zerodeck_protocol::{PluginLoadType, PluginManifest, PluginState, WsServerMessage};

    use super::{is_replay_safe, reply, reply_done, static_plugin_summary};

    #[test]
    fn replay_safety_is_an_explicit_read_only_allowlist() {
        for route in [
            "utilities/ping",
            "utilities/filepicker",
            "loader/get_plugins",
            "loader/get_settings",
            "zerodeck/health",
            "zerodeck/update_status",
        ] {
            assert!(is_replay_safe(route), "{route} must be replay-safe");
        }
        for route in [
            "loader/call_plugin_method",
            "loader/call_legacy_plugin_method",
            "loader/install_plugin",
            "utilities/install_plugin",
            "loader/uninstall_plugin",
            "loader/enable_plugin",
            "loader/disable_plugin",
            "loader/set_plugin_order",
            "loader/set_setting",
            "loader/reload_plugin",
            "utilities/unknown",
        ] {
            assert!(!is_replay_safe(route), "{route} must not be replay-safe");
        }
    }

    #[test]
    fn static_plugin_summaries_use_full_defaults_and_never_claim_running() {
        let plugin = DiscoveredPlugin {
            directory: "Demo".to_owned(),
            manifest: PluginManifest {
                name: "Demo".to_owned(),
                author: "Alice".to_owned(),
                flags: Vec::new(),
                api_version: 0,
                backend: None,
            },
            package: Some(zerodeck_protocol::PackageManifest {
                version: Some("1.2.3".to_owned()),
                package_type: Some("module".to_owned()),
                remote_binary: Vec::new(),
            }),
            load_type: PluginLoadType::EsModuleV1,
            passive: true,
            has_entrypoint: false,
            backend: None,
            revision: Some("rev-1".to_owned()),
        };
        let summary = static_plugin_summary(&plugin, false);
        assert!(summary.loadable);
        assert_eq!(summary.state, PluginState::Stopped);
        assert_ne!(summary.state, PluginState::Running);
        assert!(summary.passive);
        assert_eq!(summary.failure_reason, None);
        assert_eq!(summary.version.as_deref(), Some("1.2.3"));
        assert_eq!(summary.revision.as_deref(), Some("rev-1"));

        let encoded = serde_json::to_value(&summary).expect("serialize static summary");
        for key in [
            "name",
            "version",
            "load_type",
            "disabled",
            "loadable",
            "passive",
            "state",
            "failure_reason",
            "revision",
        ] {
            assert!(
                encoded.get(key).is_some(),
                "missing static summary key {key}"
            );
        }
        assert_eq!(encoded["state"], json!("Stopped"));
    }

    #[test]
    fn reply_serializes_the_ok_value() {
        assert_eq!(
            reply(3, Ok::<_, CoreError>(vec!["a", "b"])),
            WsServerMessage::Reply {
                id: 3,
                result: json!(["a", "b"])
            }
        );
    }

    #[test]
    fn reply_done_answers_true() {
        assert_eq!(
            reply_done(4, Ok(())),
            WsServerMessage::Reply {
                id: 4,
                result: json!(true)
            }
        );
    }

    #[test]
    fn reply_maps_core_errors_to_error_frames() {
        let frame = reply_done(
            5,
            Err(CoreError::Host(HostError::PluginNotFound(
                "Gone".to_owned(),
            ))),
        );
        match frame {
            WsServerMessage::Error { id, error } => {
                assert_eq!(id, 5);
                assert_eq!(error.name, "PluginNotFoundError");
            }
            other => panic!("expected an error frame, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn update_status_reports_installed_identity_and_never_checked() {
        use crate::state::{AppState, ServerConfig};
        use zerodeck_protocol::WsCallPayload;

        use super::dispatch_call;

        let config = ServerConfig {
            version: "1.2.3".to_owned(),
            build_id: "build-1".to_owned(),
            safe_mode: true,
            python_host_ready: true,
            update_status_path: None,
            ..ServerConfig::default()
        };
        let state = AppState::builder(config).build().expect("build state");
        let reply = dispatch_call(
            state,
            WsCallPayload {
                id: 7,
                route: "zerodeck/update_status".to_owned(),
                args: vec![],
            },
        )
        .await;
        let WsServerMessage::Reply { id, result } = reply else {
            panic!("expected a reply, got {reply:?}");
        };
        assert_eq!(id, 7);
        assert_eq!(result["installed"]["version"], json!("1.2.3"));
        assert_eq!(result["installed"]["build_id"], json!("build-1"));
        assert_eq!(result["installed"]["safe_mode"], json!(true));
        assert_eq!(result["installed"]["python_host_ready"], json!(true));
        assert_eq!(result["update"]["outcome"], json!("never"));
    }

    #[tokio::test]
    async fn update_status_forwards_the_persisted_check() {
        use crate::state::{AppState, ServerConfig};
        use zerodeck_protocol::WsCallPayload;
        use zerodeck_protocol::update::{
            AvailableUpdate, UPDATE_STATUS_SCHEMA, UpdateOutcome, UpdateStatus,
        };

        use super::dispatch_call;

        let dir =
            std::env::temp_dir().join(format!("zerodeck-dispatch-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("update-check.json");
        let status = UpdateStatus {
            schema: UPDATE_STATUS_SCHEMA,
            checked_at: 1_700_000_000,
            channel: "testing".to_owned(),
            outcome: UpdateOutcome::Available,
            available: Some(AvailableUpdate {
                version: "0.3.0".to_owned(),
                digest: "c".repeat(64),
                channel: "testing".to_owned(),
            }),
            valid_until: Some(1_700_086_400),
            failure: None,
        };
        std::fs::write(&path, serde_json::to_vec(&status).expect("serialize")).expect("write");

        let config = ServerConfig {
            update_status_path: Some(path),
            ..ServerConfig::default()
        };
        let state = AppState::builder(config).build().expect("build state");
        let reply = dispatch_call(
            state,
            WsCallPayload {
                id: 8,
                route: "zerodeck/update_status".to_owned(),
                args: vec![],
            },
        )
        .await;
        let WsServerMessage::Reply { result, .. } = reply else {
            panic!("expected a reply, got {reply:?}");
        };
        assert_eq!(result["update"]["channel"], json!("testing"));
        assert_eq!(result["update"]["outcome"], json!("available"));
        assert_eq!(result["update"]["available"]["version"], json!("0.3.0"));
    }
}
