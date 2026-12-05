use aria_rust::{build_router, state::AppState};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

#[tokio::test]
async fn health_live_returns_200_without_db_or_valkey() {
    // Lazy pool with unreachable endpoints proves /health/live performs zero external I/O.
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://invalid:invalid@127.0.0.1:1/nonexistent")
        .expect("lazy pool creation should not connect");
    let valkey =
        redis::Client::open("redis://127.0.0.1:1/0").expect("redis client open should not connect");

    let app = build_router(AppState::new(db, valkey));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "alive");
}

#[tokio::test]
async fn health_ready_returns_503_when_dependencies_unreachable() {
    let db = PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_millis(200))
        .connect_lazy("postgres://invalid:invalid@127.0.0.1:1/nonexistent")
        .expect("lazy pool creation should not connect");
    let valkey =
        redis::Client::open("redis://127.0.0.1:1/0").expect("redis client open should not connect");

    let app = build_router(AppState::new(db, valkey));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "not_ready");
    assert_eq!(json["postgres"], "error");
    assert_eq!(json["valkey"], "error");
}

#[tokio::test]
async fn health_ready_returns_200_when_postgres_and_valkey_live() {
    let Ok(db_url) = std::env::var("TEST_DATABASE_URL").or_else(|_| std::env::var("DATABASE_URL"))
    else {
        eprintln!("SKIPPING: set TEST_DATABASE_URL to run live /health/ready test");
        return;
    };
    let Ok(valkey_url) = std::env::var("VALKEY_URL") else {
        eprintln!("SKIPPING: set VALKEY_URL to run live /health/ready test");
        return;
    };

    let db = sqlx::PgPool::connect(&db_url)
        .await
        .expect("connect to Postgres");
    let valkey = redis::Client::open(valkey_url.as_str()).expect("valid valkey url");
    let app = build_router(AppState::new(db, valkey));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "ready");
    assert_eq!(json["postgres"], "ok");
    assert_eq!(json["valkey"], "ok");
}
