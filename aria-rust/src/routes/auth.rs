use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    domain::auth::{
        AuthenticatedUser, RegisterUserInput, authenticate_user, is_user_id_available,
        register_user,
    },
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

pub async fn register(
    State(state): State<AppState>,
    Json(payload): Json<RegisterUserInput>,
) -> Result<(StatusCode, Json<AuthenticatedUser>), AppError> {
    let user = register_user(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(user)))
}

#[derive(Debug, Deserialize)]
pub struct CheckIdQuery {
    pub user_id: Option<String>,
    pub id: Option<String>,
    #[serde(rename = "StudID")]
    pub stud_id: Option<String>,
    #[serde(rename = "StaffID")]
    pub staff_id: Option<String>,
}

pub async fn check_id(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CheckIdQuery>,
) -> Result<Response, AppError> {
    let candidate = query
        .user_id
        .or(query.id)
        .or(query.stud_id)
        .or(query.staff_id)
        .unwrap_or_default();
    if headers.contains_key("hx-request") {
        if candidate.trim().is_empty() {
            return Ok(Html(String::new()).into_response());
        }
        let available = is_user_id_available(&state.db, &candidate).await?;
        let html = if available {
            "<span class=\"text-emerald-600 font-semibold\"><i class=\"fa fa-check-circle\"></i> Available</span>"
        } else {
            "<span class=\"text-rose-600 font-semibold\"><i class=\"fa fa-times-circle\"></i> Already taken</span>"
        };
        return Ok(Html(html.to_string()).into_response());
    }
    let available = is_user_id_available(&state.db, &candidate).await?;
    Ok(Json(json!({ "available": available })).into_response())
}
