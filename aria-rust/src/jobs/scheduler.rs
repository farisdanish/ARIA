use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::Duration as ChronoDuration;
use tokio::sync::watch;

use crate::{
    config::now_myt,
    error::AppError,
    jobs::queue::{JobPayload, claim_idempotency_key, enqueue_job},
    state::AppState,
};

const REMINDER_KEY_TTL_SECS: u64 = 7_200;

#[derive(sqlx::FromRow)]
struct UpcomingBookingRow {
    id: i32,
    room_id: i32,
}

#[derive(sqlx::FromRow)]
struct ExpiredGuestRow {
    #[sqlx(rename = "GuestID")]
    guest_id: String,
}

#[derive(sqlx::FromRow)]
struct GuestFaceRow {
    #[sqlx(rename = "FaceID")]
    face_id: i32,
    #[sqlx(rename = "FaceIMG")]
    face_img: Option<String>,
}

/// Delete newline-separated face image paths inside `base_dir`, rejecting any path traversal.
pub fn sanitize_and_delete_face_files(base_dir: &Path, face_img_field: &str) -> Vec<PathBuf> {
    let Ok(canonical_base) = std::fs::canonicalize(base_dir) else {
        return Vec::new();
    };

    let mut deleted = Vec::new();
    for line in face_img_field.lines() {
        let rel = line.trim();
        if rel.is_empty() {
            continue;
        }
        let candidate = canonical_base.join(rel);
        let Ok(canonical_target) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if !canonical_target.starts_with(&canonical_base) {
            tracing::warn!(
                relative_path = rel,
                "Skipping face path outside FACES_DB_PATH"
            );
            continue;
        }
        if canonical_target.is_file() {
            match std::fs::remove_file(&canonical_target) {
                Ok(()) => deleted.push(canonical_target),
                Err(err) => {
                    tracing::warn!(path = %canonical_target.display(), error = %err, "Failed to delete guest face file");
                }
            }
        }
    }
    deleted
}

/// Query upcoming room & event bookings starting within 10 minutes and deduplicate via Valkey.
pub async fn check_upcoming_bookings_once(state: &AppState) -> Result<usize, AppError> {
    let now = now_myt();
    let window_end = now + ChronoDuration::minutes(10);

    let room_rows = sqlx::query_as::<_, UpcomingBookingRow>(
        r#"
        SELECT "RBookID" AS id, "RoomID" AS room_id
        FROM roombookings
        WHERE "RBookStatus" = 'Upcoming'::booking_status
          AND "Start" >= $1
          AND "Start" <= $2
        "#,
    )
    .bind(now)
    .bind(window_end)
    .fetch_all(&state.db)
    .await?;

    let event_rows = sqlx::query_as::<_, UpcomingBookingRow>(
        r#"
        SELECT "EBookID" AS id, "RoomID" AS room_id
        FROM eventbookings
        WHERE "EbookStatus" = 'Upcoming'::booking_status
          AND "Start" >= $1
          AND "Start" <= $2
        "#,
    )
    .bind(now)
    .bind(window_end)
    .fetch_all(&state.db)
    .await?;

    let mut notified = 0usize;

    for row in room_rows {
        let key = format!("aria:notified:room:{}", row.id);
        if claim_idempotency_key(&state.valkey, &key, REMINDER_KEY_TTL_SECS).await? {
            let job = JobPayload::AccessEventNotify {
                room_id: row.room_id,
                actor_id: None,
                granted: true,
                event_key: format!("upcoming-room-{}", row.id),
            };
            let _ = enqueue_job(&state.valkey, &job).await?;
            notified += 1;
        }
    }

    for row in event_rows {
        let key = format!("aria:notified:event:{}", row.id);
        if claim_idempotency_key(&state.valkey, &key, REMINDER_KEY_TTL_SECS).await? {
            let job = JobPayload::AccessEventNotify {
                room_id: row.room_id,
                actor_id: None,
                granted: true,
                event_key: format!("upcoming-event-{}", row.id),
            };
            let _ = enqueue_job(&state.valkey, &job).await?;
            notified += 1;
        }
    }

    Ok(notified)
}

/// Transition elapsed `Upcoming` and `Ongoing` room and event bookings to `Completed` once `End < now_myt()`.
pub async fn complete_elapsed_bookings_once(state: &AppState) -> Result<u64, AppError> {
    let now = now_myt();
    let rb = sqlx::query(
        r#"
        UPDATE roombookings
        SET "RBookStatus" = 'Completed'::booking_status
        WHERE "RBookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
          AND "End" < $1
        "#,
    )
    .bind(now)
    .execute(&state.db)
    .await?;

    let eb = sqlx::query(
        r#"
        UPDATE eventbookings
        SET "EbookStatus" = 'Completed'::booking_status
        WHERE "EbookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
          AND "End" < $1
        "#,
    )
    .bind(now)
    .execute(&state.db)
    .await?;

    Ok(rb.rows_affected() + eb.rows_affected())
}

/// Remove expired guest accounts and their registered face rows + safe image files.
pub async fn cleanup_expired_guests_once(state: &AppState) -> Result<usize, AppError> {
    let mut tx = state.db.begin().await?;

    let now = now_myt();
    let guests = sqlx::query_as::<_, ExpiredGuestRow>(
        r#"
        SELECT "GuestID"
        FROM guest_user
        WHERE "ExpiresAt" IS NULL
           OR "ExpiresAt" < $1
           OR "Status" = 'expired'::guest_user_status
        "#,
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;

    let base_dir = Path::new(&state.config.faces_db_path);
    let mut removed_guests = 0usize;
    let mut files_to_delete: Vec<String> = Vec::new();

    for guest in guests {
        let faces = sqlx::query_as::<_, GuestFaceRow>(
            r#"
            SELECT "FaceID", "FaceIMG"
            FROM registeredfaces
            WHERE "GuestID" = $1
            "#,
        )
        .bind(&guest.guest_id)
        .fetch_all(&mut *tx)
        .await?;

        for face in faces {
            if let Some(img_field) = face.face_img {
                files_to_delete.push(img_field);
            }
            sqlx::query(r#"DELETE FROM registeredfaces WHERE "FaceID" = $1"#)
                .bind(face.face_id)
                .execute(&mut *tx)
                .await?;
        }

        sqlx::query(r#"DELETE FROM guest_user WHERE "GuestID" = $1"#)
            .bind(&guest.guest_id)
            .execute(&mut *tx)
            .await?;
        removed_guests += 1;
    }

    tx.commit().await?;

    for img_field in &files_to_delete {
        let _ = sanitize_and_delete_face_files(base_dir, img_field);
    }

    Ok(removed_guests)
}

pub async fn run_scheduler_loop(state: AppState, mut shutdown_rx: watch::Receiver<bool>) {
    let mut booking_tick = tokio::time::interval(Duration::from_secs(60));
    let mut cleanup_tick = tokio::time::interval(Duration::from_secs(3_600));

    loop {
        tokio::select! {
            _ = booking_tick.tick() => {
                if let Err(err) = check_upcoming_bookings_once(&state).await {
                    tracing::warn!(error = %err, "Upcoming booking reminder tick failed");
                }
                if let Err(err) = complete_elapsed_bookings_once(&state).await {
                    tracing::warn!(error = %err, "Elapsed booking completion tick failed");
                }
            }
            _ = cleanup_tick.tick() => {
                if let Err(err) = cleanup_expired_guests_once(&state).await {
                    tracing::warn!(error = %err, "Hourly guest cleanup tick failed");
                }
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    tracing::info!("Background scheduler shutting down");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_delete_blocks_path_traversal() {
        let root = std::env::temp_dir().join(format!("aria_guest_test_{}", std::process::id()));
        let faces_dir = root.join("faces");
        let _ = std::fs::create_dir_all(&faces_dir);

        let inside_file = faces_dir.join("guest1.jpg");
        let outside_file = root.join("secret.txt");
        std::fs::write(&inside_file, b"img").expect("write inside file");
        std::fs::write(&outside_file, b"secret").expect("write outside file");

        let deleted = sanitize_and_delete_face_files(&faces_dir, "guest1.jpg\n../secret.txt\n");
        assert_eq!(deleted.len(), 1);
        assert!(!inside_file.exists());
        assert!(outside_file.exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
