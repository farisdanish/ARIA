use chrono::{Duration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::{
    domain::{
        auth::{AuthenticatedUser, UserRole},
        booking::BookingStatus,
    },
    error::AppError,
    middleware::auth::{constant_time_eq, generate_urlsafe_token, sha256_hex},
};

pub const QR_EARLY_CHECKIN_MINUTES: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookingType {
    Room,
    Event,
}

impl BookingType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Room => "room",
            Self::Event => "event",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IssuedQrToken {
    pub booking_id: i32,
    pub booking_type: BookingType,
    pub token: String,
    pub payload: String,
    pub issued_at: NaiveDateTime,
}

#[derive(Debug, Clone, Serialize)]
pub struct RedeemedQrResult {
    pub booking_id: i32,
    pub booking_type: BookingType,
    pub room_id: i32,
    pub status: BookingStatus,
    pub redeemed_at: NaiveDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
struct QrBookingRow {
    booking_id: i32,
    room_id: i32,
    stud_id: Option<String>,
    staff_id: Option<String>,
    start: NaiveDateTime,
    end: NaiveDateTime,
    status: BookingStatus,
    qr_token_hash: Option<String>,
    qr_token_redeemed_at: Option<NaiveDateTime>,
}

/// Issue or rotate a QR check-in token for an `Upcoming` booking.
/// Only the booking owner or an `Admin` may issue a token.
pub async fn issue_qr_token(
    pool: &PgPool,
    booking_type: BookingType,
    booking_id: i32,
    actor: &AuthenticatedUser,
    now: NaiveDateTime,
) -> Result<IssuedQrToken, AppError> {
    let mut tx = pool.begin().await?;

    let row = match booking_type {
        BookingType::Room => {
            sqlx::query_as::<_, QrBookingRow>(
                r#"
                SELECT "RBookID" AS booking_id, "RoomID" AS room_id, "StudID" AS stud_id,
                       "StaffID" AS staff_id, "Start" AS start, "End" AS end,
                       "RBookStatus" AS status, qr_token_hash, qr_token_redeemed_at
                FROM roombookings
                WHERE "RBookID" = $1
                FOR UPDATE
                "#,
            )
            .bind(booking_id)
            .fetch_optional(&mut *tx)
            .await?
        }
        BookingType::Event => {
            sqlx::query_as::<_, QrBookingRow>(
                r#"
                SELECT "EBookID" AS booking_id, "RoomID" AS room_id, "StudID" AS stud_id,
                       "StaffID" AS staff_id, "Start" AS start, "End" AS end,
                       "EbookStatus" AS status, qr_token_hash, qr_token_redeemed_at
                FROM eventbookings
                WHERE "EBookID" = $1
                FOR UPDATE
                "#,
            )
            .bind(booking_id)
            .fetch_optional(&mut *tx)
            .await?
        }
    }
    .ok_or_else(|| AppError::NotFound(format!("booking {booking_id} not found")))?;

    if actor.role != UserRole::Admin {
        let is_owner = row.stud_id.as_deref() == Some(actor.user_id.as_str())
            || row.staff_id.as_deref() == Some(actor.user_id.as_str());
        if !is_owner {
            return Err(AppError::Forbidden(
                "you do not have permission to issue a QR token for this booking".to_string(),
            ));
        }
    }

    if row.status != BookingStatus::Upcoming {
        return Err(AppError::Conflict(
            "QR tokens can only be issued for Upcoming bookings".to_string(),
        ));
    }

    let token = generate_urlsafe_token();
    let token_hash = sha256_hex(&token);

    match booking_type {
        BookingType::Room => {
            sqlx::query(
                r#"
                UPDATE roombookings
                SET qr_token_hash = $2, qr_token_issued_at = $3, qr_token_redeemed_at = NULL
                WHERE "RBookID" = $1
                "#,
            )
            .bind(booking_id)
            .bind(&token_hash)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        BookingType::Event => {
            sqlx::query(
                r#"
                UPDATE eventbookings
                SET qr_token_hash = $2, qr_token_issued_at = $3, qr_token_redeemed_at = NULL
                WHERE "EBookID" = $1
                "#,
            )
            .bind(booking_id)
            .bind(&token_hash)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
    }

    tx.commit().await?;

    let payload = format!(
        "/checkin/qr#token={token}&booking_id={booking_id}&type={}",
        booking_type.as_str()
    );

    Ok(IssuedQrToken {
        booking_id: row.booking_id,
        booking_type,
        token,
        payload,
        issued_at: now,
    })
}

/// Atomically validate and redeem a QR check-in token using `SELECT ... FOR UPDATE`.
pub async fn redeem_qr_token(
    pool: &PgPool,
    booking_type: BookingType,
    booking_id: i32,
    token: &str,
    expected_user_id: Option<&str>,
    now: NaiveDateTime,
) -> Result<RedeemedQrResult, AppError> {
    let mut tx = pool.begin().await?;

    let row = match booking_type {
        BookingType::Room => {
            sqlx::query_as::<_, QrBookingRow>(
                r#"
                SELECT "RBookID" AS booking_id, "RoomID" AS room_id, "StudID" AS stud_id,
                       "StaffID" AS staff_id, "Start" AS start, "End" AS end,
                       "RBookStatus" AS status, qr_token_hash, qr_token_redeemed_at
                FROM roombookings
                WHERE "RBookID" = $1
                FOR UPDATE
                "#,
            )
            .bind(booking_id)
            .fetch_optional(&mut *tx)
            .await?
        }
        BookingType::Event => {
            sqlx::query_as::<_, QrBookingRow>(
                r#"
                SELECT "EBookID" AS booking_id, "RoomID" AS room_id, "StudID" AS stud_id,
                       "StaffID" AS staff_id, "Start" AS start, "End" AS end,
                       "EbookStatus" AS status, qr_token_hash, qr_token_redeemed_at
                FROM eventbookings
                WHERE "EBookID" = $1
                FOR UPDATE
                "#,
            )
            .bind(booking_id)
            .fetch_optional(&mut *tx)
            .await?
        }
    }
    .ok_or_else(|| AppError::NotFound("Booking not found.".to_string()))?;

    let provided_hash = sha256_hex(token);
    let stored_hash = row.qr_token_hash.as_deref().unwrap_or("");
    if !constant_time_eq(&provided_hash, stored_hash) {
        return Err(AppError::Unauthorized("Invalid QR code.".to_string()));
    }

    if row.qr_token_redeemed_at.is_some() || row.status == BookingStatus::Completed {
        return Err(AppError::Conflict(
            "This booking QR code has already been used.".to_string(),
        ));
    }

    if row.status == BookingStatus::Cancelled {
        return Err(AppError::Conflict(
            "This booking has been cancelled.".to_string(),
        ));
    }

    let owner_id = row.stud_id.as_deref().or(row.staff_id.as_deref());
    if let Some(expected) = expected_user_id
        && owner_id != Some(expected)
    {
        return Err(AppError::Forbidden(
            "This QR code does not belong to your account.".to_string(),
        ));
    }

    let window_open = row.start - Duration::minutes(QR_EARLY_CHECKIN_MINUTES);
    if now < window_open {
        return Err(AppError::Validation(format!(
            "Check-in opens {QR_EARLY_CHECKIN_MINUTES} minutes before your booking."
        )));
    }
    if now > row.end {
        return Err(AppError::Validation(
            "Booking window has expired.".to_string(),
        ));
    }

    match booking_type {
        BookingType::Room => {
            sqlx::query(
                r#"
                UPDATE roombookings
                SET "RBookStatus" = 'Ongoing'::booking_status, qr_token_redeemed_at = $2
                WHERE "RBookID" = $1
                "#,
            )
            .bind(booking_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        BookingType::Event => {
            sqlx::query(
                r#"
                UPDATE eventbookings
                SET "EbookStatus" = 'Ongoing'::booking_status, qr_token_redeemed_at = $2
                WHERE "EBookID" = $1
                "#,
            )
            .bind(booking_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
    }

    sqlx::query(
        r#"
        INSERT INTO roomaccesslog ("RoomID", "StudID", "StaffID", "Status", "Timestamp")
        VALUES ($1, $2, $3, 1, $4)
        "#,
    )
    .bind(row.room_id)
    .bind(&row.stud_id)
    .bind(&row.staff_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(RedeemedQrResult {
        booking_id: row.booking_id,
        booking_type,
        room_id: row.room_id,
        status: BookingStatus::Ongoing,
        redeemed_at: now,
        actor_id: row.stud_id.or(row.staff_id),
    })
}
