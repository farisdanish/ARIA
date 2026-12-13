use aria_rust::{build_router, config::AppConfig, state::AppState};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use sqlx::postgres::PgPoolOptions;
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
async fn metrics_endpoint_exposes_prometheus_http_counters() {
    let app = build_router(lazy_state(AppConfig::default()));

    let live_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(live_resp.status(), StatusCode::OK);
    assert_eq!(
        live_resp
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        live_resp
            .headers()
            .get("x-frame-options")
            .and_then(|v| v.to_str().ok()),
        Some("SAMEORIGIN")
    );
    assert_eq!(
        live_resp
            .headers()
            .get("referrer-policy")
            .and_then(|v| v.to_str().ok()),
        Some("strict-origin-when-cross-origin")
    );

    let metrics_resp = app
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(metrics_resp.status(), StatusCode::OK);
    let body = String::from_utf8(
        metrics_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains("http_requests_total"));
    assert!(body.contains("/health/live"));
}

#[tokio::test]
async fn unmatched_routes_return_404_not_found() {
    let app = build_router(lazy_state(AppConfig::default()));
    let not_found = app
        .oneshot(
            Request::builder()
                .uri("/nonexistent-legacy-route")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_found.status(), StatusCode::NOT_FOUND);
}
