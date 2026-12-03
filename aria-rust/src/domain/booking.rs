use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};

use crate::{
    domain::auth::{AuthenticatedUser, UserRole},
    error::AppError,
};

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

#[derive(Debug, Clone, Deserialize)]
pub struct CreateEventBookingInput {
    pub room_id: i32,
    pub stud_id: Option<String>,
    pub staff_id: Option<String>,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub purpose: String,
    pub add_detail: Option<String>,
    pub checkin_method: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateBookingInput {
    pub room_id: Option<i32>,
    pub start: Option<NaiveDateTime>,
    pub end: Option<NaiveDateTime>,
    pub purpose: Option<String>,
    pub add_detail: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct EventBooking {
    #[sqlx(rename = "EBookID")]
    pub ebook_id: i32,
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
    #[sqlx(rename = "AddDetail")]
    pub add_detail: Option<String>,
    #[sqlx(rename = "EbookStatus")]
    pub ebook_status: BookingStatus,
    #[sqlx(rename = "CheckInMethod")]
    pub checkin_method: String,
}

/// Validate room booking duration (`End > Start` and `<= 2 hours`).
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

/// Resolve `(stud_id, staff_id)` from the authenticated actor.
/// Non-admin callers always book under their own identity; admins may specify an explicit owner.
pub fn resolve_booking_owner(
    actor: &AuthenticatedUser,
    requested_stud_id: Option<String>,
    requested_staff_id: Option<String>,
) -> Result<(Option<String>, Option<String>), AppError> {
    match actor.role {
        UserRole::Student => Ok((Some(actor.user_id.clone()), None)),
        UserRole::Staff => Ok((None, Some(actor.user_id.clone()))),
        UserRole::Admin => {
            if requested_stud_id.is_none() && requested_staff_id.is_none() {
                return Err(AppError::Validation(
                    "Admin must specify either stud_id or staff_id".to_string(),
                ));
            }
            Ok((requested_stud_id, requested_staff_id))
        }
    }
}

fn ensure_owner_or_admin(
    actor: &AuthenticatedUser,
    stud_id: Option<&str>,
    staff_id: Option<&str>,
) -> Result<(), AppError> {
    if actor.role == UserRole::Admin {
        return Ok(());
    }
    let is_owner =
        stud_id == Some(actor.user_id.as_str()) || staff_id == Some(actor.user_id.as_str());
    if !is_owner {
        return Err(AppError::Forbidden(
            "you do not have permission to modify this booking".to_string(),
        ));
    }
    Ok(())
}

async fn lock_rooms_in_order(
    tx: &mut Transaction<'_, Postgres>,
    room_a: i32,
    room_b: i32,
) -> Result<(), AppError> {
    let (first, second) = if room_a <= room_b {
        (room_a, room_b)
    } else {
        (room_b, room_a)
    };
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(i64::from(first))
        .execute(&mut **tx)
        .await?;
    if second != first {
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(i64::from(second))
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn check_room_conflicts(
    tx: &mut Transaction<'_, Postgres>,
    room_id: i32,
    start: NaiveDateTime,
    end: NaiveDateTime,
    exclude_rbook_id: Option<i32>,
    exclude_ebook_id: Option<i32>,
) -> Result<(), AppError> {
    let room_conflict: Option<i32> = sqlx::query_scalar(
        r#"
        SELECT "RBookID"
        FROM roombookings
        WHERE "RoomID" = $1
          AND "Start" <= $2
          AND "End" >= $3
          AND "RBookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
          AND ($4::int IS NULL OR "RBookID" != $4)
        LIMIT 1
        "#,
    )
    .bind(room_id)
    .bind(end)
    .bind(start)
    .bind(exclude_rbook_id)
    .fetch_optional(&mut **tx)
    .await?;

    if room_conflict.is_some() {
        return Err(AppError::Conflict(format!(
            "Room {room_id} is not available for the requested time slot"
        )));
    }

    let event_conflict: Option<i32> = sqlx::query_scalar(
        r#"
        SELECT "EBookID"
        FROM eventbookings
        WHERE "RoomID" = $1
          AND "Start" <= $2
          AND "End" >= $3
          AND "EbookStatus" IN ('Upcoming'::booking_status, 'Ongoing'::booking_status)
          AND ($4::int IS NULL OR "EBookID" != $4)
        LIMIT 1
        "#,
    )
    .bind(room_id)
    .bind(end)
    .bind(start)
    .bind(exclude_ebook_id)
    .fetch_optional(&mut **tx)
    .await?;

    if event_conflict.is_some() {
        return Err(AppError::Conflict(format!(
            "Room {room_id} has a conflicting event booking for the requested time slot"
        )));
    }

    Ok(())
}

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

    lock_rooms_in_order(&mut tx, input.room_id, input.room_id).await?;
    check_room_conflicts(&mut tx, input.room_id, input.start, input.end, None, None).await?;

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
    .bind(input.purpose.trim())
    .bind(checkin_method)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(booking)
}

pub async fn create_event_booking(
    pool: &PgPool,
    input: CreateEventBookingInput,
) -> Result<EventBooking, AppError> {
    if input.end <= input.start {
        return Err(AppError::Validation("Booking time invalid".to_string()));
    }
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

    lock_rooms_in_order(&mut tx, input.room_id, input.room_id).await?;
    check_room_conflicts(&mut tx, input.room_id, input.start, input.end, None, None).await?;

    let booking = sqlx::query_as::<_, EventBooking>(
        r#"
        INSERT INTO eventbookings ("RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod")
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'Upcoming'::booking_status, $8)
        RETURNING "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
        "#,
    )
    .bind(input.room_id)
    .bind(input.stud_id)
    .bind(input.staff_id)
    .bind(input.start)
    .bind(input.end)
    .bind(input.purpose.trim())
    .bind(input.add_detail)
    .bind(checkin_method)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(booking)
}

pub async fn list_room_bookings(
    pool: &PgPool,
    actor: &AuthenticatedUser,
) -> Result<Vec<RoomBooking>, AppError> {
    let rows = match actor.role {
        UserRole::Admin => {
            sqlx::query_as::<_, RoomBooking>(
                r#"
                SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
                FROM roombookings
                ORDER BY "Start" DESC
                "#,
            )
            .fetch_all(pool)
            .await?
        }
        UserRole::Student => {
            sqlx::query_as::<_, RoomBooking>(
                r#"
                SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
                FROM roombookings
                WHERE "StudID" = $1
                ORDER BY "Start" DESC
                "#,
            )
            .bind(&actor.user_id)
            .fetch_all(pool)
            .await?
        }
        UserRole::Staff => {
            sqlx::query_as::<_, RoomBooking>(
                r#"
                SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
                FROM roombookings
                WHERE "StaffID" = $1
                ORDER BY "Start" DESC
                "#,
            )
            .bind(&actor.user_id)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

pub async fn list_event_bookings(
    pool: &PgPool,
    actor: &AuthenticatedUser,
) -> Result<Vec<EventBooking>, AppError> {
    let rows = match actor.role {
        UserRole::Admin => {
            sqlx::query_as::<_, EventBooking>(
                r#"
                SELECT "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
                FROM eventbookings
                ORDER BY "Start" DESC
                "#,
            )
            .fetch_all(pool)
            .await?
        }
        UserRole::Student => {
            sqlx::query_as::<_, EventBooking>(
                r#"
                SELECT "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
                FROM eventbookings
                WHERE "StudID" = $1
                ORDER BY "Start" DESC
                "#,
            )
            .bind(&actor.user_id)
            .fetch_all(pool)
            .await?
        }
        UserRole::Staff => {
            sqlx::query_as::<_, EventBooking>(
                r#"
                SELECT "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
                FROM eventbookings
                WHERE "StaffID" = $1
                ORDER BY "Start" DESC
                "#,
            )
            .bind(&actor.user_id)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

pub async fn update_room_booking(
    pool: &PgPool,
    booking_id: i32,
    actor: &AuthenticatedUser,
    input: UpdateBookingInput,
) -> Result<RoomBooking, AppError> {
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_as::<_, RoomBooking>(
        r#"
        SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
        FROM roombookings
        WHERE "RBookID" = $1
        FOR UPDATE
        "#,
    )
    .bind(booking_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("room booking {booking_id} not found")))?;

    ensure_owner_or_admin(
        actor,
        existing.stud_id.as_deref(),
        existing.staff_id.as_deref(),
    )?;

    if existing.rbook_status != BookingStatus::Upcoming {
        return Err(AppError::Conflict(
            "only upcoming bookings can be updated".to_string(),
        ));
    }

    let new_room_id = input.room_id.unwrap_or(existing.room_id);
    let new_start = input.start.unwrap_or(existing.start);
    let new_end = input.end.unwrap_or(existing.end);
    let new_purpose = input
        .purpose
        .map(|s| s.trim().to_string())
        .unwrap_or(existing.purpose);

    validate_booking_duration(new_start, new_end)?;
    if new_purpose.is_empty() {
        return Err(AppError::Validation("Purpose is required".to_string()));
    }

    lock_rooms_in_order(&mut tx, existing.room_id, new_room_id).await?;
    check_room_conflicts(
        &mut tx,
        new_room_id,
        new_start,
        new_end,
        Some(booking_id),
        None,
    )
    .await?;

    let updated = sqlx::query_as::<_, RoomBooking>(
        r#"
        UPDATE roombookings
        SET "RoomID" = $2, "Start" = $3, "End" = $4, "Purpose" = $5
        WHERE "RBookID" = $1
        RETURNING "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
        "#,
    )
    .bind(booking_id)
    .bind(new_room_id)
    .bind(new_start)
    .bind(new_end)
    .bind(new_purpose)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(updated)
}

pub async fn update_event_booking(
    pool: &PgPool,
    booking_id: i32,
    actor: &AuthenticatedUser,
    input: UpdateBookingInput,
) -> Result<EventBooking, AppError> {
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_as::<_, EventBooking>(
        r#"
        SELECT "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
        FROM eventbookings
        WHERE "EBookID" = $1
        FOR UPDATE
        "#,
    )
    .bind(booking_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("event booking {booking_id} not found")))?;

    ensure_owner_or_admin(
        actor,
        existing.stud_id.as_deref(),
        existing.staff_id.as_deref(),
    )?;

    if existing.ebook_status != BookingStatus::Upcoming {
        return Err(AppError::Conflict(
            "only upcoming bookings can be updated".to_string(),
        ));
    }

    let new_room_id = input.room_id.unwrap_or(existing.room_id);
    let new_start = input.start.unwrap_or(existing.start);
    let new_end = input.end.unwrap_or(existing.end);
    let new_purpose = input
        .purpose
        .map(|s| s.trim().to_string())
        .unwrap_or(existing.purpose);
    let new_add_detail = input.add_detail.or(existing.add_detail);

    if new_end <= new_start {
        return Err(AppError::Validation("Booking time invalid".to_string()));
    }
    if new_purpose.is_empty() {
        return Err(AppError::Validation("Purpose is required".to_string()));
    }

    lock_rooms_in_order(&mut tx, existing.room_id, new_room_id).await?;
    check_room_conflicts(
        &mut tx,
        new_room_id,
        new_start,
        new_end,
        None,
        Some(booking_id),
    )
    .await?;

    let updated = sqlx::query_as::<_, EventBooking>(
        r#"
        UPDATE eventbookings
        SET "RoomID" = $2, "Start" = $3, "End" = $4, "Purpose" = $5, "AddDetail" = $6
        WHERE "EBookID" = $1
        RETURNING "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
        "#,
    )
    .bind(booking_id)
    .bind(new_room_id)
    .bind(new_start)
    .bind(new_end)
    .bind(new_purpose)
    .bind(new_add_detail)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(updated)
}

pub async fn cancel_room_booking(
    pool: &PgPool,
    booking_id: i32,
    actor: &AuthenticatedUser,
) -> Result<RoomBooking, AppError> {
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_as::<_, RoomBooking>(
        r#"
        SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
        FROM roombookings
        WHERE "RBookID" = $1
        FOR UPDATE
        "#,
    )
    .bind(booking_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("room booking {booking_id} not found")))?;

    ensure_owner_or_admin(
        actor,
        existing.stud_id.as_deref(),
        existing.staff_id.as_deref(),
    )?;

    if matches!(
        existing.rbook_status,
        BookingStatus::Cancelled | BookingStatus::Completed
    ) {
        return Err(AppError::Conflict(
            "booking is already cancelled or completed".to_string(),
        ));
    }

    let updated = sqlx::query_as::<_, RoomBooking>(
        r#"
        UPDATE roombookings
        SET "RBookStatus" = 'Cancelled'::booking_status
        WHERE "RBookID" = $1
        RETURNING "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod"
        "#,
    )
    .bind(booking_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(updated)
}

pub async fn cancel_event_booking(
    pool: &PgPool,
    booking_id: i32,
    actor: &AuthenticatedUser,
) -> Result<EventBooking, AppError> {
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_as::<_, EventBooking>(
        r#"
        SELECT "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
        FROM eventbookings
        WHERE "EBookID" = $1
        FOR UPDATE
        "#,
    )
    .bind(booking_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("event booking {booking_id} not found")))?;

    ensure_owner_or_admin(
        actor,
        existing.stud_id.as_deref(),
        existing.staff_id.as_deref(),
    )?;

    if matches!(
        existing.ebook_status,
        BookingStatus::Cancelled | BookingStatus::Completed
    ) {
        return Err(AppError::Conflict(
            "booking is already cancelled or completed".to_string(),
        ));
    }

    let updated = sqlx::query_as::<_, EventBooking>(
        r#"
        UPDATE eventbookings
        SET "EbookStatus" = 'Cancelled'::booking_status
        WHERE "EBookID" = $1
        RETURNING "EBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod"
        "#,
    )
    .bind(booking_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(updated)
}

pub async fn delete_room_booking(pool: &PgPool, booking_id: i32) -> Result<(), AppError> {
    let res = sqlx::query(r#"DELETE FROM roombookings WHERE "RBookID" = $1"#)
        .bind(booking_id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "room booking {booking_id} not found"
        )));
    }
    Ok(())
}

pub async fn delete_event_booking(pool: &PgPool, booking_id: i32) -> Result<(), AppError> {
    let res = sqlx::query(r#"DELETE FROM eventbookings WHERE "EBookID" = $1"#)
        .bind(booking_id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "event booking {booking_id} not found"
        )));
    }
    Ok(())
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
