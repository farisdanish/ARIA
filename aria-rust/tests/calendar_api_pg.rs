use std::env;

use aria_rust::{
    build_router,
    domain::{
        auth::{AccountStatus, AuthenticatedUser, UserRole},
        booking::{
            CalendarEventDto, CreateEventBookingInput, CreateRoomBookingInput,
            create_event_booking, create_room_booking,
        },
    },
    middleware::auth::create_session,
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
async fn calendar_events_api_auth_redaction_and_filtering() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!("SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run calendar Postgres tests");
        return;
    };

    let valkey_url =
        env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/0".to_string());
    let valkey = redis::Client::open(valkey_url.as_str()).expect("valid valkey url");
    let state = AppState::with_auth(
        pool.clone(),
        valkey,
        "test-device-token".to_string(),
        DEFAULT_SESSION_TTL_SECS,
    );
    let app = build_router(state.clone());

    // 1. Unauthenticated request returns 401
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/calendar/events?start=2026-12-14&end=2026-12-21")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Seed students + room + bookings
    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");
    for (stud_id, name, email) in [
        ("CAL_STUD_A", "Calendar Student A", "cal_a@ums.edu.my"),
        ("CAL_STUD_B", "Calendar Student B", "cal_b@ums.edu.my"),
    ] {
        sqlx::query(
            r#"
            INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
            VALUES ($1, $2, $3, $4, '0123456789', 'Approved'::account_status)
            ON CONFLICT ("StudID") DO UPDATE SET "StudPassword" = EXCLUDED."StudPassword", "AccountStatus" = 'Approved'::account_status
            "#,
        )
        .bind(stud_id)
        .bind(&pass_hash)
        .bind(name)
        .bind(email)
        .execute(&pool)
        .await
        .expect("seed student");
    }

    let room_id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO roomlist ("RoomName", "RoomType", "RoomStatus")
        VALUES ('Calendar Test Lab', 'Normal Room', 'Available'::room_status)
        ON CONFLICT ("RoomName") DO UPDATE SET "RoomStatus" = 'Available'::room_status
        RETURNING "RoomID"
        "#,
    )
    .fetch_one(&pool)
    .await
    .expect("seed room");

    let start = NaiveDate::from_ymd_opt(2026, 12, 15)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let end = NaiveDate::from_ymd_opt(2026, 12, 15)
        .unwrap()
        .and_hms_opt(11, 0, 0)
        .unwrap();

    let rb = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some("CAL_STUD_A".to_string()),
            staff_id: None,
            start,
            end,
            purpose: "Private Study Group".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create room booking");

    let eb = create_event_booking(
        &pool,
        CreateEventBookingInput {
            room_id,
            stud_id: Some("CAL_STUD_B".to_string()),
            staff_id: None,
            start: NaiveDate::from_ymd_opt(2026, 12, 16)
                .unwrap()
                .and_hms_opt(14, 0, 0)
                .unwrap(),
            end: NaiveDate::from_ymd_opt(2026, 12, 16)
                .unwrap()
                .and_hms_opt(16, 0, 0)
                .unwrap(),
            purpose: "Robotics Showcase".to_string(),
            add_detail: None,
            checkin_method: Some("Face".to_string()),
        },
    )
    .await
    .expect("create event booking");

    let student_a_token = create_session(
        &state,
        &AuthenticatedUser {
            user_id: "CAL_STUD_A".to_string(),
            role: UserRole::Student,
            name: "Student A".to_string(),
            email: "a@ums.edu.my".to_string(),
            account_status: AccountStatus::Approved,
        },
    )
    .await
    .expect("student session");

    let admin_token = create_session(
        &state,
        &AuthenticatedUser {
            user_id: "CAL_ADMIN".to_string(),
            role: UserRole::Admin,
            name: "Admin".to_string(),
            email: "admin@ums.edu.my".to_string(),
            account_status: AccountStatus::Approved,
        },
    )
    .await
    .expect("admin session");

    // 2. Student A sees own room booking unredacted and Student B's event booking redacted
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!(
                    "/api/calendar/events?start=2026-12-14T00:00:00%2B08:00&end=2026-12-20T00:00:00%2B08:00&room_id={room_id}"
                ))
                .header(header::AUTHORIZATION, format!("Bearer {student_a_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let events: Vec<CalendarEventDto> = serde_json::from_slice(&body).unwrap();
    assert_eq!(events.len(), 2);

    let own_ev = events
        .iter()
        .find(|e| e.id == format!("room-{}", rb.rbook_id))
        .unwrap();
    assert!(!own_ev.extended_props.redacted);
    assert_eq!(own_ev.start, "2026-12-15T10:00:00+08:00");
    assert_eq!(
        own_ev.extended_props.purpose.as_deref(),
        Some("Private Study Group")
    );

    let other_ev = events
        .iter()
        .find(|e| e.id == format!("event-{}", eb.ebook_id))
        .unwrap();
    assert!(other_ev.extended_props.redacted);
    assert!(other_ev.extended_props.purpose.is_none());
    assert!(other_ev.extended_props.owner_id.is_none());

    // 3. Admin sees both unredacted and booking_type=event filters correctly
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!(
                    "/api/calendar/events?start=2026-12-14&end=2026-12-20&booking_type=event&room_id={room_id}"
                ))
                .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let admin_events: Vec<CalendarEventDto> = serde_json::from_slice(&body).unwrap();
    assert_eq!(admin_events.len(), 1);
    assert_eq!(admin_events[0].id, format!("event-{}", eb.ebook_id));
    assert!(!admin_events[0].extended_props.redacted);

    // Cleanup
    let _ = sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(rb.rbook_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query(r#"DELETE FROM eventbookings WHERE "EBookID" = $1"#)
        .bind(eb.ebook_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query(r#"DELETE FROM roomlist WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await;
}
