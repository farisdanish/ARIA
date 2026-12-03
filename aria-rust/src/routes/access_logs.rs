use axum::{Json, extract::State, http::StatusCode};

use crate::{
    domain::access_log::{
        CreateAccessLogInput, RoomAccessLog, create_access_log, list_access_logs,
    },
    error::AppError,
    middleware::auth::{AdminUser, DeviceAuth},
    state::AppState,
};

pub async fn create_log(
    State(state): State<AppState>,
    _device: DeviceAuth,
    Json(payload): Json<CreateAccessLogInput>,
) -> Result<(StatusCode, Json<RoomAccessLog>), AppError> {
    let log = create_access_log(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(log)))
}

pub async fn list_logs(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<RoomAccessLog>>, AppError> {
    let logs = list_access_logs(&state.db).await?;
    Ok(Json(logs))
}
