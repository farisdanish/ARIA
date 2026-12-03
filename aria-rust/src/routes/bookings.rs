use axum::{Json, extract::State, http::StatusCode};

use crate::{
    domain::booking::{self, CreateRoomBookingInput, RoomBooking},
    error::AppError,
    state::AppState,
};

pub async fn create_booking(
    State(state): State<AppState>,
    Json(payload): Json<CreateRoomBookingInput>,
) -> Result<(StatusCode, Json<RoomBooking>), AppError> {
    let booking = booking::create_room_booking(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(booking)))
}
