use std::env;

use aria_rust::{
    config::now_myt,
    domain::{
        auth::{AccountStatus, AuthenticatedUser, UserRole},
        booking::{BookingStatus, CreateRoomBookingInput, create_room_booking},
        qr::{BookingType, issue_qr_token, redeem_qr_token},
    },
};
use chrono::Duration;
use sqlx::PgPool;
use tokio::task::JoinSet;

async fn connect_test_pg() -> Option<PgPool> {
    let url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    Some(PgPool::connect(&url).await.expect("connect to Postgres"))
}

#[tokio::test]
async fn qr_redemption_race_allows_only_one_winner() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!("SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run QR Postgres tests");
        return;
    };

    let stud_id = "QR_RACE_STUD_1";
    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");
    sqlx::query(
        r#"
        INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
        VALUES ($1, $2, 'QR Student', 'qr@aria.test', '0123456789', 'Approved'::account_status)
        ON CONFLICT ("StudID") DO UPDATE SET "AccountStatus" = 'Approved'::account_status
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
        VALUES ('QR Race Lab', 'Available'::room_status)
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

    let now = now_myt();
    let booking = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some(stud_id.to_string()),
            staff_id: None,
            start: now + Duration::minutes(5),
            end: now + Duration::minutes(65),
            purpose: "QR race test".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create booking");

    let actor = AuthenticatedUser {
        user_id: stud_id.to_string(),
        name: "QR Student".to_string(),
        email: "qr@aria.test".to_string(),
        role: UserRole::Student,
        account_status: AccountStatus::Approved,
    };

    let issued = issue_qr_token(&pool, BookingType::Room, booking.rbook_id, &actor, now)
        .await
        .expect("issue QR token");

    // Wrong owner rejected before redemption.
    let wrong_owner = redeem_qr_token(
        &pool,
        BookingType::Room,
        booking.rbook_id,
        &issued.token,
        Some("OTHER_STUD"),
        now,
    )
    .await;
    assert!(wrong_owner.is_err());

    // 2 simultaneous valid redemptions -> exactly 1 succeeds, 1 conflicts.
    let mut set = JoinSet::new();
    for _ in 0..2 {
        let pool_clone = pool.clone();
        let token_clone = issued.token.clone();
        let b_id = booking.rbook_id;
        set.spawn(async move {
            redeem_qr_token(
                &pool_clone,
                BookingType::Room,
                b_id,
                &token_clone,
                Some(stud_id),
                now,
            )
            .await
        });
    }

    let mut ok_count = 0usize;
    let mut err_count = 0usize;
    while let Some(res) = set.join_next().await {
        match res.expect("task panicked") {
            Ok(redeemed) => {
                assert_eq!(redeemed.status, BookingStatus::Ongoing);
                ok_count += 1;
            }
            Err(_) => err_count += 1,
        }
    }

    assert_eq!(ok_count, 1, "exactly one QR redemption must succeed");
    assert_eq!(err_count, 1, "second concurrent QR redemption must fail");

    sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(booking.rbook_id)
        .execute(&pool)
        .await
        .expect("cleanup");
}
