//! Readiness and CEF-status routes: authentication, exposed identity and isolation from liveness.

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use super::cef_supervisor;
use crate::{AppState, ServerConfig, build_router};

#[tokio::test]
async fn readyz_is_authenticated_and_reports_no_internal_paths() {
    use serde_json::{Value, json};

    let secret_frontend = std::env::temp_dir().join("zerodeck-readiness-secret-frontend");
    let state = AppState::builder(ServerConfig {
        version: "1.2.3".to_owned(),
        build_id: "build-abc".to_owned(),
        python_host_ready: true,
        invocation_id: "invocation-test".to_owned(),
        frontend_dir: Some(secret_frontend.clone()),
        ..ServerConfig::default()
    })
    .build()
    .expect("build app state");
    let token = state.csrf_token().to_owned();
    let app = build_router(state);

    let unauthenticated = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .body(Body::empty())
                .expect("build unauthenticated /readyz req"),
        )
        .await
        .expect("call unauthenticated /readyz");
    assert_eq!(unauthenticated.status(), StatusCode::FORBIDDEN);

    let authenticated = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .header("X-Decky-Auth", &token)
                .body(Body::empty())
                .expect("build authenticated /readyz req"),
        )
        .await
        .expect("call authenticated /readyz");
    assert_eq!(authenticated.status(), StatusCode::OK);
    let body = to_bytes(authenticated.into_body(), 1024)
        .await
        .expect("read /readyz body");
    let text = std::str::from_utf8(&body).expect("readyz is utf-8");
    let ready: Value = serde_json::from_str(text).expect("readyz is json");
    assert_eq!(
        ready,
        json!({
            "version": "1.2.3",
            "build_id": "build-abc",
            "python_host_ready": true,
            "safe_mode": false,
            "invocation_id": "invocation-test",
        })
    );
    assert!(!text.contains("frontend"), "{text}");
    assert!(!text.contains("zerodeck-readiness-secret"), "{text}");
    assert!(
        !text.contains(&secret_frontend.display().to_string()),
        "{text}"
    );

    let health = app
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .expect("build /healthz req"),
        )
        .await
        .expect("call /healthz");
    assert_eq!(health.status(), StatusCode::OK);
}

async fn readyz_json(app: &axum::Router, token: &str) -> serde_json::Value {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .header("X-Decky-Auth", token)
                .body(Body::empty())
                .expect("build /readyz"),
        )
        .await
        .expect("call /readyz");
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096)
        .await
        .expect("read /readyz");
    serde_json::from_slice(&body).expect("readyz json")
}

#[tokio::test]
async fn cef_status_is_authenticated_and_does_not_change_readiness() {
    let supervisor = cef_supervisor();
    let state = AppState::builder(ServerConfig::default())
        .cef_supervisor(Arc::clone(&supervisor))
        .build()
        .expect("build app state");
    let token = state.csrf_token().to_owned();
    let app = build_router(state);

    let unauthenticated = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/cef/status")
                .body(Body::empty())
                .expect("build /cef/status"),
        )
        .await
        .expect("call unauthenticated /cef/status");
    assert_eq!(unauthenticated.status(), StatusCode::FORBIDDEN);

    let status = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/cef/status")
                .header("X-Decky-Auth", &token)
                .body(Body::empty())
                .expect("build authenticated /cef/status"),
        )
        .await
        .expect("call authenticated /cef/status");
    assert_eq!(status.status(), StatusCode::OK);
    let body = to_bytes(status.into_body(), 4096)
        .await
        .expect("read /cef/status");
    let status: serde_json::Value = serde_json::from_slice(&body).expect("cef status json");
    assert_eq!(status["state"], serde_json::json!("waiting_for_steam"));
    assert!(status["reason_code"].is_null());

    let ready_before = readyz_json(&app, &token).await;
    supervisor.enter_safe_mode("test safe mode");
    let ready_after = readyz_json(&app, &token).await;
    assert_eq!(ready_before, ready_after);

    let safe_status = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/cef/status")
                .header("X-Decky-Auth", &token)
                .body(Body::empty())
                .expect("build /cef/status"),
        )
        .await
        .expect("call /cef/status");
    let body = to_bytes(safe_status.into_body(), 4096)
        .await
        .expect("read /cef/status");
    let safe_status: serde_json::Value = serde_json::from_slice(&body).expect("cef status json");
    assert_eq!(safe_status["state"], serde_json::json!("safe_mode"));
    assert_eq!(safe_status["reason_code"], serde_json::json!("safe_mode"));

    let reset = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/cef/reset")
                .header("X-Decky-Auth", &token)
                .body(Body::empty())
                .expect("build /cef/reset"),
        )
        .await
        .expect("call /cef/reset");
    assert_eq!(reset.status(), StatusCode::OK);
    let body = to_bytes(reset.into_body(), 4096)
        .await
        .expect("read /cef/reset");
    let reset: serde_json::Value = serde_json::from_slice(&body).expect("reset json");
    assert_eq!(reset["reset"], serde_json::json!(true));
    assert_eq!(
        reset["status"]["state"],
        serde_json::json!("waiting_for_steam")
    );
}
