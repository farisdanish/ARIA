use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::{
    config::now_myt,
    domain::auth::{AuthenticatedUser, UserRole},
    error::AppError,
};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Announcement {
    #[sqlx(rename = "AnnounceID")]
    pub announce_id: i32,
    #[sqlx(rename = "AdminID")]
    pub admin_id: String,
    #[sqlx(rename = "PostDate")]
    pub post_date: NaiveDateTime,
    #[sqlx(rename = "Title")]
    pub title: String,
    #[sqlx(rename = "Content")]
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAnnouncementInput {
    pub title: String,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAnnouncementInput {
    pub title: Option<String>,
    pub content: Option<String>,
}

pub async fn list_announcements(pool: &PgPool) -> Result<Vec<Announcement>, AppError> {
    let rows = sqlx::query_as::<_, Announcement>(
        r#"
        SELECT "AnnounceID", "AdminID", "PostDate", "Title", "Content"
        FROM announcement
        ORDER BY "PostDate" DESC
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_announcement(
    pool: &PgPool,
    admin_id: &str,
    input: CreateAnnouncementInput,
) -> Result<Announcement, AppError> {
    if input.title.trim().is_empty() || input.content.trim().is_empty() {
        return Err(AppError::Validation(
            "title and content are required".to_string(),
        ));
    }

    let row = sqlx::query_as::<_, Announcement>(
        r#"
        INSERT INTO announcement ("AdminID", "PostDate", "Title", "Content")
        VALUES ($1, $2, $3, $4)
        RETURNING "AnnounceID", "AdminID", "PostDate", "Title", "Content"
        "#,
    )
    .bind(admin_id)
    .bind(now_myt())
    .bind(input.title.trim())
    .bind(input.content.trim())
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn update_announcement(
    pool: &PgPool,
    announce_id: i32,
    input: UpdateAnnouncementInput,
) -> Result<Announcement, AppError> {
    let existing = sqlx::query_as::<_, Announcement>(
        r#"
        SELECT "AnnounceID", "AdminID", "PostDate", "Title", "Content"
        FROM announcement
        WHERE "AnnounceID" = $1
        "#,
    )
    .bind(announce_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("announcement {announce_id} not found")))?;

    let title = input
        .title
        .map(|s| s.trim().to_string())
        .unwrap_or(existing.title);
    let content = input
        .content
        .map(|s| s.trim().to_string())
        .unwrap_or(existing.content);
    if title.is_empty() || content.is_empty() {
        return Err(AppError::Validation(
            "title and content cannot be empty".to_string(),
        ));
    }

    let row = sqlx::query_as::<_, Announcement>(
        r#"
        UPDATE announcement
        SET "Title" = $2, "Content" = $3
        WHERE "AnnounceID" = $1
        RETURNING "AnnounceID", "AdminID", "PostDate", "Title", "Content"
        "#,
    )
    .bind(announce_id)
    .bind(title)
    .bind(content)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn delete_announcement(pool: &PgPool, announce_id: i32) -> Result<(), AppError> {
    let res = sqlx::query(r#"DELETE FROM announcement WHERE "AnnounceID" = $1"#)
        .bind(announce_id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "announcement {announce_id} not found"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Feedback {
    #[sqlx(rename = "FeedbackID")]
    pub feedback_id: i32,
    #[sqlx(rename = "StudID")]
    pub stud_id: Option<String>,
    #[sqlx(rename = "StaffID")]
    pub staff_id: Option<String>,
    #[sqlx(rename = "Subject")]
    pub subject: String,
    #[sqlx(rename = "Content")]
    pub content: String,
    #[sqlx(rename = "PostDate")]
    pub post_date: NaiveDateTime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateFeedbackInput {
    pub subject: String,
    pub content: String,
}

pub async fn list_feedback(pool: &PgPool) -> Result<Vec<Feedback>, AppError> {
    let rows = sqlx::query_as::<_, Feedback>(
        r#"
        SELECT "FeedbackID", "StudID", "StaffID", "Subject", "Content", "PostDate"
        FROM feedback
        ORDER BY "PostDate" DESC
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_feedback(
    pool: &PgPool,
    actor: &AuthenticatedUser,
    input: CreateFeedbackInput,
) -> Result<Feedback, AppError> {
    if input.subject.trim().is_empty() || input.content.trim().is_empty() {
        return Err(AppError::Validation(
            "subject and content are required".to_string(),
        ));
    }

    let (stud_id, staff_id) = match actor.role {
        UserRole::Student => (Some(actor.user_id.as_str()), None),
        UserRole::Staff => (None, Some(actor.user_id.as_str())),
        UserRole::Admin => (None, None),
    };

    let row = sqlx::query_as::<_, Feedback>(
        r#"
        INSERT INTO feedback ("StudID", "StaffID", "Subject", "Content", "PostDate")
        VALUES ($1, $2, $3, $4, $5)
        RETURNING "FeedbackID", "StudID", "StaffID", "Subject", "Content", "PostDate"
        "#,
    )
    .bind(stud_id)
    .bind(staff_id)
    .bind(input.subject.trim())
    .bind(input.content.trim())
    .bind(now_myt())
    .fetch_one(pool)
    .await?;
    Ok(row)
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Report {
    #[sqlx(rename = "ReportID")]
    pub report_id: i32,
    #[sqlx(rename = "ReportTitle")]
    pub report_title: Option<String>,
    #[sqlx(rename = "RoomID")]
    pub room_id: Option<i32>,
    #[sqlx(rename = "totalNumBookings")]
    pub total_num_bookings: Option<i32>,
    #[sqlx(rename = "totalHoursBooked")]
    pub total_hours_booked: Option<f64>,
    #[sqlx(rename = "MonthYear")]
    pub month_year: Option<NaiveDate>,
    #[sqlx(rename = "StudID")]
    pub stud_id: Option<String>,
    #[sqlx(rename = "StaffID")]
    pub staff_id: Option<String>,
    #[sqlx(rename = "Subject")]
    pub subject: Option<String>,
    #[sqlx(rename = "Content")]
    pub content: Option<String>,
    #[sqlx(rename = "PostDate")]
    pub post_date: Option<NaiveDateTime>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateReportInput {
    pub report_title: Option<String>,
    pub room_id: Option<i32>,
    pub total_num_bookings: Option<i32>,
    pub total_hours_booked: Option<f64>,
    pub month_year: Option<NaiveDate>,
    pub stud_id: Option<String>,
    pub staff_id: Option<String>,
    pub subject: Option<String>,
    pub content: Option<String>,
}

pub async fn list_reports(pool: &PgPool) -> Result<Vec<Report>, AppError> {
    let rows = sqlx::query_as::<_, Report>(
        r#"
        SELECT "ReportID", "ReportTitle", "RoomID", "totalNumBookings", "totalHoursBooked",
               "MonthYear", "StudID", "StaffID", "Subject", "Content", "PostDate"
        FROM report
        ORDER BY "ReportID" DESC
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_report(pool: &PgPool, input: CreateReportInput) -> Result<Report, AppError> {
    let row = sqlx::query_as::<_, Report>(
        r#"
        INSERT INTO report (
            "ReportTitle", "RoomID", "totalNumBookings", "totalHoursBooked",
            "MonthYear", "StudID", "StaffID", "Subject", "Content", "PostDate"
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        RETURNING "ReportID", "ReportTitle", "RoomID", "totalNumBookings", "totalHoursBooked",
                  "MonthYear", "StudID", "StaffID", "Subject", "Content", "PostDate"
        "#,
    )
    .bind(input.report_title)
    .bind(input.room_id)
    .bind(input.total_num_bookings.unwrap_or(0))
    .bind(input.total_hours_booked.unwrap_or(0.0))
    .bind(input.month_year)
    .bind(input.stud_id)
    .bind(input.staff_id)
    .bind(input.subject)
    .bind(input.content)
    .bind(now_myt())
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn delete_report(pool: &PgPool, report_id: i32) -> Result<(), AppError> {
    let res = sqlx::query(r#"DELETE FROM report WHERE "ReportID" = $1"#)
        .bind(report_id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("report {report_id} not found")));
    }
    Ok(())
}

pub async fn delete_access_log(pool: &PgPool, rma_id: i32) -> Result<(), AppError> {
    let res = sqlx::query(r#"DELETE FROM roomaccesslog WHERE "rmaID" = $1"#)
        .bind(rma_id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("access log {rma_id} not found")));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct DemoVisitLog {
    pub id: i32,
    #[sqlx(rename = "Timestamp")]
    pub timestamp: NaiveDateTime,
    #[sqlx(rename = "GuestID")]
    pub guest_id: String,
    #[sqlx(rename = "Action")]
    pub action: String,
    #[sqlx(rename = "Message")]
    pub message: String,
    #[sqlx(rename = "IPAddress")]
    pub ip_address: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateDemoVisitLogInput {
    pub guest_id: String,
    pub action: String,
    pub message: String,
    pub ip_address: Option<String>,
}

pub async fn list_demo_visit_logs(pool: &PgPool) -> Result<Vec<DemoVisitLog>, AppError> {
    let rows = sqlx::query_as::<_, DemoVisitLog>(
        r#"
        SELECT id, "Timestamp", "GuestID", "Action", "Message", "IPAddress"
        FROM demo_visit_log
        ORDER BY "Timestamp" DESC
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_demo_visit_log(
    pool: &PgPool,
    input: CreateDemoVisitLogInput,
) -> Result<DemoVisitLog, AppError> {
    if input.guest_id.trim().is_empty()
        || input.action.trim().is_empty()
        || input.message.trim().is_empty()
    {
        return Err(AppError::Validation(
            "guest_id, action, and message are required".to_string(),
        ));
    }

    let row = sqlx::query_as::<_, DemoVisitLog>(
        r#"
        INSERT INTO demo_visit_log ("Timestamp", "GuestID", "Action", "Message", "IPAddress")
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id, "Timestamp", "GuestID", "Action", "Message", "IPAddress"
        "#,
    )
    .bind(now_myt())
    .bind(input.guest_id.trim())
    .bind(input.action.trim())
    .bind(input.message.trim())
    .bind(input.ip_address)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn delete_demo_visit_log(pool: &PgPool, log_id: i32) -> Result<(), AppError> {
    let res = sqlx::query("DELETE FROM demo_visit_log WHERE id = $1")
        .bind(log_id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "demo visit log {log_id} not found"
        )));
    }
    Ok(())
}

pub async fn clear_demo_visit_logs(pool: &PgPool) -> Result<u64, AppError> {
    let res = sqlx::query("DELETE FROM demo_visit_log")
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
