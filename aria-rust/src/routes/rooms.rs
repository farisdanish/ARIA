use axum::{
    Json,
    extract::{Path, State},
};

use crate::{
    domain::room::{self, Room},
    error::AppError,
    state::AppState,
};

pub async fn list_rooms(State(state): State<AppState>) -> Result<Json<Vec<Room>>, AppError> {
    let rooms = room::list_rooms(&state.db).await?;
    Ok(Json(rooms))
}

pub async fn get_room(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Room>, AppError> {
    if id <= 0 {
        return Err(AppError::Validation("room id must be positive".to_string()));
    }
    let room = room::get_room_by_id(&state.db, id).await?;
    Ok(Json(room))
}
