use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;
use serde::Deserialize;

use crate::{
    domain::qr::{BookingType, IssuedQrToken, RedeemedQrResult, issue_qr_token, redeem_qr_token},
    error::AppError,
    middleware::auth::{AuthUser, SessionOrDevice},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct IssueQrRequest {
    pub booking_id: i32,
    pub booking_type: BookingType,
}

#[derive(Debug, Deserialize)]
pub struct RedeemQrRequest {
    pub booking_id: i32,
    pub booking_type: BookingType,
    pub token: String,
}

pub async fn issue(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<IssueQrRequest>,
) -> Result<(StatusCode, Json<IssuedQrToken>), AppError> {
    let issued = issue_qr_token(
        &state.db,
        payload.booking_type,
        payload.booking_id,
        &auth.user,
        Utc::now().naive_utc(),
    )
    .await?;
    Ok((StatusCode::OK, Json(issued)))
}

pub async fn redeem(
    State(state): State<AppState>,
    caller: SessionOrDevice,
    Json(payload): Json<RedeemQrRequest>,
) -> Result<(StatusCode, Json<RedeemedQrResult>), AppError> {
    let expected_user_id = match &caller {
        SessionOrDevice::Session(user) => Some(user.user_id.as_str()),
        SessionOrDevice::Device => None,
    };

    let result = redeem_qr_token(
        &state.db,
        payload.booking_type,
        payload.booking_id,
        &payload.token,
        expected_user_id,
        Utc::now().naive_utc(),
    )
    .await?;
    Ok((StatusCode::OK, Json(result)))
}
