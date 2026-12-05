use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::{
    domain::access_log::{
        CreateAccessLogInput, RoomAccessLog, create_access_log, list_access_logs,
    },
    error::AppError,
    jobs::queue::{DEFAULT_IDEMPOTENCY_TTL_SECS, JobPayload, claim_idempotency_key, enqueue_job},
    middleware::auth::{AdminUser, DeviceAuth},
    state::AppState,
};

pub async fn create_log(
    State(state): State<AppState>,
    _device: DeviceAuth,
    headers: HeaderMap,
    Json(payload): Json<CreateAccessLogInput>,
) -> Result<Response, AppError> {
    if let Some(idemp_val) = headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let key = format!("aria:idemp:accesslog:{idemp_val}");
        let claimed =
            claim_idempotency_key(&state.valkey, &key, DEFAULT_IDEMPOTENCY_TTL_SECS).await?;
        if !claimed {
            return Ok((
                StatusCode::OK,
                Json(json!({ "status": "duplicate", "idempotency_key": idemp_val })),
            )
                .into_response());
        }
    }

    let log = create_access_log(&state.db, payload).await?;

    let actor_id = log.stud_id.clone().or_else(|| log.staff_id.clone());
    let job = JobPayload::AccessEventNotify {
        room_id: log.room_id,
        actor_id,
        granted: log.status == 1,
        event_key: format!("accesslog-{}", log.rma_id),
    };
    if let Err(err) = enqueue_job(&state.valkey, &job).await {
        tracing::warn!(error = %err, rma_id = log.rma_id, "Failed to enqueue access log notification job");
    }

    Ok((StatusCode::CREATED, Json(log)).into_response())
}

pub async fn list_logs(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<RoomAccessLog>>, AppError> {
    let logs = list_access_logs(&state.db).await?;
    Ok(Json(logs))
}
