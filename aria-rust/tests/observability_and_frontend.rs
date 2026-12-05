use aria_rust::{build_router, config::AppConfig, state::AppState};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    routing::get,
};
use http_body_util::BodyExt;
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
async fn frontend_proxy_forwards_html_when_configured_and_404s_when_unset() {
    // Unset upstream -> 404
    let app_no_upstream = build_router(lazy_state(AppConfig::default()));
    let not_found = app_no_upstream
        .oneshot(
            Request::builder()
                .uri("/dashboard")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_found.status(), StatusCode::NOT_FOUND);

    // Configured mock Flask upstream -> 200 HTML passthrough
    let mock_flask = Router::new().route("/dashboard", get(|| async { "<h1>ARIA Dashboard</h1>" }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_flask).await;
    });

    let cfg = AppConfig {
        flask_upstream_url: Some(format!("http://{addr}")),
        ..AppConfig::default()
    };
    let app_with_upstream = build_router(lazy_state(cfg));
    let proxied = app_with_upstream
        .oneshot(
            Request::builder()
                .uri("/dashboard")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(proxied.status(), StatusCode::OK);
    let html = String::from_utf8(
        proxied
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(html.contains("ARIA Dashboard"));

    server.abort();
}
