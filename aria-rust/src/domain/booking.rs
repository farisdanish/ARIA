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

pub const MAX_EVENT_BOOKING_HOURS: i64 = 24 * 7;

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

/// Validate event booking duration (`End > Start` and `<= 7 days`).
pub fn validate_event_booking_duration(
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> Result<(), AppError> {
    if end <= start {
        return Err(AppError::Validation("Booking time invalid".to_string()));
    }
    if (end - start).num_seconds() > MAX_EVENT_BOOKING_HOURS * 3600 {
        return Err(AppError::Validation(format!(
            "Event booking time must be {MAX_EVENT_BOOKING_HOURS} hours or less"
        )));
    }
    Ok(())
}

/// Enforce XOR ownership: exactly one of `stud_id` or `staff_id` must be set.
pub fn validate_single_booking_owner(
    stud_id: Option<&str>,
    staff_id: Option<&str>,
) -> Result<(), AppError> {
    match (stud_id.is_some(), staff_id.is_some()) {
        (true, false) | (false, true) => Ok(()),
        (false, false) => Err(AppError::Validation(
            "Either stud_id or staff_id must be provided".to_string(),
        )),
        (true, true) => Err(AppError::Validation(
            "Booking cannot specify both stud_id and staff_id".to_string(),
        )),
    }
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

async fn ensure_room_bookable(
    tx: &mut Transaction<'_, Postgres>,
    room_id: i32,
) -> Result<(), AppError> {
    let status: Option<String> =
        sqlx::query_scalar(r#"SELECT "RoomStatus"::text FROM roomlist WHERE "RoomID" = $1"#)
            .bind(room_id)
            .fetch_optional(&mut **tx)
            .await?;

    match status.as_deref() {
        None => Err(AppError::NotFound(format!("Room {room_id} not found"))),
        Some("Maintenance") => Err(AppError::Conflict(format!(
            "Room {room_id} is currently under maintenance"
        ))),
        Some(_) => Ok(()),
    }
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
          AND "Start" < $2
          AND "End" > $3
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
          AND "Start" < $2
          AND "End" > $3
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
    validate_single_booking_owner(input.stud_id.as_deref(), input.staff_id.as_deref())?;
    if input.purpose.trim().is_empty() {
        return Err(AppError::Validation("Purpose is required".to_string()));
    }

    let checkin_method = input.checkin_method.unwrap_or_else(|| "QR".to_string());
    let mut tx = pool.begin().await?;

    lock_rooms_in_order(&mut tx, input.room_id, input.room_id).await?;
    ensure_room_bookable(&mut tx, input.room_id).await?;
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
    validate_event_booking_duration(input.start, input.end)?;
    validate_single_booking_owner(input.stud_id.as_deref(), input.staff_id.as_deref())?;
    if input.purpose.trim().is_empty() {
        return Err(AppError::Validation("Purpose is required".to_string()));
    }

    let checkin_method = input.checkin_method.unwrap_or_else(|| "QR".to_string());
    let mut tx = pool.begin().await?;

    lock_rooms_in_order(&mut tx, input.room_id, input.room_id).await?;
    ensure_room_bookable(&mut tx, input.room_id).await?;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CalendarBookingType {
    #[default]
    All,
    Room,
    Event,
}

impl CalendarBookingType {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") | Some("All") => Ok(Self::All),
            Some("room") | Some("r") | Some("Room") => Ok(Self::Room),
            Some("event") | Some("e") | Some("Event") => Ok(Self::Event),
            Some(other) => Err(AppError::Validation(format!(
                "invalid booking_type '{other}'; expected all, room, or event"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CalendarEventQuery {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub booking_type: CalendarBookingType,
    pub room_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEventExtendedProps {
    pub booking_id: i32,
    pub booking_type: String,
    pub room_id: i32,
    pub room_name: String,
    pub status: BookingStatus,
    pub is_own: bool,
    pub redacted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkin_method: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEventDto {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: String,
    #[serde(rename = "extendedProps")]
    pub extended_props: CalendarEventExtendedProps,
}

#[derive(Debug, sqlx::FromRow)]
struct CalendarRoomRow {
    #[sqlx(rename = "RBookID")]
    rbook_id: i32,
    #[sqlx(rename = "RoomID")]
    room_id: i32,
    #[sqlx(rename = "RoomName")]
    room_name: String,
    #[sqlx(rename = "StudID")]
    stud_id: Option<String>,
    #[sqlx(rename = "StaffID")]
    staff_id: Option<String>,
    #[sqlx(rename = "Start")]
    start: NaiveDateTime,
    #[sqlx(rename = "End")]
    end: NaiveDateTime,
    #[sqlx(rename = "Purpose")]
    purpose: String,
    #[sqlx(rename = "RBookStatus")]
    rbook_status: BookingStatus,
    #[sqlx(rename = "CheckInMethod")]
    checkin_method: String,
}

#[derive(Debug, sqlx::FromRow)]
struct CalendarEventRow {
    #[sqlx(rename = "EBookID")]
    ebook_id: i32,
    #[sqlx(rename = "RoomID")]
    room_id: i32,
    #[sqlx(rename = "RoomName")]
    room_name: String,
    #[sqlx(rename = "StudID")]
    stud_id: Option<String>,
    #[sqlx(rename = "StaffID")]
    staff_id: Option<String>,
    #[sqlx(rename = "Start")]
    start: NaiveDateTime,
    #[sqlx(rename = "End")]
    end: NaiveDateTime,
    #[sqlx(rename = "Purpose")]
    purpose: String,
    #[sqlx(rename = "EbookStatus")]
    ebook_status: BookingStatus,
    #[sqlx(rename = "CheckInMethod")]
    checkin_method: String,
}

/// Parse an ISO-8601 date or datetime query parameter into Asia/Kuala_Lumpur (`UTC+8`) `NaiveDateTime`.
pub fn parse_calendar_datetime_myt(raw: &str) -> Result<NaiveDateTime, AppError> {
    let trimmed = raw.trim();
    let myt = chrono::FixedOffset::east_opt(8 * 3600)
        .ok_or_else(|| AppError::Internal("invalid MYT offset".to_string()))?;

    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Ok(dt.with_timezone(&myt).naive_local());
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Ok(naive);
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Ok(naive);
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return date
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| AppError::Validation(format!("invalid date '{trimmed}'")));
    }
    Err(AppError::Validation(format!(
        "invalid calendar datetime '{trimmed}'; expected ISO-8601 date or datetime"
    )))
}

/// Format a MYT `NaiveDateTime` as ISO-8601 with explicit `+08:00` offset for FullCalendar.
pub fn format_myt_iso(dt: NaiveDateTime) -> String {
    format!("{}+08:00", dt.format("%Y-%m-%dT%H:%M:%S"))
}

struct RawCalendarEvent {
    composite_id: String,
    booking_id: i32,
    booking_type: &'static str,
    room_id: i32,
    room_name: String,
    stud_id: Option<String>,
    staff_id: Option<String>,
    start: NaiveDateTime,
    end: NaiveDateTime,
    purpose: String,
    status: BookingStatus,
    checkin_method: String,
}

fn build_calendar_event_dto(actor: &AuthenticatedUser, raw: RawCalendarEvent) -> CalendarEventDto {
    let is_own = raw.stud_id.as_deref() == Some(actor.user_id.as_str())
        || raw.staff_id.as_deref() == Some(actor.user_id.as_str());
    let can_view_details = actor.role == UserRole::Admin || is_own;
    let owner_id = raw.stud_id.or(raw.staff_id);

    let (title, exposed_purpose, exposed_owner, exposed_checkin, redacted) = if can_view_details {
        let label = if !raw.purpose.trim().is_empty() {
            format!("{} · {}", raw.room_name, raw.purpose.trim())
        } else if let Some(ref owner) = owner_id {
            format!("{} · {owner}", raw.room_name)
        } else {
            raw.room_name.clone()
        };
        (
            label,
            Some(raw.purpose),
            owner_id,
            Some(raw.checkin_method),
            false,
        )
    } else {
        (
            format!("Booked — {}", raw.room_name),
            None,
            None,
            None,
            true,
        )
    };

    CalendarEventDto {
        id: raw.composite_id,
        title,
        start: format_myt_iso(raw.start),
        end: format_myt_iso(raw.end),
        extended_props: CalendarEventExtendedProps {
            booking_id: raw.booking_id,
            booking_type: raw.booking_type.to_string(),
            room_id: raw.room_id,
            room_name: raw.room_name,
            status: raw.status,
            is_own,
            redacted,
            purpose: exposed_purpose,
            owner_id: exposed_owner,
            checkin_method: exposed_checkin,
        },
    }
}

pub async fn list_calendar_events(
    pool: &PgPool,
    actor: &AuthenticatedUser,
    query: &CalendarEventQuery,
) -> Result<Vec<CalendarEventDto>, AppError> {
    if query.end <= query.start {
        return Err(AppError::Validation(
            "calendar end must be after start".to_string(),
        ));
    }

    let mut events = Vec::new();
    let is_admin = actor.role == UserRole::Admin;

    if matches!(
        query.booking_type,
        CalendarBookingType::All | CalendarBookingType::Room
    ) {
        let rows = sqlx::query_as::<_, CalendarRoomRow>(
            r#"
            SELECT rb."RBookID", rb."RoomID", r."RoomName", rb."StudID", rb."StaffID",
                   rb."Start", rb."End", rb."Purpose", rb."RBookStatus", rb."CheckInMethod"
            FROM roombookings rb
            JOIN roomlist r ON r."RoomID" = rb."RoomID"
            WHERE rb."Start" < $1
              AND rb."End" > $2
              AND ($3::int IS NULL OR rb."RoomID" = $3)
            ORDER BY rb."Start" ASC, rb."RBookID" ASC
            "#,
        )
        .bind(query.end)
        .bind(query.start)
        .bind(query.room_id)
        .fetch_all(pool)
        .await?;

        for row in rows {
            let is_own = row.stud_id.as_deref() == Some(actor.user_id.as_str())
                || row.staff_id.as_deref() == Some(actor.user_id.as_str());
            if !is_admin
                && !is_own
                && matches!(
                    row.rbook_status,
                    BookingStatus::Cancelled | BookingStatus::Completed
                )
            {
                continue;
            }
            events.push(build_calendar_event_dto(
                actor,
                RawCalendarEvent {
                    composite_id: format!("room-{}", row.rbook_id),
                    booking_id: row.rbook_id,
                    booking_type: "room",
                    room_id: row.room_id,
                    room_name: row.room_name,
                    stud_id: row.stud_id,
                    staff_id: row.staff_id,
                    start: row.start,
                    end: row.end,
                    purpose: row.purpose,
                    status: row.rbook_status,
                    checkin_method: row.checkin_method,
                },
            ));
        }
    }

    if matches!(
        query.booking_type,
        CalendarBookingType::All | CalendarBookingType::Event
    ) {
        let rows = sqlx::query_as::<_, CalendarEventRow>(
            r#"
            SELECT eb."EBookID", eb."RoomID", r."RoomName", eb."StudID", eb."StaffID",
                   eb."Start", eb."End", eb."Purpose", eb."EbookStatus", eb."CheckInMethod"
            FROM eventbookings eb
            JOIN roomlist r ON r."RoomID" = eb."RoomID"
            WHERE eb."Start" < $1
              AND eb."End" > $2
              AND ($3::int IS NULL OR eb."RoomID" = $3)
            ORDER BY eb."Start" ASC, eb."EBookID" ASC
            "#,
        )
        .bind(query.end)
        .bind(query.start)
        .bind(query.room_id)
        .fetch_all(pool)
        .await?;

        for row in rows {
            let is_own = row.stud_id.as_deref() == Some(actor.user_id.as_str())
                || row.staff_id.as_deref() == Some(actor.user_id.as_str());
            if !is_admin
                && !is_own
                && matches!(
                    row.ebook_status,
                    BookingStatus::Cancelled | BookingStatus::Completed
                )
            {
                continue;
            }
            events.push(build_calendar_event_dto(
                actor,
                RawCalendarEvent {
                    composite_id: format!("event-{}", row.ebook_id),
                    booking_id: row.ebook_id,
                    booking_type: "event",
                    room_id: row.room_id,
                    room_name: row.room_name,
                    stud_id: row.stud_id,
                    staff_id: row.staff_id,
                    start: row.start,
                    end: row.end,
                    purpose: row.purpose,
                    status: row.ebook_status,
                    checkin_method: row.checkin_method,
                },
            ));
        }
    }

    events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
    Ok(events)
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

    #[test]
    fn calendar_datetime_parsing_preserves_myt_semantics() {
        // UTC midnight is 08:00 MYT (+08:00)
        let utc_parsed = parse_calendar_datetime_myt("2026-12-08T00:00:00Z").unwrap();
        assert_eq!(format_myt_iso(utc_parsed), "2026-12-08T08:00:00+08:00");

        // Explicit +08:00 offset preserved
        let myt_parsed = parse_calendar_datetime_myt("2026-12-08T09:30:00+08:00").unwrap();
        assert_eq!(format_myt_iso(myt_parsed), "2026-12-08T09:30:00+08:00");

        // Date-only string becomes start of day MYT
        let date_only = parse_calendar_datetime_myt("2026-12-08").unwrap();
        assert_eq!(format_myt_iso(date_only), "2026-12-08T00:00:00+08:00");

        assert!(parse_calendar_datetime_myt("not-a-date").is_err());
    }

    #[test]
    fn calendar_event_redacts_other_users_for_non_admin() {
        let student = AuthenticatedUser {
            user_id: "BI21110001".to_string(),
            role: UserRole::Student,
            name: "Alice".to_string(),
            email: "alice@ums.edu.my".to_string(),
            account_status: crate::domain::auth::AccountStatus::Approved,
        };
        let admin = AuthenticatedUser {
            user_id: "admin1".to_string(),
            role: UserRole::Admin,
            name: "Admin".to_string(),
            email: "admin@ums.edu.my".to_string(),
            account_status: crate::domain::auth::AccountStatus::Approved,
        };
        let start = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let end = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(11, 0, 0)
            .unwrap();

        let other_dto = build_calendar_event_dto(
            &student,
            RawCalendarEvent {
                composite_id: "room-42".to_string(),
                booking_id: 42,
                booking_type: "room",
                room_id: 1,
                room_name: "Seminar Room 1".to_string(),
                stud_id: Some("BI21119999".to_string()),
                staff_id: None,
                start,
                end,
                purpose: "Secret Thesis Defense".to_string(),
                status: BookingStatus::Upcoming,
                checkin_method: "QR".to_string(),
            },
        );
        assert_eq!(other_dto.id, "room-42");
        assert_eq!(other_dto.title, "Booked — Seminar Room 1");
        assert!(other_dto.extended_props.redacted);
        assert!(!other_dto.extended_props.is_own);
        assert!(other_dto.extended_props.purpose.is_none());
        assert!(other_dto.extended_props.owner_id.is_none());

        let admin_dto = build_calendar_event_dto(
            &admin,
            RawCalendarEvent {
                composite_id: "room-42".to_string(),
                booking_id: 42,
                booking_type: "room",
                room_id: 1,
                room_name: "Seminar Room 1".to_string(),
                stud_id: Some("BI21119999".to_string()),
                staff_id: None,
                start,
                end,
                purpose: "Secret Thesis Defense".to_string(),
                status: BookingStatus::Upcoming,
                checkin_method: "QR".to_string(),
            },
        );
        assert!(!admin_dto.extended_props.redacted);
        assert_eq!(
            admin_dto.extended_props.purpose.as_deref(),
            Some("Secret Thesis Defense")
        );
        assert_eq!(
            admin_dto.extended_props.owner_id.as_deref(),
            Some("BI21119999")
        );
    }
}
