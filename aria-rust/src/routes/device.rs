use std::time::Duration;

use axum::{
    Json,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    domain::{
        access_log::{CreateAccessLogInput, DeviceAccessEventInput, create_access_log},
        booking::BookingStatus,
        room::RoomStatus,
    },
    error::AppError,
    jobs::queue::{DEFAULT_IDEMPOTENCY_TTL_SECS, JobPayload, claim_idempotency_key, enqueue_job},
    middleware::auth::{DeviceAuth, SessionOrDevice},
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

    let log = create_access_log(
        &state.db,
        CreateAccessLogInput {
            room_id: payload.room_id,
            stud_id: payload.stud_id,
            staff_id: payload.staff_id,
            status: payload.status,
            timestamp: payload.timestamp,
        },
    )
    .await?;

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

    let body = resp.json::<Value>().await.map_err(|err| {
        state.metrics.record_ml("error");
        AppError::BadGateway(format!("invalid ML service response: {err}"))
    })?;

    state.metrics.record_ml("ok");
    Ok(Json(body))
}
