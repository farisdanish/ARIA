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
                tokio::time::sleep(Duration::from_millis(500)).await;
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
        ml_timeout_ms: 200,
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

#[tokio::test]
async fn rate_limiter_enforces_429_and_respects_toggle() {
    let Ok(valkey_url) = std::env::var("VALKEY_URL") else {
        eprintln!("SKIPPING: set VALKEY_URL to run live rate-limiter test");
        return;
    };

    let client = redis::Client::open(valkey_url.as_str()).expect("valid valkey url");
    let mut conn = client
        .get_multiplexed_async_connection()
        .await
        .expect("valkey conn");
    let _: redis::RedisResult<i64> = redis::cmd("DEL")
        .arg("aria:rl:face_recog:10.99.88.77")
        .query_async(&mut conn)
        .await;

    let cfg = AppConfig {
        valkey_url,
        rate_limit_enabled: true,
        ..AppConfig::default()
    };
    let app = build_router(lazy_state(cfg));

    // face_recog bucket allows 5 requests per 60s -> 6th request must return 429 + Retry-After
    for i in 0..6 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/recognize_frame")
                    .header("x-forwarded-for", "10.99.88.77")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        if i < 5 {
            assert_ne!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        } else {
            assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
            assert!(resp.headers().get(header::RETRY_AFTER).is_some());
        }
    }

    let _: redis::RedisResult<i64> = redis::cmd("DEL")
        .arg("aria:rl:face_recog:10.99.88.77")
        .query_async(&mut conn)
        .await;
}

#[tokio::test]
async fn device_access_event_transitions_booking_and_dispatches_email() {
    let Ok(db_url) = std::env::var("TEST_DATABASE_URL").or_else(|_| std::env::var("DATABASE_URL"))
    else {
        eprintln!("SKIPPING: set TEST_DATABASE_URL to run device access event test");
        return;
    };
    let Ok(valkey_url) = std::env::var("VALKEY_URL") else {
        eprintln!("SKIPPING: set VALKEY_URL to run device access event test");
        return;
    };

    let pool = sqlx::PgPool::connect(&db_url).await.expect("connect pg");
    let valkey = redis::Client::open(valkey_url.as_str()).expect("open valkey");

    let stud_id = "DEV_EVT_STUD_1";
    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");
    sqlx::query(
        r#"
        INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
        VALUES ($1, $2, 'Device Event Student', 'devevt@aria.test', '0123456789', 'Approved'::account_status)
        ON CONFLICT ("StudID") DO NOTHING
        "#,
    )
    .bind(stud_id)
    .bind(&pass_hash)
    .execute(&pool)
    .await
    .expect("seed student");

    let room_id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO roomlist ("RoomName", "RoomStatus")
        VALUES ('Device Event Lab', 'Available'::room_status)
        ON CONFLICT ("RoomName") DO UPDATE SET "RoomStatus" = 'Available'::room_status
        RETURNING "RoomID"
        "#,
    )
    .fetch_one(&pool)
    .await
    .expect("seed room");

    let now = aria_rust::config::now_myt();
    let rbook_id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO roombookings ("RoomID", "StudID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod")
        VALUES ($1, $2, $3, $4, 'Active device test', 'Upcoming'::booking_status, 'Face')
        RETURNING "RBookID"
        "#,
    )
    .bind(room_id)
    .bind(stud_id)
    .bind(now - chrono::Duration::minutes(5))
    .bind(now + chrono::Duration::minutes(55))
    .fetch_one(&pool)
    .await
    .expect("seed active booking");

    let cfg = AppConfig {
        device_api_token: "device-secret-123".to_string(),
        valkey_url,
        ..AppConfig::default()
    };
    let state = AppState::from_config(pool.clone(), valkey, cfg);
    let app = build_router(state.clone());

    let event_id = format!("dev-evt-{}-{}", std::process::id(), rbook_id);
    let payload = json!({
        "event_id": event_id,
        "RoomID": room_id,
        "StudID": stud_id,
        "Status": 1
    });

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/device/access-events")
                .header(header::AUTHORIZATION, "Bearer device-secret-123")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Booking status must now be Ongoing
    let status: String =
        sqlx::query_scalar(r#"SELECT "RBookStatus"::text FROM roombookings WHERE "RBookID" = $1"#)
            .bind(rbook_id)
            .fetch_one(&pool)
            .await
            .expect("fetch booking status");
    assert_eq!(status, "Ongoing");

    // Process notification job directly (resolves student email + room name -> log sink OK)
    aria_rust::jobs::worker::process_job(
        &state,
        &JobPayload::AccessEventNotify {
            room_id,
            actor_id: Some(stud_id.to_string()),
            granted: true,
            event_key: event_id,
        },
    )
    .await
    .expect("process access event notification job");

    // Cleanup
    sqlx::query(r#"DELETE FROM roomaccesslog WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("cleanup logs");
    sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(rbook_id)
        .execute(&pool)
        .await
        .expect("cleanup booking");
}
