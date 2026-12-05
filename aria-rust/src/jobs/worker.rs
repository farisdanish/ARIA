use std::time::Duration;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    transport::smtp::authentication::Credentials,
};
use redis::streams::{StreamAutoClaimOptions, StreamAutoClaimReply, StreamId, StreamReadOptions, StreamReadReply};
use tokio::sync::watch;

use crate::{
    config::{AppConfig, now_myt},
    error::AppError,
    jobs::queue::{
        CONSUMER_GROUP, DLQ_STREAM, JobPayload, MAIN_STREAM, MAX_RETRIES, claim_idempotency_key,
        ensure_consumer_group,
    },
    state::AppState,
};

const DELIVERY_DEDUP_TTL_SECS: u64 = 86_400;

pub async fn send_email_job(
    cfg: &AppConfig,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), AppError> {
    let Some(host) = cfg.smtp_host.as_deref() else {
        tracing::info!(
            to = to,
            subject = subject,
            "SMTP_HOST not configured; logged email job to structured sink"
        );
        return Ok(());
    };

    let from_mailbox = cfg
        .smtp_from
        .parse()
        .map_err(|e| AppError::Internal(format!("invalid smtp_from address: {e}")))?;
    let to_mailbox = to
        .parse()
        .map_err(|e| AppError::Validation(format!("invalid recipient email: {e}")))?;

    let email = Message::builder()
        .from(from_mailbox)
        .to(to_mailbox)
        .subject(subject)
        .body(body.to_string())
        .map_err(|e| AppError::Internal(format!("failed to build email message: {e}")))?;

    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)
        .map_err(|e| AppError::Internal(format!("invalid SMTP relay host: {e}")))?
        .port(cfg.smtp_port);

    if let (Some(user), Some(pass)) = (cfg.smtp_user.as_deref(), cfg.smtp_pass.as_deref()) {
        builder = builder.credentials(Credentials::new(user.to_string(), pass.to_string()));
    }

    let mailer = builder.build();
    mailer
        .send(email)
        .await
        .map_err(|e| AppError::Internal(format!("SMTP send failed: {e}")))?;

    Ok(())
}

pub async fn process_job(state: &AppState, payload: &JobPayload) -> Result<(), AppError> {
    let kind = payload.kind_name();
    let result = match payload {
        JobPayload::SendEmail {
            to, subject, body, ..
        } => send_email_job(&state.config, to, subject, body).await,
        JobPayload::AccessEventNotify {
            room_id,
            actor_id,
            granted,
            event_key,
        } => {
            if *granted && let Some(uid) = actor_id.as_deref() {
                let room_name: Option<String> =
                    sqlx::query_scalar(r#"SELECT "RoomName" FROM roomlist WHERE "RoomID" = $1"#)
                        .bind(*room_id)
                        .fetch_optional(&state.db)
                        .await?;

                let user_info: Option<(String, String)> = sqlx::query_as(
                    r#"SELECT "StudName", "StudEmail" FROM student WHERE "StudID" = $1"#,
                )
                .bind(uid)
                .fetch_optional(&state.db)
                .await?
                .or(sqlx::query_as(
                    r#"SELECT "StaffName", "StaffEmail" FROM staff WHERE "StaffID" = $1"#,
                )
                .bind(uid)
                .fetch_optional(&state.db)
                .await?);

                if let (Some(room_name), Some((user_name, email))) = (room_name, user_info) {
                    let ts = now_myt().format("%Y-%m-%d %H:%M:%S");
                    let subject = format!("Room Access Notification at {room_name} Issued");
                    let body = format!(
                        "You ({user_name}) have just been cleared to enter room: {room_name} at {ts}"
                    );
                    send_email_job(&state.config, &email, &subject, &body).await?;
                }
            }

            tracing::info!(
                room_id = room_id,
                actor_id = ?actor_id,
                granted = granted,
                event_key = event_key,
                "Processed access event notification job"
            );
            Ok(())
        }
    };

    match &result {
        Ok(()) => state.metrics.record_job(kind, "ok"),
        Err(_) => state.metrics.record_job(kind, "error"),
    }

    result
}

async fn process_stream_entry(
    state: &AppState,
    conn: &mut redis::aio::MultiplexedConnection,
    entry: &StreamId,
) {
    let raw_payload: Option<String> = entry.get("payload");
    let attempts: u32 = entry.get("attempts").unwrap_or(0);
    let mut should_ack = true;

    if let Some(json) = raw_payload {
        match serde_json::from_str::<JobPayload>(&json) {
            Ok(job) => {
                let dedup_key = match &job {
                    JobPayload::AccessEventNotify { event_key, .. } => {
                        Some(format!("aria:delivered:{event_key}"))
                    }
                    _ => None,
                };

                let already_delivered = if let Some(ref key) = dedup_key {
                    !claim_idempotency_key(&state.valkey, key, DELIVERY_DEDUP_TTL_SECS)
                        .await
                        .unwrap_or(true)
                } else {
                    false
                };

                if !already_delivered
                    && let Err(err) = process_job(state, &job).await
                {
                    let next_attempts = attempts + 1;
                    let xadd_res: redis::RedisResult<String> = if next_attempts >= MAX_RETRIES {
                        tracing::error!(
                            entry_id = %entry.id,
                            error = %err,
                            "Moving job to DLQ after max retries"
                        );
                        redis::cmd("XADD")
                            .arg(DLQ_STREAM)
                            .arg("*")
                            .arg("payload")
                            .arg(&json)
                            .arg("error")
                            .arg(err.to_string())
                            .query_async(conn)
                            .await
                    } else {
                        let backoff_ms = 250u64.saturating_mul(1u64 << next_attempts.min(4));
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        tracing::warn!(
                            entry_id = %entry.id,
                            attempt = next_attempts,
                            error = %err,
                            "Re-enqueueing failed job for retry"
                        );
                        redis::cmd("XADD")
                            .arg(MAIN_STREAM)
                            .arg("*")
                            .arg("payload")
                            .arg(&json)
                            .arg("attempts")
                            .arg(next_attempts)
                            .query_async(conn)
                            .await
                    };

                    if let Err(xadd_err) = xadd_res {
                        tracing::error!(
                            entry_id = %entry.id,
                            error = %xadd_err,
                            "Failed to XADD retry/DLQ entry; leaving in PEL without XACK"
                        );
                        should_ack = false;
                    }
                }
            }
            Err(err) => {
                tracing::error!(
                    entry_id = %entry.id,
                    error = %err,
                    "Malformed job payload; moving to DLQ"
                );
                let xadd_res: redis::RedisResult<String> = redis::cmd("XADD")
                    .arg(DLQ_STREAM)
                    .arg("*")
                    .arg("payload")
                    .arg(&json)
                    .arg("error")
                    .arg(err.to_string())
                    .query_async(conn)
                    .await;
                if let Err(xadd_err) = xadd_res {
                    tracing::error!(
                        entry_id = %entry.id,
                        error = %xadd_err,
                        "Failed to XADD malformed payload to DLQ; skipping XACK"
                    );
                    should_ack = false;
                }
            }
        }
    }

    if should_ack {
        let _: redis::RedisResult<i64> = redis::cmd("XACK")
            .arg(MAIN_STREAM)
            .arg(CONSUMER_GROUP)
            .arg(&entry.id)
            .query_async(conn)
            .await;
    }
}

/// Recover orphaned pending entries from crashed workers via `XAUTOCLAIM` and process them.
pub async fn recover_pending_entries_once(
    state: &AppState,
    consumer_name: &str,
    min_idle_ms: u64,
) -> Result<usize, AppError> {
    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;

    let opts = StreamAutoClaimOptions::default().count(10);
    let reply: StreamAutoClaimReply = redis::AsyncCommands::xautoclaim_options(
        &mut conn,
        MAIN_STREAM,
        CONSUMER_GROUP,
        consumer_name,
        min_idle_ms,
        "0-0",
        opts,
    )
    .await
    .map_err(|e| AppError::Internal(format!("valkey xautoclaim: {e}")))?;

    let count = reply.claimed.len();
    for entry in &reply.claimed {
        process_stream_entry(state, &mut conn, entry).await;
    }
    Ok(count)
}

pub async fn run_worker_loop(state: AppState, mut shutdown_rx: watch::Receiver<bool>) {
    if let Err(err) = ensure_consumer_group(&state.valkey).await {
        tracing::warn!(error = %err, "Failed to initialize Valkey consumer group on startup");
    }

    let consumer_name = format!("worker-{}", std::process::id());
    let opts = StreamReadOptions::default()
        .group(CONSUMER_GROUP, &consumer_name)
        .count(10)
        .block(1000);
    let mut ticks: u64 = 0;

    loop {
        if *shutdown_rx.borrow() {
            tracing::info!("Background job worker shutting down");
            break;
        }

        if ticks.is_multiple_of(15)
            && let Err(err) = recover_pending_entries_once(&state, &consumer_name, 30_000).await
        {
            tracing::warn!(error = %err, "PEL recovery via XAUTOCLAIM failed");
        }
        ticks = ticks.wrapping_add(1);

        let Ok(mut conn) = state.valkey.get_multiplexed_async_connection().await else {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => continue,
                _ = shutdown_rx.changed() => break,
            }
        };

        let read_res: redis::RedisResult<StreamReadReply> =
            redis::AsyncCommands::xread_options(&mut conn, &[MAIN_STREAM], &[">"], &opts).await;

        let Ok(reply) = read_res else {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
                _ = shutdown_rx.changed() => break,
            }
        };

        for stream_key in reply.keys {
            for entry in stream_key.ids {
                process_stream_entry(&state, &mut conn, &entry).await;
            }
        }
    }
}
