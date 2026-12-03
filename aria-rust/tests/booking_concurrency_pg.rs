use std::env;

use aria_rust::{
    build_router,
    domain::auth::{AccountStatus, UserRole, authenticate_user},
    domain::room::{get_room_by_id, list_rooms},
    state::AppState,
};
use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use sqlx::PgPool;
use tokio::task::JoinSet;
use tower::ServiceExt;

async fn connect_test_pg() -> Option<PgPool> {
    let url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    let pool = PgPool::connect(&url).await.expect("connect to Postgres");
    Some(pool)
}

#[tokio::test]
async fn concurrent_room_bookings_allow_only_one_winner() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!(
            "SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run Postgres concurrency tests"
        );
        return;
    };

    let valkey_url =
        env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/0".to_string());
    let valkey = redis::Client::open(valkey_url.as_str()).expect("valid valkey url");

    // Seed an isolated student and room for this test run.
    let stud_id = "RUST_CONC_STUD_1";
    let hashed = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt hash");

    sqlx::query(
        r#"
        INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
        VALUES ($1, $2, 'Rust Concurrency Student', 'rust.conc@aria.test', '0123456789', 'Approved'::account_status)
        ON CONFLICT ("StudID") DO UPDATE SET "StudPassword" = EXCLUDED."StudPassword", "AccountStatus" = 'Approved'::account_status
        "#,
    )
    .bind(stud_id)
    .bind(&hashed)
    .execute(&pool)
    .await
    .expect("seed student");

    // Verify bcrypt + Approved auth works against Postgres.
    let auth_user = authenticate_user(&pool, stud_id, "secret123")
        .await
        .expect("approved student should authenticate");
    assert_eq!(auth_user.role, UserRole::Student);
    assert_eq!(auth_user.account_status, AccountStatus::Approved);

    let room_name = "Rust Concurrency Lab";
    let room_id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO roomlist ("RoomName", "RoomStatus")
        VALUES ($1, 'Available'::room_status)
        ON CONFLICT ("RoomName") DO UPDATE SET "RoomStatus" = 'Available'::room_status
        RETURNING "RoomID"
        "#,
    )
    .bind(room_name)
    .fetch_one(&pool)
    .await
    .expect("seed room");

    // Verify room listing and single-room lookup.
    let rooms = list_rooms(&pool).await.expect("list rooms");
    assert!(rooms.iter().any(|r| r.room_id == room_id));
    let fetched = get_room_by_id(&pool, room_id).await.expect("get room");
    assert_eq!(fetched.room_name, room_name);

    // Clear any prior bookings for this room.
    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("clean roombookings");

    let app = build_router(AppState::new(pool.clone(), valkey));
    let concurrency = 8usize;
    let mut set = JoinSet::new();

    for i in 0..concurrency {
        let app_clone = app.clone();
        let body = serde_json::json!({
            "room_id": room_id,
            "stud_id": stud_id,
            "start": "2027-01-15T10:00:00",
            "end": "2027-01-15T11:30:00",
            "purpose": format!("Concurrent booking attempt #{i}"),
            "checkin_method": "QR"
        })
        .to_string();

        set.spawn(async move {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/api/bookings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap();
            app_clone.oneshot(req).await.unwrap().status()
        });
    }

    let mut created = 0usize;
    let mut conflicts = 0usize;
    while let Some(res) = set.join_next().await {
        match res.expect("task panicked") {
            StatusCode::CREATED => created += 1,
            StatusCode::CONFLICT => conflicts += 1,
            other => panic!("unexpected status code: {other}"),
        }
    }

    assert_eq!(created, 1, "exactly one concurrent booking must succeed");
    assert_eq!(
        conflicts,
        concurrency - 1,
        "all other concurrent bookings must receive 409 Conflict"
    );

    // Clean up test rows.
    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("cleanup roombookings");
}
