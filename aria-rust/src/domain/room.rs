use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "room_status")]
pub enum RoomStatus {
    Available,
    Occupied,
    Maintenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Room {
    #[sqlx(rename = "RoomID")]
    pub room_id: i32,
    #[sqlx(rename = "AdminID")]
    pub admin_id: Option<String>,
    #[sqlx(rename = "RoomName")]
    pub room_name: String,
    #[sqlx(rename = "roomIMG")]
    pub room_img: Option<String>,
    #[sqlx(rename = "RoomInfo")]
    pub room_info: Option<String>,
    #[sqlx(rename = "RoomType")]
    pub room_type: Option<String>,
    #[sqlx(rename = "RoomStatus")]
    pub room_status: RoomStatus,
}

pub async fn list_rooms(pool: &PgPool) -> Result<Vec<Room>, AppError> {
    let rooms = sqlx::query_as::<_, Room>(
        r#"
        SELECT "RoomID", "AdminID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus"
        FROM roomlist
        ORDER BY "RoomID" ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rooms)
}

pub async fn get_room_by_id(pool: &PgPool, room_id: i32) -> Result<Room, AppError> {
    sqlx::query_as::<_, Room>(
        r#"
        SELECT "RoomID", "AdminID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus"
        FROM roomlist
        WHERE "RoomID" = $1
        "#,
    )
    .bind(room_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("room {room_id} not found")))
}
