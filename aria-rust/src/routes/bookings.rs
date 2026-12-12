use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;

use crate::{
    domain::booking::{
        CalendarBookingType, CalendarEventDto, CalendarEventQuery, CreateEventBookingInput,
        CreateRoomBookingInput, EventBooking, RoomBooking, UpdateBookingInput,
        cancel_event_booking, cancel_room_booking, create_event_booking, create_room_booking,
        delete_event_booking, delete_room_booking, list_calendar_events, list_event_bookings,
        list_room_bookings, parse_calendar_datetime_myt, resolve_booking_owner,
        update_event_booking, update_room_booking,
    },
    error::AppError,
    middleware::{
        auth::{AdminUser, AuthUser},
        web_session::load_web_session,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct CalendarEventsQueryParams {
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub booking_type: Option<String>,
    #[serde(default)]
    pub room_id: Option<i32>,
}

pub async fn calendar_events(
    State(state): State<AppState>,
    jar: CookieJar,
    auth: Result<AuthUser, AppError>,
    Query(params): Query<CalendarEventsQueryParams>,
) -> Result<Json<Vec<CalendarEventDto>>, AppError> {
    let user = if let Ok(auth_user) = auth {
        auth_user.user
    } else if let Some(sess) = load_web_session(&state, &jar).await? {
        sess.user
    } else {
        return Err(AppError::Unauthorized(
            "authentication required".to_string(),
        ));
    };

    let query = CalendarEventQuery {
        start: parse_calendar_datetime_myt(&params.start)?,
        end: parse_calendar_datetime_myt(&params.end)?,
        booking_type: CalendarBookingType::parse(params.booking_type.as_deref())?,
        room_id: params.room_id,
    };

    let events = list_calendar_events(&state.db, &user, &query).await?;
    Ok(Json(events))
}

pub async fn public_calendar_events(
    State(state): State<AppState>,
    Query(params): Query<CalendarEventsQueryParams>,
) -> Result<Json<Vec<CalendarEventDto>>, AppError> {
    let guest = crate::domain::auth::AuthenticatedUser {
        user_id: String::new(),
        name: String::new(),
        email: String::new(),
        role: crate::domain::auth::UserRole::Student,
        account_status: crate::domain::auth::AccountStatus::Approved,
    };
    let query = CalendarEventQuery {
        start: parse_calendar_datetime_myt(&params.start)?,
        end: parse_calendar_datetime_myt(&params.end)?,
        booking_type: CalendarBookingType::parse(params.booking_type.as_deref())?,
        room_id: params.room_id,
    };
    let events = list_calendar_events(&state.db, &guest, &query).await?;
    Ok(Json(events))
}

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
