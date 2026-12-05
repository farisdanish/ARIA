use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};

use crate::{
    domain::auth::{AccountStatus, UserRole, update_user_account_status},
    error::AppError,
    middleware::{auth::AdminUser, web_session::revoke_user_sessions},
    routes::device::DeviceBookingItem,
    state::AppState,
};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AdminStudentItem {
    #[serde(rename = "StudID")]
    #[sqlx(rename = "StudID")]
    pub stud_id: String,
    #[serde(rename = "StudName")]
    #[sqlx(rename = "StudName")]
    pub stud_name: String,
    #[serde(rename = "StudEmail")]
    #[sqlx(rename = "StudEmail")]
    pub stud_email: String,
    #[serde(rename = "StudContactNum")]
    #[sqlx(rename = "StudContactNum")]
    pub stud_contact_num: String,
    #[serde(rename = "AccountStatus")]
    #[sqlx(rename = "AccountStatus")]
    pub account_status: AccountStatus,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AdminStaffItem {
    #[serde(rename = "StaffID")]
    #[sqlx(rename = "StaffID")]
    pub staff_id: String,
    #[serde(rename = "StaffName")]
    #[sqlx(rename = "StaffName")]
    pub staff_name: String,
    #[serde(rename = "StaffEmail")]
    #[sqlx(rename = "StaffEmail")]
    pub staff_email: String,
    #[serde(rename = "StaffContactNum")]
    #[sqlx(rename = "StaffContactNum")]
    pub staff_contact_num: String,
    #[serde(rename = "AccountStatus")]
    #[sqlx(rename = "AccountStatus")]
    pub account_status: AccountStatus,
}

pub async fn list_students(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<AdminStudentItem>>, AppError> {
    let rows = sqlx::query_as::<_, AdminStudentItem>(
        r#"
        SELECT "StudID", "StudName", "StudEmail", "StudContactNum", "AccountStatus"
        FROM student
        ORDER BY "StudID" ASC
        "#,
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

pub async fn get_student(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(stud_id): Path<String>,
) -> Result<Json<AdminStudentItem>, AppError> {
    let row = sqlx::query_as::<_, AdminStudentItem>(
        r#"
        SELECT "StudID", "StudName", "StudEmail", "StudContactNum", "AccountStatus"
        FROM student
        WHERE "StudID" = $1
        "#,
    )
    .bind(&stud_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Student {stud_id} not found")))?;

    Ok(Json(row))
}

pub async fn list_staff(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> Result<Json<Vec<AdminStaffItem>>, AppError> {
    let rows = sqlx::query_as::<_, AdminStaffItem>(
        r#"
        SELECT "StaffID", "StaffName", "StaffEmail", "StaffContactNum", "AccountStatus"
        FROM staff
        ORDER BY "StaffID" ASC
        "#,
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

pub async fn get_staff(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(staff_id): Path<String>,
) -> Result<Json<AdminStaffItem>, AppError> {
    let row = sqlx::query_as::<_, AdminStaffItem>(
        r#"
        SELECT "StaffID", "StaffName", "StaffEmail", "StaffContactNum", "AccountStatus"
        FROM staff
        WHERE "StaffID" = $1
        "#,
    )
    .bind(&staff_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Staff {staff_id} not found")))?;

    Ok(Json(row))
}

pub async fn get_room_booking(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(rbook_id): Path<i32>,
) -> Result<Json<DeviceBookingItem>, AppError> {
    let row = sqlx::query_as::<_, DeviceBookingItem>(
        r#"
        SELECT "RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus"
        FROM roombookings
        WHERE "RBookID" = $1
        "#,
    )
    .bind(rbook_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Room booking {rbook_id} not found")))?;

    Ok(Json(row))
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserStatusInput {
    pub account_status: AccountStatus,
}

pub async fn update_user_status(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path((role, user_id)): Path<(String, String)>,
    Json(payload): Json<UpdateUserStatusInput>,
) -> Result<StatusCode, AppError> {
    let parsed_role = match role.to_ascii_lowercase().as_str() {
        "student" => UserRole::Student,
        "staff" => UserRole::Staff,
        _ => {
            return Err(AppError::Validation(
                "role must be 'student' or 'staff'".to_string(),
            ));
        }
    };
    update_user_account_status(&state.db, parsed_role, &user_id, payload.account_status).await?;
    if payload.account_status == AccountStatus::Rejected {
        revoke_user_sessions(&state, parsed_role, &user_id).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
