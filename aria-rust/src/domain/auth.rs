use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "account_status")]
pub enum AccountStatus {
    Pending,
    Approved,
    Rejected,
}

impl std::fmt::Display for AccountStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Pending => "Pending",
            Self::Approved => "Approved",
            Self::Rejected => "Rejected",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    Student,
    Staff,
    Admin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthenticatedUser {
    pub user_id: String,
    pub name: String,
    pub email: String,
    pub role: UserRole,
    pub account_status: AccountStatus,
}

#[derive(Debug, sqlx::FromRow)]
struct StudentRow {
    #[sqlx(rename = "StudID")]
    stud_id: String,
    #[sqlx(rename = "StudPassword")]
    stud_password: String,
    #[sqlx(rename = "StudName")]
    stud_name: String,
    #[sqlx(rename = "StudEmail")]
    stud_email: String,
    #[sqlx(rename = "AccountStatus")]
    account_status: AccountStatus,
}

#[derive(Debug, sqlx::FromRow)]
struct StaffRow {
    #[sqlx(rename = "StaffID")]
    staff_id: String,
    #[sqlx(rename = "StaffPassword")]
    staff_password: String,
    #[sqlx(rename = "StaffName")]
    staff_name: String,
    #[sqlx(rename = "StaffEmail")]
    staff_email: String,
    #[sqlx(rename = "AccountStatus")]
    account_status: AccountStatus,
}

#[derive(Debug, sqlx::FromRow)]
struct AdminRow {
    #[sqlx(rename = "AdminID")]
    admin_id: String,
    #[sqlx(rename = "AdminPassword")]
    admin_password: String,
    #[sqlx(rename = "AdminName")]
    admin_name: String,
    #[sqlx(rename = "AdminEmail")]
    admin_email: String,
}

/// Verify a plaintext password against a Python/bcrypt hash.
pub fn verify_bcrypt(password: &str, hash: &str) -> bool {
    bcrypt::verify(password, hash).unwrap_or(false)
}

/// Authenticate a user across `student`, `staff`, and `admin` tables.
///
/// Mirrors `AuthService.authenticate_user`:
/// - Student/Staff accounts must have `AccountStatus == Approved`.
/// - Password is verified against existing bcrypt hashes without re-hashing.
pub async fn authenticate_user(
    pool: &PgPool,
    user_id: &str,
    password: &str,
) -> Result<AuthenticatedUser, AppError> {
    if let Some(student) = sqlx::query_as::<_, StudentRow>(
        r#"
        SELECT "StudID", "StudPassword", "StudName", "StudEmail", "AccountStatus"
        FROM student
        WHERE "StudID" = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    {
        if student.account_status != AccountStatus::Approved {
            return Err(AppError::AccountNotApproved(
                student.account_status.to_string(),
            ));
        }
        if !verify_bcrypt(password, &student.stud_password) {
            return Err(AppError::InvalidCredentials);
        }
        return Ok(AuthenticatedUser {
            user_id: student.stud_id,
            name: student.stud_name,
            email: student.stud_email,
            role: UserRole::Student,
            account_status: student.account_status,
        });
    }

    if let Some(staff) = sqlx::query_as::<_, StaffRow>(
        r#"
        SELECT "StaffID", "StaffPassword", "StaffName", "StaffEmail", "AccountStatus"
        FROM staff
        WHERE "StaffID" = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    {
        if staff.account_status != AccountStatus::Approved {
            return Err(AppError::AccountNotApproved(
                staff.account_status.to_string(),
            ));
        }
        if !verify_bcrypt(password, &staff.staff_password) {
            return Err(AppError::InvalidCredentials);
        }
        return Ok(AuthenticatedUser {
            user_id: staff.staff_id,
            name: staff.staff_name,
            email: staff.staff_email,
            role: UserRole::Staff,
            account_status: staff.account_status,
        });
    }

    if let Some(admin) = sqlx::query_as::<_, AdminRow>(
        r#"
        SELECT "AdminID", "AdminPassword", "AdminName", "AdminEmail"
        FROM admin
        WHERE "AdminID" = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    {
        if !verify_bcrypt(password, &admin.admin_password) {
            return Err(AppError::InvalidCredentials);
        }
        return Ok(AuthenticatedUser {
            user_id: admin.admin_id,
            name: admin.admin_name,
            email: admin.admin_email,
            role: UserRole::Admin,
            account_status: AccountStatus::Approved,
        });
    }

    Err(AppError::InvalidCredentials)
}
