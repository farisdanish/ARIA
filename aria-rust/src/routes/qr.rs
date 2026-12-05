use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;

use crate::{
    config::now_myt,
    domain::qr::{BookingType, IssuedQrToken, RedeemedQrResult, issue_qr_token, redeem_qr_token},
    error::AppError,
    middleware::auth::{AuthUser, SessionOrDevice},
    routes::device::set_door_unlock_pulse,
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
        now_myt(),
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
        now_myt(),
    )
    .await?;

    if let Err(err) = set_door_unlock_pulse(
        &state.valkey,
        result.room_id,
        "qr_redeemed",
        Some(result.booking_id),
        result.actor_id.clone(),
    )
    .await
    {
        tracing::error!(
            error = %err,
            room_id = result.room_id,
            booking_id = result.booking_id,
            "Failed to write one-time door unlock pulse after QR redemption"
        );
    }

    Ok((StatusCode::OK, Json(result)))
}
