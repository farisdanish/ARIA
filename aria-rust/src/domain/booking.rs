use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::AppError;

pub const MAX_BOOKING_HOURS: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "booking_status")]
pub enum BookingStatus {
    Upcoming,
    Ongoing,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateRoomBookingInput {
    pub room_id: i32,
    pub stud_id: Option<String>,
    pub staff_id: Option<String>,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub purpose: String,
    pub checkin_method: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct RoomBooking {
    #[sqlx(rename = "RBookID")]
    pub rbook_id: i32,
    #[sqlx(rename = "RoomID")]
    pub room_id: i32,
    #[sqlx(rename = "StudID")]
    pub stud_id: Option<String>,
    #[sqlx(rename = "StaffID")]
    pub staff_id: Option<String>,
    #[sqlx(rename = "Start")]
    pub start: NaiveDateTime,
    #[sqlx(rename = "End")]
    pub end: NaiveDateTime,
    #[sqlx(rename = "Purpose")]
    pub purpose: String,
    #[sqlx(rename = "RBookStatus")]
    pub rbook_status: BookingStatus,
    #[sqlx(rename = "CheckInMethod")]
    pub checkin_method: String,
}

/// Validate booking duration mirrors `BookingService.validate_booking_duration`:
/// - `end` must be strictly after `start`
/// - duration must be `<= 2 hours` (7200 seconds)
pub fn validate_booking_duration(start: NaiveDateTime, end: NaiveDateTime) -> Result<(), AppError> {
    if end <= start {
        return Err(AppError::Validation("Booking time invalid".to_string()));
    }

    let seconds = (end - start).num_seconds();
    if seconds > MAX_BOOKING_HOURS * 3600 {
        return Err(AppError::Validation(format!(
            "Booking time must be {MAX_BOOKING_HOURS} hours or less"
        )));
    }

    Ok(())
}

/// Create a room booking under a PostgreSQL transaction-scoped advisory lock.
///
/// Mirrors `BookingService.create_room_booking`:
/// 1. Validates duration (<= 2h) and owner (`stud_id` or `staff_id`).
/// 2. Acquires `SELECT pg_advisory_xact_lock($1)` for `room_id`.
/// 3. Checks overlaps across BOTH `roombookings` and `eventbookings` for active statuses
///    (`Upcoming`, `Ongoing`) using `Start <= end AND End >= start`.
/// 4. Inserts the new `roombookings` row with `RBookStatus = 'Upcoming'` and commits.
pub async fn create_room_booking(
    pool: &PgPool,
    input: CreateRoomBookingInput,
) -> Result<RoomBooking, AppError> {
    validate_booking_duration(input.start, input.end)?;

    if input.stud_id.is_none() && input.staff_id.is_none() {
        return Err(AppError::Validation(
            "Either stud_id or staff_id must be provided".to_string(),
        ));
    }
    if input.purpose.trim().is_empty() {
        return Err(AppError::Validation("Purpose is required".to_string()));
    }

    let checkin_method = input.checkin_method.unwrap_or_else(|| "QR".to_string());

    let mut tx = pool.begin().await?;

    // Acquire transaction-scoped advisory lock keyed by RoomID.
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(i64::from(input.room_id))
        .execute(&mut *tx)
        .await?;

    // Check overlap in roombookings.
    let room_conflict: Option<i32> = sqlx::query_scalar(
        r#"
        SELECT "RBookID"
        FROM roombookings
        WHERE "RoomID" = $1
          AND "Start" <= $2
          AND "End" >= $3
          AND "RBookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
        LIMIT 1
        "#,
    )
    .bind(input.room_id)
    .bind(input.end)
    .bind(input.start)
    .fetch_optional(&mut *tx)
    .await?;

    if room_conflict.is_some() {
        return Err(AppError::Conflict(format!(
            "Room {} is not available for the requested time slot",
            input.room_id
        )));
    }

    // Check overlap in eventbookings.
    let event_conflict: Option<i32> = sqlx::query_scalar(
        r#"
        SELECT "EBookID"
        FROM eventbookings
        WHERE "RoomID" = $1
          AND "Start" <= $2
          AND "End" >= $3
          AND "EbookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
        LIMIT 1
        "#,
    )
    .bind(input.room_id)
    .bind(input.end)
    .bind(input.start)
    .fetch_optional(&mut *tx)
    .await?;

    if event_conflict.is_some() {
        return Err(AppError::Conflict(format!(
            "Room {} has a conflicting event booking for the requested time slot",
            input.room_id
        )));
    }

    let booking = sqlx::query_as::<_, RoomBooking>(
        r#"
        INSERT INTO roombookings ("RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod")
        VALUES ($1, $2, $3, $4, $5, $6, 'Upcoming'::booking_status, $7)
        RETURNING "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
        "#,
    )
    .bind(input.room_id)
    .bind(input.stud_id)
    .bind(input.staff_id)
    .bind(input.start)
    .bind(input.end)
    .bind(input.purpose)
    .bind(checkin_method)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(booking)
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    #[test]
    fn duration_validation_accepts_two_hours_and_rejects_invalid() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let valid_end = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let too_long = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(12, 0, 1)
            .unwrap();

        assert!(validate_booking_duration(start, valid_end).is_ok());
        assert!(validate_booking_duration(start, start).is_err());
        assert!(validate_booking_duration(start, too_long).is_err());
    }
}
