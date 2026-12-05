use std::{env, time::Duration};

use aria_rust::{
    config::{AppConfig, now_myt},
    domain::booking::{CreateRoomBookingInput, create_room_booking},
    jobs::{
        queue::{
            CONSUMER_GROUP, DLQ_STREAM, JobPayload, MAIN_STREAM, enqueue_job, ensure_consumer_group,
        },
        scheduler::check_upcoming_bookings_once,
        worker::run_worker_loop,
    },
    state::AppState,
};
use chrono::Duration as ChronoDuration;
use redis::streams::{StreamReadOptions, StreamReadReply};
use sqlx::PgPool;
use tokio::sync::watch;

async fn connect_live() -> Option<(PgPool, redis::Client, AppState)> {
    let db_url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    let valkey_url =
        env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/0".to_string());
    let db = PgPool::connect(&db_url).await.ok()?;
    let valkey = redis::Client::open(valkey_url.as_str()).ok()?;
    let mut conn = valkey.get_multiplexed_async_connection().await.ok()?;
    let _: String = redis::cmd("PING").query_async(&mut conn).await.ok()?;

    let cfg = AppConfig {
        database_url: db_url,
        valkey_url,
        ..AppConfig::default()
    };
    let state = AppState::from_config(db.clone(), valkey.clone(), cfg);
    Some((db, valkey, state))
}

#[tokio::test]
async fn worker_crash_before_ack_leaves_orphaned_pel_entry() {
    let Some((_db, valkey, state)) = connect_live().await else {
        eprintln!("SKIPPING: live PostgreSQL + Valkey required");
        return;
    };

    ensure_consumer_group(&valkey).await.expect("ensure group");
    let unique_key = format!(
        "crash-pel-{}",
        now_myt().and_utc().timestamp_nanos_opt().unwrap_or(0)
    );
    let job = JobPayload::SendEmail {
        to: "crash@aria.test".to_string(),
        subject: "Crash test".to_string(),
        body: "Simulated crash before XACK".to_string(),
        idempotency_key: unique_key.clone(),
    };
    let enqueued = enqueue_job(&valkey, &job).await.expect("enqueue");
    assert!(enqueued);

    // Simulate worker-1 reading the message and crashing before XACK
    let mut conn = valkey.get_multiplexed_async_connection().await.unwrap();
    let opts = StreamReadOptions::default()
        .group(CONSUMER_GROUP, "crashed-worker-sim")
        .count(10);
    let reply: StreamReadReply =
        redis::AsyncCommands::xread_options(&mut conn, &[MAIN_STREAM], &[">"], &opts)
            .await
            .expect("xreadgroup");
    let crashed_ids: Vec<String> = reply
        .keys
        .into_iter()
        .flat_map(|k| k.ids.into_iter().map(|e| e.id))
        .collect();
    assert!(
        !crashed_ids.is_empty(),
        "expected at least one message read by crashed worker"
    );

    // Start a fresh worker loop (simulating restart with new consumer name)
    let (tx, rx) = watch::channel(false);
    let worker_handle = tokio::spawn(run_worker_loop(state, rx));
    tokio::time::sleep(Duration::from_millis(600)).await;
    let _ = tx.send(true);
    let _ = worker_handle.await;

    // Verify XPENDING still holds the crashed worker's unacknowledged entry (reproduces PEL gap)
    let pending: redis::Value = redis::cmd("XPENDING")
        .arg(MAIN_STREAM)
        .arg(CONSUMER_GROUP)
        .query_async(&mut conn)
        .await
        .expect("xpending");
    let pending_debug = format!("{pending:?}");
    assert!(
        pending_debug.contains("crashed-worker-sim"),
        "expected orphaned PEL entry for crashed-worker-sim, got: {pending_debug}"
    );

    // Clean up test entries from PEL
    for id in crashed_ids {
        let _: redis::RedisResult<i64> = redis::cmd("XACK")
            .arg(MAIN_STREAM)
            .arg(CONSUMER_GROUP)
            .arg(&id)
            .query_async(&mut conn)
            .await;
    }
}

#[tokio::test]
async fn scheduler_reminders_are_idempotent_across_concurrent_workers_and_restart() {
    let Some((pool, valkey, state)) = connect_live().await else {
        eprintln!("SKIPPING: live PostgreSQL + Valkey required");
        return;
    };

    let stud_id = "RESIL_STUD_1";
    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");
    sqlx::query(
        r#"
        INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
        VALUES ($1, $2, 'Resilience Student', 'resil@aria.test', '0123456789', 'Approved'::account_status)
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
        VALUES ('Resilience Audit Lab', 'Available'::room_status)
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
        .expect("clean bookings");

    let now = now_myt();
    let booking = create_room_booking(
        &pool,
        CreateRoomBookingInput {
            room_id,
            stud_id: Some(stud_id.to_string()),
            staff_id: None,
            start: now + ChronoDuration::minutes(5),
            end: now + ChronoDuration::minutes(65),
            purpose: "Reminder resilience test".to_string(),
            checkin_method: Some("QR".to_string()),
        },
    )
    .await
    .expect("create booking");

    // Clear any prior reminder key for this booking
    let mut conn = valkey.get_multiplexed_async_connection().await.unwrap();
    let rem_key = format!("aria:notified:room:{}", booking.rbook_id);
    let _: redis::RedisResult<i64> = redis::cmd("DEL").arg(&rem_key).query_async(&mut conn).await;

    // Run 2 concurrent scheduler ticks + 1 post-restart tick
    let (r1, r2) = tokio::join!(
        check_upcoming_bookings_once(&state),
        check_upcoming_bookings_once(&state),
    );
    let r3 = check_upcoming_bookings_once(&state).await;

    let total = r1.expect("tick 1") + r2.expect("tick 2") + r3.expect("tick 3");
    assert_eq!(
        total, 1,
        "expected exactly 1 reminder across concurrent + restart ticks"
    );

    // Cleanup
    sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(booking.rbook_id)
        .execute(&pool)
        .await
        .expect("cleanup booking");
}

#[tokio::test]
async fn malformed_job_moves_to_dlq_and_is_acknowledged() {
    let Some((_db, valkey, state)) = connect_live().await else {
        eprintln!("SKIPPING: live PostgreSQL + Valkey required");
        return;
    };

    ensure_consumer_group(&valkey).await.expect("ensure group");
    let mut conn = valkey.get_multiplexed_async_connection().await.unwrap();
    let dlq_before: i64 = redis::cmd("XLEN")
        .arg(DLQ_STREAM)
        .query_async(&mut conn)
        .await
        .unwrap_or(0);

    let _: String = redis::cmd("XADD")
        .arg(MAIN_STREAM)
        .arg("*")
        .arg("payload")
        .arg("{not-valid-json")
        .arg("attempts")
        .arg(0u32)
        .query_async(&mut conn)
        .await
        .expect("xadd malformed");

    let (tx, rx) = watch::channel(false);
    let worker_handle = tokio::spawn(run_worker_loop(state, rx));
    tokio::time::sleep(Duration::from_millis(600)).await;
    let _ = tx.send(true);
    let _ = worker_handle.await;

    let dlq_after: i64 = redis::cmd("XLEN")
        .arg(DLQ_STREAM)
        .query_async(&mut conn)
        .await
        .unwrap_or(0);
    assert!(
        dlq_after > dlq_before,
        "expected malformed job to be moved to DLQ"
    );
}
