use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;

use crate::{
    domain::auth::{AuthenticatedUser, authenticate_user},
    error::AppError,
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub user_id: String,
    pub password: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> Result<(StatusCode, Json<AuthenticatedUser>), AppError> {
    if payload.user_id.trim().is_empty() || payload.password.is_empty() {
        return Err(AppError::Validation(
            "user_id and password are required".to_string(),
        ));
    }

    let user = authenticate_user(&state.db, payload.user_id.trim(), &payload.password).await?;
    Ok((StatusCode::OK, Json(user)))
}
