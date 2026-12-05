use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{Duration as ChronoDuration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    config::now_myt,
    domain::{
        access_log::{DeviceAccessEventInput, RoomAccessLog},
        booking::BookingStatus,
        room::RoomStatus,
    },
    error::AppError,
    jobs::queue::{DEFAULT_IDEMPOTENCY_TTL_SECS, JobPayload, claim_idempotency_key, enqueue_job},
    middleware::auth::{AdminUser, DeviceAuth, SessionOrDevice},
    state::AppState,
};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct DeviceRoomItem {
    #[serde(rename = "RoomID")]
    #[sqlx(rename = "RoomID")]
    pub room_id: i32,
    #[serde(rename = "RoomName")]
    #[sqlx(rename = "RoomName")]
    pub room_name: String,
    #[serde(rename = "roomIMG")]
    #[sqlx(rename = "roomIMG")]
    pub room_img: Option<String>,
    #[serde(rename = "RoomInfo")]
    #[sqlx(rename = "RoomInfo")]
    pub room_info: Option<String>,
    #[serde(rename = "RoomType")]
    #[sqlx(rename = "RoomType")]
    pub room_type: Option<String>,
    #[serde(rename = "RoomStatus")]
    #[sqlx(rename = "RoomStatus")]
    pub room_status: RoomStatus,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct DeviceBookingItem {
    #[serde(rename = "RBookID")]
    #[sqlx(rename = "RBookID")]
    pub rbook_id: i32,
    #[serde(rename = "RoomID")]
    #[sqlx(rename = "RoomID")]
    pub room_id: i32,
    #[serde(rename = "StudID")]
    #[sqlx(rename = "StudID")]
    pub stud_id: Option<String>,
    #[serde(rename = "StaffID")]
    #[sqlx(rename = "StaffID")]
    pub staff_id: Option<String>,
    #[serde(rename = "Start")]
    #[sqlx(rename = "Start")]
    pub start: NaiveDateTime,
    #[serde(rename = "End")]
    #[sqlx(rename = "End")]
    pub end: NaiveDateTime,
    #[serde(rename = "Purpose")]
    #[sqlx(rename = "Purpose")]
    pub purpose: Option<String>,
    #[serde(rename = "RBookStatus")]
    #[sqlx(rename = "RBookStatus")]
    pub rbook_status: BookingStatus,
}

#[derive(Debug, Deserialize)]
pub struct RecognizeFrameInput {
    pub image: String,
}

pub async fn get_roomlist(
    State(state): State<AppState>,
    _device: DeviceAuth,
) -> Result<Json<Vec<DeviceRoomItem>>, AppError> {
    let rooms = sqlx::query_as::<_, DeviceRoomItem>(
        r#"
        SELECT "RoomID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus"
        FROM roomlist
        ORDER BY "RoomID" ASC
        "#,
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rooms))
}

pub async fn get_rbooklists(
    State(state): State<AppState>,
    _device: DeviceAuth,
) -> Result<Json<Vec<DeviceBookingItem>>, AppError> {
    let bookings = sqlx::query_as::<_, DeviceBookingItem>(
        r#"
        SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus"
        FROM roombookings
        ORDER BY "Start" DESC
        "#,
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(bookings))
}

async fn serve_binary_asset(path: &str, filename: &str) -> Result<Response, AppError> {
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|_| AppError::NotFound(format!("asset not found: {filename}")))?;

    let disposition = format!("attachment; filename=\"{filename}\"");
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(val) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, val);
    }

    Ok((StatusCode::OK, headers, bytes).into_response())
}

pub async fn get_faces_db(
    State(state): State<AppState>,
    _device: DeviceAuth,
) -> Result<Response, AppError> {
    serve_binary_asset(&state.config.faces_db_file, "registered-faces-db.npz").await
}

pub async fn get_faces_embeds(
    State(state): State<AppState>,
    _device: DeviceAuth,
) -> Result<Response, AppError> {
    serve_binary_asset(
        &state.config.faces_embeds_file,
        "registered-faces-db-embeddings.npz",
    )
    .await
}

pub async fn post_device_access_event(
    State(state): State<AppState>,
    _device: DeviceAuth,
    Json(payload): Json<DeviceAccessEventInput>,
) -> Result<Response, AppError> {
    let event_id = payload.event_id.trim();
    if event_id.is_empty() {
        return Err(AppError::Validation("event_id is required".to_string()));
    }

    if payload.status != 0 && payload.status != 1 {
        return Err(AppError::Validation(
            "status must be 0 (denied) or 1 (granted)".to_string(),
        ));
    }

    let idemp_key = format!("aria:idemp:device_event:{event_id}");
    let claimed =
        claim_idempotency_key(&state.valkey, &idemp_key, DEFAULT_IDEMPOTENCY_TTL_SECS).await?;
    if !claimed {
        return Ok((
            StatusCode::OK,
            Json(json!({ "status": "duplicate", "event_id": event_id })),
        )
            .into_response());
    }

    let now = now_myt();
    let timestamp = payload.timestamp.unwrap_or(now);
    let mut tx = state.db.begin().await?;

    if payload.status == 1
        && let Some(actor_id) = payload.stud_id.as_deref().or(payload.staff_id.as_deref())
    {
        let rb_updated = sqlx::query(
            r#"
            UPDATE roombookings
            SET "RBookStatus" = 'Ongoing'::booking_status
            WHERE "RBookID" = (
                SELECT "RBookID"
                FROM roombookings
                WHERE "RoomID" = $1
                  AND ("StudID" = $2 OR "StaffID" = $2)
                  AND "RBookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
                  AND "Start" <= $3
                  AND "End" > $3
                ORDER BY "Start" ASC
                LIMIT 1
                FOR UPDATE
            )
            "#,
        )
        .bind(payload.room_id)
        .bind(actor_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        if rb_updated.rows_affected() == 0 {
            let _ = sqlx::query(
                r#"
                UPDATE eventbookings
                SET "EbookStatus" = 'Ongoing'::booking_status
                WHERE "EBookID" = (
                    SELECT "EBookID"
                    FROM eventbookings
                    WHERE "RoomID" = $1
                      AND ("StudID" = $2 OR "StaffID" = $2)
                      AND "EbookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
                      AND "Start" <= $3
                      AND "End" > $3
                    ORDER BY "Start" ASC
                    LIMIT 1
                    FOR UPDATE
                )
                "#,
            )
            .bind(payload.room_id)
            .bind(actor_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
    }

    let log = sqlx::query_as::<_, RoomAccessLog>(
        r#"
        INSERT INTO roomaccesslog ("RoomID", "StudID", "StaffID", "Status", "Timestamp")
        VALUES ($1, $2, $3, $4, $5)
        RETURNING "rmaID", "RoomID", "StudID", "StaffID", "Status", "Timestamp"
        "#,
    )
    .bind(payload.room_id)
    .bind(payload.stud_id)
    .bind(payload.staff_id)
    .bind(payload.status)
    .bind(timestamp)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    let actor_id = log.stud_id.clone().or_else(|| log.staff_id.clone());
    let job = JobPayload::AccessEventNotify {
        room_id: log.room_id,
        actor_id,
        granted: log.status == 1,
        event_key: event_id.to_string(),
    };
    let _ = enqueue_job(&state.valkey, &job).await;

    Ok((StatusCode::CREATED, Json(log)).into_response())
}

pub async fn recognize_frame(
    State(state): State<AppState>,
    _auth: SessionOrDevice,
    Json(payload): Json<RecognizeFrameInput>,
) -> Result<Json<Value>, AppError> {
    if payload.image.trim().is_empty() {
        return Err(AppError::Validation(
            "image payload is required".to_string(),
        ));
    }

    let endpoint = format!(
        "{}/ml/recognize",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let timeout = Duration::from_millis(state.config.ml_timeout_ms);

    let resp = state
        .http_client
        .post(&endpoint)
        .timeout(timeout)
        .json(&json!({ "image": payload.image }))
        .send()
        .await
        .map_err(|err| {
            if err.is_timeout() {
                state.metrics.record_ml("timeout");
                AppError::GatewayTimeout("face recognition service timed out".to_string())
            } else {
                state.metrics.record_ml("error");
                AppError::BadGateway(format!("face recognition service unreachable: {err}"))
            }
        })?;

    if !resp.status().is_success() {
        state.metrics.record_ml("error");
        return Err(AppError::BadGateway(format!(
            "face recognition service returned {}",
            resp.status()
        )));
    }

    let mut body = resp.json::<Value>().await.map_err(|err| {
        state.metrics.record_ml("error");
        AppError::BadGateway(format!("invalid ML service response: {err}"))
    })?;

    // Resolve matched StudID/StaffID to human display name when DB is reachable.
    if body.get("access").and_then(Value::as_str) == Some("granted")
        && let Some(raw_id) = body.get("identity").and_then(Value::as_str)
    {
        let query_fut = sqlx::query_scalar::<_, String>(
            r#"
            SELECT "StudName" FROM student WHERE "StudID" = $1
            UNION ALL
            SELECT "StaffName" FROM staff WHERE "StaffID" = $1
            LIMIT 1
            "#,
        )
        .bind(raw_id)
        .fetch_optional(&state.db);

        if let Ok(Ok(Some(real_name))) =
            tokio::time::timeout(Duration::from_millis(250), query_fut).await
        {
            body["identity"] = Value::String(real_name);
        }
    }

    state.metrics.record_ml("ok");
    Ok(Json(body))
}

/// Admin-only trigger to retrain face `.npz` embeddings on the isolated Python ML service.
pub async fn train_faces(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Value>, AppError> {
    let endpoint = format!(
        "{}/ml/train",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let resp = state
        .http_client
        .post(&endpoint)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|err| AppError::BadGateway(format!("ML train request failed: {err}")))?;

    if !resp.status().is_success() {
        return Err(AppError::BadGateway(format!(
            "ML train service returned {}",
            resp.status()
        )));
    }
    let body = resp
        .json::<Value>()
        .await
        .map_err(|err| AppError::BadGateway(format!("invalid ML train response: {err}")))?;
    Ok(Json(body))
}

#[derive(Debug, Serialize)]
pub struct DoorStatusResponse {
    pub room_id: i32,
    pub unlock: bool,
    pub reason: &'static str,
    pub booking_id: Option<i32>,
    pub actor_id: Option<String>,
}

/// Pure-HTTP door status endpoint for Raspberry Pi / simulator polling (replaces Redis `token_validated:*`).
pub async fn get_door_status(
    State(state): State<AppState>,
    _device: DeviceAuth,
    Path(room_id): Path<i32>,
) -> Result<Json<DoorStatusResponse>, AppError> {
    let now = now_myt();
    let recent_cutoff = now - ChronoDuration::seconds(30);

    let room_hit: Option<(i32, Option<String>, Option<String>)> = sqlx::query_as(
        r#"
        SELECT "RBookID", "StudID", "StaffID"
        FROM roombookings
        WHERE "RoomID" = $1
          AND "RBookStatus" = 'Ongoing'::booking_status
          AND "Start" <= $2 AND "End" > $2
          AND (qr_token_redeemed_at IS NULL OR qr_token_redeemed_at >= $3)
        ORDER BY "Start" DESC
        LIMIT 1
        "#,
    )
    .bind(room_id)
    .bind(now)
    .bind(recent_cutoff)
    .fetch_optional(&state.db)
    .await?;

    if let Some((booking_id, stud_id, staff_id)) = room_hit {
        return Ok(Json(DoorStatusResponse {
            room_id,
            unlock: true,
            reason: "ongoing_room_booking",
            booking_id: Some(booking_id),
            actor_id: stud_id.or(staff_id),
        }));
    }

    let event_hit: Option<(i32, Option<String>, Option<String>)> = sqlx::query_as(
        r#"
        SELECT "EBookID", "StudID", "StaffID"
        FROM eventbookings
        WHERE "RoomID" = $1
          AND "EbookStatus" = 'Ongoing'::booking_status
          AND "Start" <= $2 AND "End" > $2
          AND (qr_token_redeemed_at IS NULL OR qr_token_redeemed_at >= $3)
        ORDER BY "Start" DESC
        LIMIT 1
        "#,
    )
    .bind(room_id)
    .bind(now)
    .bind(recent_cutoff)
    .fetch_optional(&state.db)
    .await?;

    if let Some((booking_id, stud_id, staff_id)) = event_hit {
        return Ok(Json(DoorStatusResponse {
            room_id,
            unlock: true,
            reason: "ongoing_event_booking",
            booking_id: Some(booking_id),
            actor_id: stud_id.or(staff_id),
        }));
    }

    Ok(Json(DoorStatusResponse {
        room_id,
        unlock: false,
        reason: "no_active_unlock",
        booking_id: None,
        actor_id: None,
    }))
}
