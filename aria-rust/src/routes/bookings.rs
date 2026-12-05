use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use crate::{
    domain::booking::{
        CreateEventBookingInput, CreateRoomBookingInput, EventBooking, RoomBooking,
        UpdateBookingInput, cancel_event_booking, cancel_room_booking, create_event_booking,
        create_room_booking, delete_event_booking, delete_room_booking, list_event_bookings,
        list_room_bookings, resolve_booking_owner, update_event_booking, update_room_booking,
    },
    error::AppError,
    middleware::auth::{AdminUser, AuthUser},
    state::AppState,
};

pub async fn list_bookings(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<RoomBooking>>, AppError> {
    let bookings = list_room_bookings(&state.db, &auth.user).await?;
    Ok(Json(bookings))
}

pub async fn create_booking(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(mut payload): Json<CreateRoomBookingInput>,
) -> Result<(StatusCode, Json<RoomBooking>), AppError> {
    let (stud_id, staff_id) =
        resolve_booking_owner(&auth.user, payload.stud_id.take(), payload.staff_id.take())?;
    payload.stud_id = stud_id;
    payload.staff_id = staff_id;

    let booking = create_room_booking(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(booking)))
}

pub async fn update_booking(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateBookingInput>,
) -> Result<Json<RoomBooking>, AppError> {
    let booking = update_room_booking(&state.db, id, &auth.user, payload).await?;
    Ok(Json(booking))
}

pub async fn cancel_booking(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i32>,
) -> Result<Json<RoomBooking>, AppError> {
    let booking = cancel_room_booking(&state.db, id, &auth.user).await?;
    Ok(Json(booking))
}

pub async fn delete_booking(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_room_booking(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_events(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<EventBooking>>, AppError> {
    let bookings = list_event_bookings(&state.db, &auth.user).await?;
    Ok(Json(bookings))
}

pub async fn create_event(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(mut payload): Json<CreateEventBookingInput>,
) -> Result<(StatusCode, Json<EventBooking>), AppError> {
    let (stud_id, staff_id) =
        resolve_booking_owner(&auth.user, payload.stud_id.take(), payload.staff_id.take())?;
    payload.stud_id = stud_id;
    payload.staff_id = staff_id;

    let booking = create_event_booking(&state.db, payload).await?;
    Ok((StatusCode::CREATED, Json(booking)))
}

pub async fn update_event(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateBookingInput>,
) -> Result<Json<EventBooking>, AppError> {
    let booking = update_event_booking(&state.db, id, &auth.user, payload).await?;
    Ok(Json(booking))
}

pub async fn cancel_event(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i32>,
) -> Result<Json<EventBooking>, AppError> {
    let booking = cancel_event_booking(&state.db, id, &auth.user).await?;
    Ok(Json(booking))
}

pub async fn delete_event(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_event_booking(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
