use std::time::Duration;

use aria_rust::{
    build_router,
    config::AppConfig,
    jobs::queue::{JobPayload, claim_idempotency_key, enqueue_job},
    state::AppState,
};
use axum::{
    Json, Router,
    body::Body,
    http::{Request, StatusCode, header},
    routing::post,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tower::ServiceExt;

fn lazy_state(cfg: AppConfig) -> AppState {
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://invalid:invalid@127.0.0.1:1/nonexistent")
        .expect("lazy pool creation should not connect");
    let valkey =
        redis::Client::open(cfg.valkey_url.as_str()).expect("redis client open should not connect");
    AppState::from_config(db, valkey, cfg)
}

#[tokio::test]
async fn device_faces_endpoints_enforce_bearer_auth_and_serve_assets() {
    let dir = std::env::temp_dir().join(format!("aria_device_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let db_file = dir.join("registered-faces-db.npz");
    std::fs::write(&db_file, b"NPZ_BINARY_PAYLOAD").expect("write temp npz");

    let cfg = AppConfig {
        device_api_token: "device-secret-123".to_string(),
        faces_db_file: db_file.to_string_lossy().to_string(),
        faces_embeds_file: dir.join("missing.npz").to_string_lossy().to_string(),
        ..AppConfig::default()
    };
    let app = build_router(lazy_state(cfg));

    // Unauthenticated request -> 401
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/faces")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Valid device token -> 200 with binary body
    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/faces")
                .header(header::AUTHORIZATION, "Bearer device-secret-123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let bytes = ok_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], b"NPZ_BINARY_PAYLOAD");

    // Missing embeddings file -> 404
    let missing = app
        .oneshot(
            Request::builder()
                .uri("/api/facesembeds")
                .header(header::AUTHORIZATION, "Bearer device-secret-123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn recognize_frame_proxies_ml_success_and_maps_timeouts_to_504() {
    let mock_ml = Router::new().route(
        "/ml/recognize",
        post(|Json(body): Json<Value>| async move {
            if body["image"] == "slow" {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Json(json!({
                "status": "success",
                "identity": "stud1",
                "confidence": 0.96,
                "access": "granted"
            }))
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_ml).await;
    });

    let cfg = AppConfig {
        device_api_token: "device-secret-123".to_string(),
        ml_service_url: format!("http://{addr}"),
        ml_timeout_ms: 100,
        ..AppConfig::default()
    };
    let app = build_router(lazy_state(cfg));

    // Success path
    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/recognize_frame")
                .header(header::AUTHORIZATION, "Bearer device-secret-123")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"image":"fast-frame"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let ok_body: Value =
        serde_json::from_slice(&ok_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(ok_body["identity"], "stud1");
    assert_eq!(ok_body["access"], "granted");

    // Timeout path -> 504 Gateway Timeout
    let timeout_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/recognize_frame")
                .header(header::AUTHORIZATION, "Bearer device-secret-123")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"image":"slow"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(timeout_resp.status(), StatusCode::GATEWAY_TIMEOUT);

    server.abort();
}

#[tokio::test]
async fn valkey_idempotency_and_job_enqueue_deduplicate_replays() {
    let Ok(valkey_url) = std::env::var("VALKEY_URL") else {
        eprintln!("Skipping live Valkey idempotency test (VALKEY_URL not set)");
        return;
    };

    let client = redis::Client::open(valkey_url.as_str()).expect("valid valkey url");
    let unique = format!("test-idemp-{}", std::process::id());
    let first = claim_idempotency_key(&client, &unique, 60)
        .await
        .expect("first claim");
    let second = claim_idempotency_key(&client, &unique, 60)
        .await
        .expect("second claim");
    assert!(first);
    assert!(!second);

    let job = JobPayload::AccessEventNotify {
        room_id: 1,
        actor_id: Some("stud1".to_string()),
        granted: true,
        event_key: format!("evt-{}", std::process::id()),
    };
    assert!(enqueue_job(&client, &job).await.expect("first enqueue"));
    assert!(!enqueue_job(&client, &job).await.expect("duplicate enqueue"));
}
