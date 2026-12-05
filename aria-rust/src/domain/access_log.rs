use chrono::{DateTime, NaiveDateTime};
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::PgPool;

use crate::{config::now_myt, error::AppError};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct RoomAccessLog {
    #[serde(rename = "rmaID")]
    #[sqlx(rename = "rmaID")]
    pub rma_id: i32,
    #[serde(rename = "RoomID")]
    #[sqlx(rename = "RoomID")]
    pub room_id: i32,
    #[serde(rename = "StudID")]
    #[sqlx(rename = "StudID")]
    pub stud_id: Option<String>,
    #[serde(rename = "StaffID")]
    #[sqlx(rename = "StaffID")]
    pub staff_id: Option<String>,
    #[serde(rename = "Status")]
    #[sqlx(rename = "Status")]
    pub status: i32,
    #[serde(rename = "Timestamp")]
    #[sqlx(rename = "Timestamp")]
    pub timestamp: NaiveDateTime,
}

fn deserialize_flexible_timestamp<'de, D>(
    deserializer: D,
) -> Result<Option<NaiveDateTime>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    let Some(raw) = opt else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Ok(Some(dt));
    }
    if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Ok(Some(dt));
    }
    if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%.f") {
        return Ok(Some(dt));
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(Some(dt.naive_utc()));
    }

    Err(serde::de::Error::custom(format!(
        "invalid timestamp format: {trimmed}"
    )))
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
    #[serde(
        default,
        alias = "Timestamp",
        deserialize_with = "deserialize_flexible_timestamp"
    )]
    pub timestamp: Option<NaiveDateTime>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceAccessEventInput {
    pub event_id: String,
    #[serde(alias = "RoomID")]
    pub room_id: i32,
    #[serde(alias = "StudID")]
    pub stud_id: Option<String>,
    #[serde(alias = "StaffID")]
    pub staff_id: Option<String>,
    #[serde(alias = "Status")]
    pub status: i32,
    #[serde(
        default,
        alias = "Timestamp",
        deserialize_with = "deserialize_flexible_timestamp"
    )]
    pub timestamp: Option<NaiveDateTime>,
}

pub async fn create_access_log_idempotent(
    pool: &PgPool,
    input: CreateAccessLogInput,
    event_id: Option<&str>,
) -> Result<Option<RoomAccessLog>, AppError> {
    if input.status != 0 && input.status != 1 {
        return Err(AppError::Validation(
            "status must be 0 (denied) or 1 (granted)".to_string(),
        ));
    }

    let timestamp = input.timestamp.unwrap_or_else(now_myt);
    let log = sqlx::query_as::<_, RoomAccessLog>(
        r#"
        INSERT INTO roomaccesslog ("RoomID", "StudID", "StaffID", "Status", "Timestamp", "event_id")
        VALUES ($1, $2, $3, $4, $5, $6)
        ON CONFLICT ("event_id") DO NOTHING
        RETURNING "rmaID", "RoomID", "StudID", "StaffID", "Status", "Timestamp"
        "#,
    )
    .bind(input.room_id)
    .bind(input.stud_id)
    .bind(input.staff_id)
    .bind(input.status)
    .bind(timestamp)
    .bind(event_id)
    .fetch_optional(pool)
    .await?;

    Ok(log)
}

pub async fn create_access_log(
    pool: &PgPool,
    input: CreateAccessLogInput,
) -> Result<RoomAccessLog, AppError> {
    create_access_log_idempotent(pool, input, None)
        .await?
        .ok_or_else(|| AppError::Internal("unexpected conflict on null event_id".to_string()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_space_and_iso_timestamps() {
        let space_json = r#"{"RoomID":1,"Status":1,"Timestamp":"2026-12-05 08:30:00"}"#;
        let parsed: CreateAccessLogInput = serde_json::from_str(space_json).expect("space ts");
        assert!(parsed.timestamp.is_some());

        let iso_json = r#"{"room_id":1,"status":0,"timestamp":"2026-12-05T08:30:00Z"}"#;
        let parsed_iso: CreateAccessLogInput = serde_json::from_str(iso_json).expect("iso ts");
        assert!(parsed_iso.timestamp.is_some());
    }

    #[test]
    fn room_access_log_serializes_with_pascal_case_keys() {
        let log = RoomAccessLog {
            rma_id: 7,
            room_id: 2,
            stud_id: Some("stud1".to_string()),
            staff_id: None,
            status: 1,
            timestamp: now_myt(),
        };
        let value = serde_json::to_value(&log).expect("serialize access log");
        let obj = value.as_object().expect("json object");
        for key in [
            "rmaID",
            "RoomID",
            "StudID",
            "StaffID",
            "Status",
            "Timestamp",
        ] {
            assert!(obj.contains_key(key), "missing expected key {key}");
        }
    }
}
