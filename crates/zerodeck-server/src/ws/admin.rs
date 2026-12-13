//! Typed QAM administration routes.

use serde_json::Value;
use uuid::Uuid;
use zerodeck_protocol::{AdminAction, WsCallPayload, WsServerMessage};

use crate::admin::{AdminBackend, AdminError};
use crate::state::AppState;
use crate::ws::errors::ws_error;

fn backend(state: &AppState) -> Result<&std::sync::Arc<dyn AdminBackend>, WsServerMessage> {
    state.admin_backend().ok_or_else(|| {
        ws_error(
            0,
            "AdminUnavailableError",
            "QAM administration is unavailable",
            None,
        )
    })
}

fn reply<T: serde::Serialize>(id: u64, value: T) -> WsServerMessage {
    match serde_json::to_value(value) {
        Ok(result) => WsServerMessage::Reply { id, result },
        Err(error) => ws_error(id, "AdminProtocolError", error.to_string(), None),
    }
}

fn admin_error(id: u64, error: AdminError) -> WsServerMessage {
    match error {
        AdminError::Unavailable => ws_error(
            id,
            "AdminUnavailableError",
            "QAM administration is unavailable",
            None,
        ),
        AdminError::AuthorizationRequired { command } => ws_error(
            id,
            "AdminAuthorizationRequired",
            format!("administrative authorization is required: {command}"),
            None,
        ),
        AdminError::Rejected(message) => ws_error(id, "AdminRejected", message, None),
    }
}

fn plan_id(id: u64, args: &[Value]) -> Result<Uuid, WsServerMessage> {
    let value = args
        .first()
        .and_then(Value::as_str)
        .ok_or_else(|| ws_error(id, "ValueError", "missing plan id", None))?;
    Uuid::parse_str(value).map_err(|_| ws_error(id, "ValueError", "invalid plan id", None))
}

pub(crate) async fn dispatch_admin(state: &AppState, call: &WsCallPayload) -> WsServerMessage {
    let backend = match backend(state) {
        Ok(backend) => backend,
        Err(mut error) => {
            if let WsServerMessage::Error { id, .. } = &mut error {
                *id = call.id;
            }
            return error;
        }
    };
    match call.route.as_str() {
        "zerodeck/system/status" => match backend.status().await {
            Ok(status) => reply(call.id, status),
            Err(error) => admin_error(call.id, error),
        },
        "zerodeck/system/check" => match backend.check().await {
            Ok(result) => reply(call.id, result),
            Err(error) => admin_error(call.id, error),
        },
        "zerodeck/system/plan" => {
            let Some(value) = call.args.first() else {
                return ws_error(call.id, "ValueError", "missing admin action", None);
            };
            let action: AdminAction = match serde_json::from_value(value.clone()) {
                Ok(action) => action,
                Err(error) => {
                    return ws_error(call.id, "ValueError", error.to_string(), None);
                }
            };
            match backend.plan(action).await {
                Ok(plan) => reply(call.id, plan),
                Err(error) => admin_error(call.id, error),
            }
        }
        "zerodeck/system/authorize" => {
            let id = match plan_id(call.id, &call.args) {
                Ok(id) => id,
                Err(error) => return error,
            };
            match backend.authorize(id).await {
                Ok(plan) => reply(call.id, plan),
                Err(error) => admin_error(call.id, error),
            }
        }
        "zerodeck/system/apply" | "zerodeck/system/uninstall" => {
            let id = match plan_id(call.id, &call.args) {
                Ok(id) => id,
                Err(error) => return error,
            };
            let result = if call.route.ends_with("uninstall") {
                backend.uninstall(id).await
            } else {
                backend.apply(id).await
            };
            match result {
                Ok(operation) => reply(call.id, operation),
                Err(error) => admin_error(call.id, error),
            }
        }
        "zerodeck/system/operation" => {
            let id = match plan_id(call.id, &call.args) {
                Ok(id) => id,
                Err(error) => return error,
            };
            match backend.operation(id).await {
                Ok(operation) => reply(call.id, operation),
                Err(error) => admin_error(call.id, error),
            }
        }
        other => ws_error(
            call.id,
            "RouteNotFoundError",
            format!("Route {other} does not exist."),
            None,
        ),
    }
}
