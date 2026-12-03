use std::env;

use aria_rust::domain::{
    auth::{AccountStatus, UserRole, authenticate_user},
    booking::{
        BookingStatus, CreateEventBookingInput, CreateRoomBookingInput, UpdateBookingInput,
        cancel_room_booking, create_event_booking, create_room_booking, update_room_booking,
    },
    room::{get_room_by_id, list_rooms},
};
use chrono::NaiveDate;
use sqlx::PgPool;
use tokio::task::JoinSet;

async fn connect_test_pg() -> Option<PgPool> {
    let url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    let pool = PgPool::connect(&url).await.expect("connect to Postgres");
    Some(pool)
}

#[tokio::test]
async fn concurrent_room_and_event_bookings_allow_only_one_winner() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!(
            "SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run Postgres concurrency tests"
        );
        return;
    };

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

    let rooms = list_rooms(&pool).await.expect("list rooms");
    assert!(rooms.iter().any(|r| r.room_id == room_id));
    let fetched = get_room_by_id(&pool, room_id).await.expect("get room");
    assert_eq!(fetched.room_name, room_name);

    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("clean roombookings");
    sqlx::query(r#"DELETE FROM eventbookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("clean eventbookings");

    let start = NaiveDate::from_ymd_opt(2027, 1, 15)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let end = NaiveDate::from_ymd_opt(2027, 1, 15)
        .unwrap()
        .and_hms_opt(11, 30, 0)
        .unwrap();

    // Mix 4 room bookings and 4 event bookings for the exact same room/slot.
    let mut set = JoinSet::new();
    for i in 0..4usize {
        let pool_clone = pool.clone();
        let stud = stud_id.to_string();
        set.spawn(async move {
            create_room_booking(
                &pool_clone,
                CreateRoomBookingInput {
                    room_id,
                    stud_id: Some(stud),
                    staff_id: None,
                    start,
                    end,
                    purpose: format!("Concurrent room #{i}"),
                    checkin_method: Some("QR".to_string()),
                },
            )
            .await
            .is_ok()
        });
    }
    for i in 0..4usize {
        let pool_clone = pool.clone();
        let stud = stud_id.to_string();
        set.spawn(async move {
            create_event_booking(
                &pool_clone,
                CreateEventBookingInput {
                    room_id,
                    stud_id: Some(stud),
                    staff_id: None,
                    start,
                    end,
                    purpose: format!("Concurrent event #{i}"),
                    add_detail: Some("Details".to_string()),
                    checkin_method: Some("QR".to_string()),
                },
            )
            .await
            .is_ok()
        });
    }

    let mut winners = 0usize;
    let mut conflicts = 0usize;
    while let Some(res) = set.join_next().await {
        if res.expect("task panicked") {
            winners += 1;
        } else {
            conflicts += 1;
        }
    }

    assert_eq!(winners, 1, "exactly one concurrent booking must succeed");
    assert_eq!(
        conflicts, 7,
        "all other 7 concurrent bookings must conflict"
    );

    // Verify self-excluding update and cancellation on a fresh room booking.
    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("clean roombookings");
    sqlx::query(r#"DELETE FROM eventbookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("clean eventbookings");

    let created = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some(stud_id.to_string()),
            staff_id: None,
            start,
            end,
            purpose: "Initial".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create room booking");

    let updated = update_room_booking(
        &pool,
        created.rbook_id,
        &auth_user,
        UpdateBookingInput {
            room_id: None,
            start: Some(start),
            end: Some(end),
            purpose: Some("Updated purpose".to_string()),
            add_detail: None,
        },
    )
    .await
    .expect("self-excluding update should succeed");
    assert_eq!(updated.purpose, "Updated purpose");

    let cancelled = cancel_room_booking(&pool, created.rbook_id, &auth_user)
        .await
        .expect("owner cancel should succeed");
    assert_eq!(cancelled.rbook_status, BookingStatus::Cancelled);

    // Updating a cancelled booking must fail with Conflict.
    assert!(
        update_room_booking(
            &pool,
            created.rbook_id,
            &auth_user,
            UpdateBookingInput {
                room_id: None,
                start: None,
                end: None,
                purpose: Some("Should fail".to_string()),
                add_detail: None,
            },
        )
        .await
        .is_err()
    );

    sqlx::query(r#"DELETE FROM roombookings WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("cleanup roombookings");
}
