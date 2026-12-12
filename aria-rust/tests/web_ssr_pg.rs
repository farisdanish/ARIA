use std::time::Duration;

use aria_rust::{build_router, config::AppConfig, state::AppState};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

fn test_app_without_flask() -> axum::Router {
    let cfg = AppConfig {
        flask_upstream_url: None,
        cookie_secure: true,
        metrics_token: Some("metrics-secret".to_string()),
        ..AppConfig::default()
    };
    let db = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(2))
        .connect_lazy("postgresql://root:rootpassword@127.0.0.1:5432/ariadb")
        .expect("lazy pool");
    let valkey = redis::Client::open("redis://127.0.0.1:6379/0").expect("valkey client");
    let state = AppState::from_config(db, valkey, cfg);
    build_router(state)
}

#[tokio::test]
async fn get_logout_is_rejected_with_method_not_allowed() {
    let app = test_app_without_flask();
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/logout")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn unmatched_404_paths_collapse_to_single_metric_series() {
    let app = test_app_without_flask();
    for i in 0..10 {
        let _ = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/nonexistent-path-{i}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
    }

    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let authed = app
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .header(header::AUTHORIZATION, "Bearer metrics-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(authed.status(), StatusCode::OK);
    let body = axum::body::to_bytes(authed.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("<unmatched>"));
    assert!(!text.contains("/nonexistent-path-0"));
}

#[tokio::test]
async fn ssr_post_mutation_routes_are_wired_and_require_auth_without_flask() {
    let app = test_app_without_flask();
    for uri in [
        "/feedback",
        "/AddRBook",
        "/AddEBook",
        "/cancel-booking/room/1",
        "/cancel-booking/event/1",
        "/ManageRooms",
        "/updateRoom/",
        "/deleteRoom/1",
        "/deleteRBook/1/",
        "/deleteEBook/1/",
        "/ManageAnnouncements",
        "/deleteRAccessLog/1/",
        "/getReport",
        "/deleteReport/1",
        "/clearDemoLogs",
        "/deleteDemoLog/1/",
        "/register_face_upload",
        "/process_scanner_frame",
        "/train_data",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from("csrf_token=invalid"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "Expected 401 on {uri} without session, got {}",
            resp.status()
        );
    }
}

#[tokio::test]
async fn stud_register_post_rejects_mismatched_passwords_without_flask() {
    let app = test_app_without_flask();
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/studRegister")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(
                    "StudID=S999&StudName=Test&StudEmail=t@t.com&StudContactNum=012&StudPassword1=abc123&StudPassword2=xyz789",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        resp.headers().get(header::LOCATION).unwrap(),
        "/studRegister"
    );
}
