use chrono::{NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::AppError;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct RoomAccessLog {
    #[sqlx(rename = "rmaID")]
    pub rma_id: i32,
    #[sqlx(rename = "RoomID")]
    pub room_id: i32,
    #[sqlx(rename = "StudID")]
    pub stud_id: Option<String>,
    #[sqlx(rename = "StaffID")]
    pub staff_id: Option<String>,
    #[sqlx(rename = "Status")]
    pub status: i32,
    #[sqlx(rename = "Timestamp")]
    pub timestamp: NaiveDateTime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAccessLogInput {
    #[serde(alias = "RoomID")]
    pub room_id: i32,
    #[serde(alias = "StudID")]
    pub stud_id: Option<String>,
    #[serde(alias = "StaffID")]
    pub staff_id: Option<String>,
    #[serde(alias = "Status")]
    pub status: i32,
    #[serde(alias = "Timestamp")]
    pub timestamp: Option<NaiveDateTime>,
}

pub async fn create_access_log(
    pool: &PgPool,
    input: CreateAccessLogInput,
) -> Result<RoomAccessLog, AppError> {
    if input.status != 0 && input.status != 1 {
        return Err(AppError::Validation(
            "status must be 0 (denied) or 1 (granted)".to_string(),
        ));
    }

    let timestamp = input.timestamp.unwrap_or_else(|| Utc::now().naive_utc());
    let log = sqlx::query_as::<_, RoomAccessLog>(
        r#"
        INSERT INTO roomaccesslog ("RoomID", "StudID", "StaffID", "Status", "Timestamp")
        VALUES ($1, $2, $3, $4, $5)
        RETURNING "rmaID", "RoomID", "StudID", "StaffID", "Status", "Timestamp"
        "#,
    )
    .bind(input.room_id)
    .bind(input.stud_id)
    .bind(input.staff_id)
    .bind(input.status)
    .bind(timestamp)
    .fetch_one(pool)
    .await?;

    Ok(log)
}

pub async fn list_access_logs(pool: &PgPool) -> Result<Vec<RoomAccessLog>, AppError> {
    let logs = sqlx::query_as::<_, RoomAccessLog>(
        r#"
        SELECT "rmaID", "RoomID", "StudID", "StaffID", "Status", "Timestamp"
        FROM roomaccesslog
        ORDER BY "Timestamp" DESC
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(logs)
}
