use std::env;

use aria_rust::{
    config::now_myt,
    domain::{
        auth::{AccountStatus, AuthenticatedUser, UserRole},
        booking::{
            BookingStatus, CreateRoomBookingInput, UpdateBookingInput, cancel_room_booking,
            create_room_booking, update_room_booking, validate_booking_duration,
        },
        qr::{BookingType, issue_qr_token, redeem_qr_token},
        room::{RoomStatus, list_rooms_with_status},
    },
    error::AppError,
};
use chrono::Duration;
use sqlx::PgPool;

async fn connect_test_pg() -> Option<PgPool> {
    let url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    Some(PgPool::connect(&url).await.expect("connect to Postgres"))
}

fn make_user(user_id: &str, role: UserRole) -> AuthenticatedUser {
    AuthenticatedUser {
        user_id: user_id.to_string(),
        name: format!("User {user_id}"),
        email: format!("{user_id}@aria.test"),
        role,
        account_status: AccountStatus::Approved,
    }
}

#[test]
fn booking_duration_boundary_table() {
    let base = now_myt();
    let cases: &[(&str, i64, bool)] = &[
        ("end before start (-60s)", -60, false),
        ("zero duration (0s)", 0, false),
        ("1 minute (60s)", 60, true),
        ("1 hour (3600s)", 3600, true),
        ("exact 2-hour max (7200s)", 7200, true),
        ("2 hours + 1 second (7201s)", 7201, false),
    ];

    for (label, delta_secs, expect_ok) in cases {
        let res = validate_booking_duration(base, base + Duration::seconds(*delta_secs));
        assert_eq!(
            res.is_ok(),
            *expect_ok,
            "duration case failed: {label} -> {res:?}"
        );
    }
}

#[tokio::test]
async fn booking_and_qr_state_machine_transition_table_pg() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!(
            "SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run state-machine Postgres tests"
        );
        return;
    };

    let owner_id = "SM_OWNER_1";
    let other_id = "SM_OTHER_1";
    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");

    for sid in [owner_id, other_id] {
        sqlx::query(
            r#"
            INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
            VALUES ($1, $2, $1, $3, '0123456789', 'Approved'::account_status)
            ON CONFLICT ("StudID") DO UPDATE SET "AccountStatus" = 'Approved'::account_status
            "#,
        )
        .bind(sid)
        .bind(&pass_hash)
        .bind(format!("{sid}@aria.test"))
        .execute(&pool)
        .await
        .expect("seed student");
    }

    let room_id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO roomlist ("RoomName", "RoomStatus")
        VALUES ('State Machine Audit Lab', 'Available'::room_status)
        ON CONFLICT ("RoomName") DO UPDATE SET "RoomStatus" = 'Available'::room_status
        RETURNING "RoomID"
        "#,
    )
    .fetch_one(&pool)
    .await
    .expect("seed room");

    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("clean roombookings");

    let owner = make_user(owner_id, UserRole::Student);
    let other = make_user(other_id, UserRole::Student);
    let admin = make_user("SM_ADMIN_1", UserRole::Admin);
    let now = now_myt();

    // 1. Create Upcoming booking -> valid owner update -> forbidden non-owner update -> valid admin override
    let b1 = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some(owner_id.to_string()),
            staff_id: None,
            start: now + Duration::minutes(5),
            end: now + Duration::minutes(65),
            purpose: "Initial".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create b1");
    assert_eq!(b1.rbook_status, BookingStatus::Upcoming);

    let upd_other = update_room_booking(
        &pool,
        b1.rbook_id,
        &other,
        UpdateBookingInput {
            room_id: None,
            start: None,
            end: None,
            purpose: Some("Hijack".to_string()),
            add_detail: None,
        },
    )
    .await;
    assert!(matches!(upd_other, Err(AppError::Forbidden(_))));

    let upd_admin = update_room_booking(
        &pool,
        b1.rbook_id,
        &admin,
        UpdateBookingInput {
            room_id: None,
            start: None,
            end: None,
            purpose: Some("Admin override".to_string()),
            add_detail: None,
        },
    )
    .await
    .expect("admin update");
    assert_eq!(upd_admin.purpose, "Admin override");

    // 2. QR lifecycle table on b1
    let issue_other = issue_qr_token(&pool, BookingType::Room, b1.rbook_id, &other, now).await;
    assert!(matches!(issue_other, Err(AppError::Forbidden(_))));

    let issued = issue_qr_token(&pool, BookingType::Room, b1.rbook_id, &owner, now)
        .await
        .expect("issue QR");

    // Table of invalid QR redemptions before valid redemption
    let invalid_qr_cases: &[(&str, &str, Option<&str>, i64)] = &[
        ("wrong token", "bad-token-value", Some(owner_id), 0),
        ("wrong owner", &issued.token, Some(other_id), 0),
        (
            "too early (-15m before start)",
            &issued.token,
            Some(owner_id),
            -15,
        ),
        (
            "expired (+90m after now)",
            &issued.token,
            Some(owner_id),
            90,
        ),
    ];
    for (label, tok, exp_uid, minute_offset) in invalid_qr_cases {
        let res = redeem_qr_token(
            &pool,
            BookingType::Room,
            b1.rbook_id,
            tok,
            *exp_uid,
            now + Duration::minutes(*minute_offset),
        )
        .await;
        assert!(res.is_err(), "expected error for QR case: {label}");
    }

    // Valid redemption within 10-min early window -> transitions to Ongoing
    let redeemed = redeem_qr_token(
        &pool,
        BookingType::Room,
        b1.rbook_id,
        &issued.token,
        Some(owner_id),
        now,
    )
    .await
    .expect("valid QR redeem");
    assert_eq!(redeemed.status, BookingStatus::Ongoing);

    // Duplicate redemption -> Conflict
    let dup = redeem_qr_token(
        &pool,
        BookingType::Room,
        b1.rbook_id,
        &issued.token,
        Some(owner_id),
        now,
    )
    .await;
    assert!(matches!(dup, Err(AppError::Conflict(_))));

    // Updating an Ongoing booking -> Conflict (Upcoming-only)
    let upd_ongoing = update_room_booking(
        &pool,
        b1.rbook_id,
        &owner,
        UpdateBookingInput {
            room_id: None,
            start: None,
            end: None,
            purpose: Some("Too late".to_string()),
            add_detail: None,
        },
    )
    .await;
    assert!(matches!(upd_ongoing, Err(AppError::Conflict(_))));

    // 3. Cancellation after QR issuance -> redemption after cancellation must fail
    let b2 = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some(owner_id.to_string()),
            staff_id: None,
            start: now + Duration::minutes(120),
            end: now + Duration::minutes(180),
            purpose: "Cancel after QR".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create b2");

    let qr2 = issue_qr_token(&pool, BookingType::Room, b2.rbook_id, &owner, now)
        .await
        .expect("issue qr2");
    let cancelled = cancel_room_booking(&pool, b2.rbook_id, &owner)
        .await
        .expect("cancel b2");
    assert_eq!(cancelled.rbook_status, BookingStatus::Cancelled);

    let redeem_cancelled = redeem_qr_token(
        &pool,
        BookingType::Room,
        b2.rbook_id,
        &qr2.token,
        Some(owner_id),
        now + Duration::minutes(115),
    )
    .await;
    assert!(matches!(redeem_cancelled, Err(AppError::Conflict(_))));

    let issue_cancelled = issue_qr_token(&pool, BookingType::Room, b2.rbook_id, &owner, now).await;
    assert!(matches!(issue_cancelled, Err(AppError::Conflict(_))));

    // 4. Room occupancy & Maintenance preservation
    let rooms_now = list_rooms_with_status(&pool, None, now + Duration::minutes(10))
        .await
        .expect("list rooms");
    let r = rooms_now.iter().find(|r| r.room_id == room_id).unwrap();
    assert_eq!(r.room_status, RoomStatus::Occupied);

    sqlx::query(
        r#"UPDATE roomlist SET "RoomStatus" = 'Maintenance'::room_status WHERE "RoomID" = $1"#,
    )
    .bind(room_id)
    .execute(&pool)
    .await
    .expect("set maintenance");

    let rooms_maint = list_rooms_with_status(&pool, None, now + Duration::minutes(10))
        .await
        .expect("list rooms maint");
    let r_m = rooms_maint.iter().find(|r| r.room_id == room_id).unwrap();
    assert_eq!(r_m.room_status, RoomStatus::Maintenance);

    // Cleanup
    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("cleanup");
}
