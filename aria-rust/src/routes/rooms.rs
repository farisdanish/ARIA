use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::Utc;
use serde::Deserialize;

use crate::{
    domain::room::{
        CreateRoomInput, Room, UpdateRoomInput, create_room as create_room_domain,
        delete_room as delete_room_domain, get_room_by_id, list_rooms_with_status,
        update_room as update_room_domain,
    },
    error::AppError,
    middleware::auth::AdminUser,
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct RoomListQuery {
    pub room_type: Option<String>,
}

pub async fn list_rooms(
    State(state): State<AppState>,
    Query(query): Query<RoomListQuery>,
) -> Result<Json<Vec<Room>>, AppError> {
    let rooms = list_rooms_with_status(
        &state.db,
        query.room_type.as_deref(),
        Utc::now().naive_utc(),
    )
    .await?;
    Ok(Json(rooms))
}

pub async fn get_room(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Room>, AppError> {
    let room = get_room_by_id(&state.db, id).await?;
    Ok(Json(room))
}

pub async fn create_room(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Json(payload): Json<CreateRoomInput>,
) -> Result<(StatusCode, Json<Room>), AppError> {
    let room = create_room_domain(&state.db, &admin.user_id, payload).await?;
    Ok((StatusCode::CREATED, Json(room)))
}

pub async fn update_room(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
    Json(payload): Json<UpdateRoomInput>,
) -> Result<Json<Room>, AppError> {
    let room = update_room_domain(&state.db, id, payload).await?;
    Ok(Json(room))
}

pub async fn delete_room(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_room_domain(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
