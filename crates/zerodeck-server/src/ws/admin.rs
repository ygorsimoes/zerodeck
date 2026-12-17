//! Typed QAM administration routes.

use serde_json::Value;
use uuid::Uuid;
use zerodeck_protocol::{AdminAction, AdminCancelResult, WsCallPayload, WsServerMessage};

use crate::admin::{AdminBackend, AdminError};
use crate::state::AppState;
use crate::ws::errors::ws_error;

fn backend(
    state: &AppState,
    id: u64,
) -> Result<&std::sync::Arc<dyn AdminBackend>, WsServerMessage> {
    state.admin_backend().ok_or_else(|| {
        ws_error(
            id,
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
    let backend = match backend(state, call.id) {
        Ok(backend) => backend,
        Err(error) => return error,
    };
    match call.route.as_str() {
        "zerodeck/system/status" => match backend.status().await {
            Ok(mut status) => {
                if let Some(supervisor) = state.cef_supervisor() {
                    status.qam = supervisor.status().qam;
                }
                reply(call.id, status)
            }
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
        "zerodeck/system/apply" => {
            let id = match plan_id(call.id, &call.args) {
                Ok(id) => id,
                Err(error) => return error,
            };
            match backend.apply(id).await {
                Ok(operation) => reply(call.id, operation),
                Err(error) => admin_error(call.id, error),
            }
        }
        "zerodeck/system/cancel" => {
            let id = match plan_id(call.id, &call.args) {
                Ok(id) => id,
                Err(error) => return error,
            };
            match backend.cancel(id).await {
                Ok(cancelled) => reply(call.id, AdminCancelResult { cancelled }),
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use zerodeck_protocol::{
        ADMIN_SCHEMA, AdminAction, AdminAuthorization, AdminCheckResult, AdminOperation, AdminPlan,
        InstalledIdentity, QamStatus, SystemStatus,
    };

    use super::dispatch_admin;
    use crate::admin::{AdminBackend, AdminError, AdminFuture};
    use crate::{AppState, ServerConfig};

    #[derive(Debug)]
    struct FakeAdmin;

    impl AdminBackend for FakeAdmin {
        fn status(&self) -> AdminFuture<'_, SystemStatus> {
            Box::pin(async move {
                Ok(SystemStatus {
                    schema: ADMIN_SCHEMA,
                    installed: Some(InstalledIdentity {
                        version: "0.1.7".to_owned(),
                        build_id: "dev".to_owned(),
                        channel: Some("stable".to_owned()),
                        digest: None,
                    }),
                    selected_channel: Some("stable".to_owned()),
                    available: None,
                    rollback_available: false,
                    pinned: false,
                    preview: None,
                    operation: None,
                    pending_plan: None,
                    qam: QamStatus::default(),
                    admin_authorization: AdminAuthorization::CliOnly,
                    capabilities: vec!["qam-status-v2".to_owned()],
                })
            })
        }

        fn check(&self) -> AdminFuture<'_, AdminCheckResult> {
            Box::pin(async move { Err(AdminError::Rejected("not used".to_owned())) })
        }

        fn plan(&self, _action: AdminAction) -> AdminFuture<'_, AdminPlan> {
            Box::pin(async move { Err(AdminError::Rejected("not used".to_owned())) })
        }

        fn authorize(&self, _plan_id: uuid::Uuid) -> AdminFuture<'_, AdminPlan> {
            Box::pin(async move {
                Err(AdminError::AuthorizationRequired {
                    command: "pkexec zerodeck-authorize".to_owned(),
                })
            })
        }

        fn apply(&self, _plan_id: uuid::Uuid) -> AdminFuture<'_, AdminOperation> {
            Box::pin(async move {
                Err(AdminError::AuthorizationRequired {
                    command: "pkexec zerodeck-authorize".to_owned(),
                })
            })
        }

        fn operation(&self, _id: uuid::Uuid) -> AdminFuture<'_, Option<AdminOperation>> {
            Box::pin(async move { Ok(None) })
        }

        fn cancel(&self, _plan_id: uuid::Uuid) -> AdminFuture<'_, bool> {
            Box::pin(async move { Ok(true) })
        }
    }

    fn state() -> AppState {
        AppState::builder(ServerConfig::default())
            .admin_backend(Arc::new(FakeAdmin))
            .build()
            .expect("state")
    }

    #[tokio::test]
    async fn status_is_typed_and_available() {
        let call = zerodeck_protocol::WsCallPayload {
            id: 1,
            route: "zerodeck/system/status".to_owned(),
            args: vec![],
        };
        let reply = dispatch_admin(&state(), &call).await;
        assert!(matches!(
            reply,
            zerodeck_protocol::WsServerMessage::Reply { .. }
        ));
    }

    #[tokio::test]
    async fn apply_without_authorization_is_rejected_with_the_command() {
        let call = zerodeck_protocol::WsCallPayload {
            id: 2,
            route: "zerodeck/system/apply".to_owned(),
            args: vec![json!("7a2c9f15-3b62-4f1e-9f3a-45c2b6d8a1e4")],
        };
        let reply = dispatch_admin(&state(), &call).await;
        match reply {
            zerodeck_protocol::WsServerMessage::Error { error, .. } => {
                assert_eq!(error.name, "AdminAuthorizationRequired");
                assert!(error.error.contains("pkexec"));
            }
            other => panic!("expected error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn cancel_is_a_typed_route() {
        let call = zerodeck_protocol::WsCallPayload {
            id: 4,
            route: "zerodeck/system/cancel".to_owned(),
            args: vec![json!("7a2c9f15-3b62-4f1e-9f3a-45c2b6d8a1e4")],
        };
        let reply = crate::ws::dispatch::dispatch_call(state(), call).await;
        match reply {
            zerodeck_protocol::WsServerMessage::Reply { result, .. } => {
                assert_eq!(result["cancelled"], true);
            }
            other => panic!("expected reply, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn every_admin_route_is_registered_in_the_production_dispatcher() {
        let id = "7a2c9f15-3b62-4f1e-9f3a-45c2b6d8a1e4";
        for (route, args) in [
            ("zerodeck/system/status", vec![]),
            ("zerodeck/system/check", vec![]),
            ("zerodeck/system/plan", vec![json!({"kind": "rollback"})]),
            ("zerodeck/system/authorize", vec![json!(id)]),
            ("zerodeck/system/apply", vec![json!(id)]),
            ("zerodeck/system/operation", vec![json!(id)]),
            ("zerodeck/system/cancel", vec![json!(id)]),
        ] {
            let call = zerodeck_protocol::WsCallPayload {
                id: 10,
                route: route.to_owned(),
                args,
            };
            let reply = crate::ws::dispatch::dispatch_call(state(), call).await;
            if let zerodeck_protocol::WsServerMessage::Error { error, .. } = &reply {
                assert_ne!(
                    error.name, "RouteNotFoundError",
                    "{route} is missing from dispatch_call"
                );
            }
        }
        for route in ["zerodeck/system/status", "zerodeck/system/operation"] {
            assert!(crate::ws::dispatch::is_replay_safe(route), "{route}");
        }
        for route in [
            "zerodeck/system/check",
            "zerodeck/system/plan",
            "zerodeck/system/authorize",
            "zerodeck/system/apply",
            "zerodeck/system/cancel",
        ] {
            assert!(!crate::ws::dispatch::is_replay_safe(route), "{route}");
        }
    }

    #[tokio::test]
    async fn a_valid_plan_id_is_required_before_apply() {
        let call = zerodeck_protocol::WsCallPayload {
            id: 3,
            route: "zerodeck/system/apply".to_owned(),
            args: vec![json!("not-a-uuid")],
        };
        let reply = dispatch_admin(&state(), &call).await;
        assert!(matches!(
            reply,
            zerodeck_protocol::WsServerMessage::Error { .. }
        ));
    }
}
