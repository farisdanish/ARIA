use std::env;

use aria_rust::{
    build_router,
    domain::booking::{CreateRoomBookingInput, create_room_booking},
    state::{AppState, DEFAULT_SESSION_TTL_SECS},
};
use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::NaiveDate;
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

async fn connect_test_pg() -> Option<PgPool> {
    let url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    Some(PgPool::connect(&url).await.expect("connect to Postgres"))
}

#[tokio::test]
async fn rbac_matrix_and_session_lifecycle() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!("SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run RBAC Postgres tests");
        return;
    };

    let valkey_url =
        env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/0".to_string());
    let valkey = redis::Client::open(valkey_url.as_str()).expect("valid valkey url");
    let device_token = "test-device-secret-token".to_string();
    let app = build_router(AppState::with_auth(
        pool.clone(),
        valkey,
        device_token.clone(),
        DEFAULT_SESSION_TTL_SECS,
    ));

    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");

    // Seed approved student, pending student, second student, and admin.
    for (id, status) in [
        ("RBAC_STUD_1", "Approved"),
        ("RBAC_STUD_2", "Approved"),
        ("RBAC_STUD_PEND", "Pending"),
    ] {
        sqlx::query(
            r#"
            INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
            VALUES ($1, $2, $1, 'rbac@aria.test', '0123456789', $3::account_status)
            ON CONFLICT ("StudID") DO UPDATE SET "StudPassword" = EXCLUDED."StudPassword", "AccountStatus" = EXCLUDED."AccountStatus"
            "#,
        )
        .bind(id)
        .bind(&pass_hash)
        .bind(status)
        .execute(&pool)
        .await
        .expect("seed student");
    }

    sqlx::query(
        r#"
        INSERT INTO admin ("AdminID", "AdminPassword", "AdminName", "AdminEmail", "AdminContactNum")
        VALUES ('RBAC_ADMIN_1', $1, 'RBAC Admin', 'admin@aria.test', '0123456789')
        ON CONFLICT ("AdminID") DO UPDATE SET "AdminPassword" = EXCLUDED."AdminPassword"
        "#,
    )
    .bind(&pass_hash)
    .execute(&pool)
    .await
    .expect("seed admin");

    let room_id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO roomlist ("RoomName", "RoomStatus")
        VALUES ('RBAC Test Room', 'Available'::room_status)
        ON CONFLICT ("RoomName") DO UPDATE SET "RoomStatus" = 'Available'::room_status
        RETURNING "RoomID"
        "#,
    )
    .fetch_one(&pool)
    .await
    .expect("seed room");

    // 1. Pending user cannot log in (403).
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({"user_id": "RBAC_STUD_PEND", "password": "secret123"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 2. Wrong password returns 401.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({"user_id": "RBAC_STUD_1", "password": "wrong"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 3. Approved student login issues Valkey session token.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({"user_id": "RBAC_STUD_1", "password": "secret123"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let stud1_token = body["token"].as_str().expect("session token").to_string();

    // 4. Device token rejected on admin route (401).
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/accesslogs")
                .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 5. Student rejected on admin route (403).
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/accesslogs")
                .header(header::AUTHORIZATION, format!("Bearer {stud1_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 6. Student 1 cannot spoof another user's stud_id on POST /api/bookings.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/bookings")
                .header(header::AUTHORIZATION, format!("Bearer {stud1_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "room_id": room_id,
                        "stud_id": "RBAC_STUD_2",
                        "start": "2027-02-11T10:00:00",
                        "end": "2027-02-11T11:00:00",
                        "purpose": "Spoof attempt"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created_body: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(created_body["stud_id"], "RBAC_STUD_1");
    let spoof_booking_id = created_body["rbook_id"].as_i64().unwrap() as i32;
    sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(spoof_booking_id)
        .execute(&pool)
        .await
        .expect("cleanup spoof booking");

    // 7. Student 1 cannot cancel Student 2's booking (403).
    let start = NaiveDate::from_ymd_opt(2027, 2, 10)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let end = NaiveDate::from_ymd_opt(2027, 2, 10)
        .unwrap()
        .and_hms_opt(11, 0, 0)
        .unwrap();
    let stud2_booking = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some("RBAC_STUD_2".to_string()),
            staff_id: None,
            start,
            end,
            purpose: "Stud 2 booking".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create stud2 booking");

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/bookings/{}/cancel", stud2_booking.rbook_id))
                .header(header::AUTHORIZATION, format!("Bearer {stud1_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 7b. Admin REST API endpoints (/api/studentlist, /api/students/{id}, /api/stafflist, /api/RoomBookings/{id}).
    let admin_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({"user_id": "RBAC_ADMIN_1", "password": "secret123"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_login.status(), StatusCode::OK);
    let admin_body: serde_json::Value =
        serde_json::from_slice(&admin_login.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let admin_token = admin_body["token"]
        .as_str()
        .expect("admin token")
        .to_string();

    // Device token rejected on /api/studentlist (401); student rejected (403); admin allowed (200).
    let dev_studs = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/studentlist")
                .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dev_studs.status(), StatusCode::UNAUTHORIZED);

    let stud_studs = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/studentlist")
                .header(header::AUTHORIZATION, format!("Bearer {stud1_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stud_studs.status(), StatusCode::FORBIDDEN);

    let admin_stud = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/students/RBAC_STUD_1")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_stud.status(), StatusCode::OK);
    let stud_json: serde_json::Value =
        serde_json::from_slice(&admin_stud.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(stud_json["StudID"], "RBAC_STUD_1");
    assert!(stud_json.get("StudPassword").is_none());

    let missing_stud = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/students/DOES_NOT_EXIST")
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_stud.status(), StatusCode::NOT_FOUND);

    let admin_booking = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/RoomBookings/{}", stud2_booking.rbook_id))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_booking.status(), StatusCode::OK);
    let booking_json: serde_json::Value = serde_json::from_slice(
        &admin_booking
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(booking_json["RBookID"], stud2_booking.rbook_id);

    // 8. Logout revokes session; /api/auth/me returns 401 afterwards.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/logout")
                .header(header::AUTHORIZATION, format!("Bearer {stud1_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {stud1_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Cleanup.
    sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(stud2_booking.rbook_id)
        .execute(&pool)
        .await
        .expect("cleanup booking");
}
