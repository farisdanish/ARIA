use chrono::NaiveDateTime;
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

#[derive(Debug, Clone, Deserialize)]
pub struct CreateRoomInput {
    pub room_name: String,
    pub room_info: Option<String>,
    pub room_type: Option<String>,
    pub room_status: Option<RoomStatus>,
    pub room_img: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateRoomInput {
    pub room_name: Option<String>,
    pub room_info: Option<String>,
    pub room_type: Option<String>,
    pub room_status: Option<RoomStatus>,
    pub room_img: Option<String>,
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

/// Mirror `RoomService.get_rooms_with_status` in a single O(1) SQL query:
/// - `Maintenance` is always preserved.
/// - Otherwise `Occupied` if any non-`Cancelled` room or event booking covers `now`
///   (`Start <= now AND End >= now`), else `Available`.
pub async fn list_rooms_with_status(
    pool: &PgPool,
    room_type: Option<&str>,
    now: NaiveDateTime,
) -> Result<Vec<Room>, AppError> {
    let rooms = sqlx::query_as::<_, Room>(
        r#"
        SELECT
            r."RoomID",
            r."AdminID",
            r."RoomName",
            r."roomIMG",
            r."RoomInfo",
            r."RoomType",
            CASE
                WHEN r."RoomStatus" = 'Maintenance'::room_status THEN 'Maintenance'::room_status
                WHEN EXISTS (
                    SELECT 1 FROM roombookings rb
                    WHERE rb."RoomID" = r."RoomID"
                      AND rb."Start" <= $1
                      AND rb."End" >= $1
                      AND rb."RBookStatus" != 'Cancelled'::booking_status
                ) OR EXISTS (
                    SELECT 1 FROM eventbookings eb
                    WHERE eb."RoomID" = r."RoomID"
                      AND eb."Start" <= $1
                      AND eb."End" >= $1
                      AND eb."EbookStatus" != 'Cancelled'::booking_status
                ) THEN 'Occupied'::room_status
                ELSE 'Available'::room_status
            END AS "RoomStatus"
        FROM roomlist r
        WHERE ($2::text IS NULL OR r."RoomType" = $2)
        ORDER BY r."RoomID" ASC
        "#,
    )
    .bind(now)
    .bind(room_type)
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

pub async fn create_room(
    pool: &PgPool,
    admin_id: &str,
    input: CreateRoomInput,
) -> Result<Room, AppError> {
    if input.room_name.trim().is_empty() {
        return Err(AppError::Validation("room_name is required".to_string()));
    }

    let status = input.room_status.unwrap_or(RoomStatus::Available);
    let room = sqlx::query_as::<_, Room>(
        r#"
        INSERT INTO roomlist ("AdminID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus")
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING "RoomID", "AdminID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus"
        "#,
    )
    .bind(admin_id)
    .bind(input.room_name.trim())
    .bind(input.room_img)
    .bind(input.room_info)
    .bind(input.room_type)
    .bind(status)
    .fetch_one(pool)
    .await?;

    Ok(room)
}

pub async fn update_room(
    pool: &PgPool,
    room_id: i32,
    input: UpdateRoomInput,
) -> Result<Room, AppError> {
    let existing = get_room_by_id(pool, room_id).await?;
    let room_name = input
        .room_name
        .map(|s| s.trim().to_string())
        .unwrap_or(existing.room_name);
    if room_name.is_empty() {
        return Err(AppError::Validation(
            "room_name cannot be empty".to_string(),
        ));
    }

    let room = sqlx::query_as::<_, Room>(
        r#"
        UPDATE roomlist
        SET "RoomName" = $2,
            "roomIMG" = $3,
            "RoomInfo" = $4,
            "RoomType" = $5,
            "RoomStatus" = $6
        WHERE "RoomID" = $1
        RETURNING "RoomID", "AdminID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus"
        "#,
    )
    .bind(room_id)
    .bind(room_name)
    .bind(input.room_img.or(existing.room_img))
    .bind(input.room_info.or(existing.room_info))
    .bind(input.room_type.or(existing.room_type))
    .bind(input.room_status.unwrap_or(existing.room_status))
    .fetch_one(pool)
    .await?;

    Ok(room)
}

pub async fn delete_room(pool: &PgPool, room_id: i32) -> Result<(), AppError> {
    let result = sqlx::query(r#"DELETE FROM roomlist WHERE "RoomID" = $1"#)
        .bind(room_id)
        .execute(pool)
        .await?;

    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("room {room_id} not found")));
    }

    Ok(())
}
