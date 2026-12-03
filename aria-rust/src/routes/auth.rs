use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};

use crate::{
    domain::auth::{AuthenticatedUser, authenticate_user},
    error::AppError,
    middleware::auth::{AuthUser, create_session, revoke_session},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub user_id: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub token: String,
    pub user: AuthenticatedUser,
}

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> Result<(StatusCode, Json<LoginResponse>), AppError> {
    if payload.user_id.trim().is_empty() || payload.password.is_empty() {
        return Err(AppError::Validation(
            "user_id and password are required".to_string(),
        ));
    }

    let user = authenticate_user(&state.db, payload.user_id.trim(), &payload.password).await?;
    let token = create_session(&state, &user).await?;
    Ok((StatusCode::OK, Json(LoginResponse { token, user })))
}

pub async fn logout(State(state): State<AppState>, auth: AuthUser) -> Result<StatusCode, AppError> {
    revoke_session(&state, &auth.token).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn me(auth: AuthUser) -> Json<AuthenticatedUser> {
    Json(auth.user)
}
