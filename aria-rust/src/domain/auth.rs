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

impl UserRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Student => "student",
            Self::Staff => "staff",
            Self::Admin => "admin",
        }
    }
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

async fn verify_bcrypt_async(password: &str, hash: &str) -> bool {
    let pw = password.to_string();
    let h = hash.to_string();
    tokio::task::spawn_blocking(move || verify_bcrypt(&pw, &h))
        .await
        .unwrap_or(false)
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
        if !verify_bcrypt_async(password, &student.stud_password).await {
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
        if !verify_bcrypt_async(password, &staff.staff_password).await {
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
        if !verify_bcrypt_async(password, &admin.admin_password).await {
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

#[derive(Debug, Clone, Deserialize)]
pub struct RegisterUserInput {
    pub role: UserRole,
    pub user_id: String,
    pub name: String,
    pub email: String,
    pub contact_num: String,
    pub password: String,
}

/// Return true if `user_id` is not used by any student, staff, or admin account.
pub async fn is_user_id_available(pool: &PgPool, user_id: &str) -> Result<bool, AppError> {
    let trimmed = user_id.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let exists: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (SELECT 1 FROM student WHERE "StudID" = $1)
            OR EXISTS (SELECT 1 FROM staff WHERE "StaffID" = $1)
            OR EXISTS (SELECT 1 FROM admin WHERE "AdminID" = $1)
        "#,
    )
    .bind(trimmed)
    .fetch_one(pool)
    .await?;
    Ok(!exists)
}

/// Register a new student or staff account with `AccountStatus = 'Pending'` and bcrypt password hash.
pub async fn register_user(
    pool: &PgPool,
    input: RegisterUserInput,
) -> Result<AuthenticatedUser, AppError> {
    let user_id = input.user_id.trim();
    let name = input.name.trim();
    let email = input.email.trim();
    let contact = input.contact_num.trim();
    if user_id.is_empty() || name.is_empty() || email.is_empty() || input.password.len() < 6 {
        return Err(AppError::Validation(
            "user_id, name, email, and password (min 6 chars) are required".to_string(),
        ));
    }
    if input.role == UserRole::Admin {
        return Err(AppError::Forbidden(
            "admin accounts cannot self-register".to_string(),
        ));
    }
    if !is_user_id_available(pool, user_id).await? {
        return Err(AppError::Conflict(format!(
            "user_id {user_id} already exists"
        )));
    }

    let hashed = bcrypt::hash(&input.password, bcrypt::DEFAULT_COST)
        .map_err(|e| AppError::Internal(format!("bcrypt hash error: {e}")))?;

    match input.role {
        UserRole::Student => {
            sqlx::query(
                r#"
                INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
                VALUES ($1, $2, $3, $4, $5, 'Pending'::account_status)
                "#,
            )
            .bind(user_id)
            .bind(&hashed)
            .bind(name)
            .bind(email)
            .bind(contact)
            .execute(pool)
            .await?;
        }
        UserRole::Staff => {
            sqlx::query(
                r#"
                INSERT INTO staff ("StaffID", "StaffPassword", "StaffName", "StaffEmail", "StaffContactNum", "AccountStatus")
                VALUES ($1, $2, $3, $4, $5, 'Pending'::account_status)
                "#,
            )
            .bind(user_id)
            .bind(&hashed)
            .bind(name)
            .bind(email)
            .bind(contact)
            .execute(pool)
            .await?;
        }
        UserRole::Admin => unreachable!(),
    }

    Ok(AuthenticatedUser {
        user_id: user_id.to_string(),
        name: name.to_string(),
        email: email.to_string(),
        role: input.role,
        account_status: AccountStatus::Pending,
    })
}

/// Update `AccountStatus` for a student or staff account (admin-only).
pub async fn update_user_account_status(
    pool: &PgPool,
    role: UserRole,
    user_id: &str,
    status: AccountStatus,
) -> Result<(), AppError> {
    let affected = match role {
        UserRole::Student => {
            sqlx::query(r#"UPDATE student SET "AccountStatus" = $2 WHERE "StudID" = $1"#)
                .bind(user_id)
                .bind(status)
                .execute(pool)
                .await?
                .rows_affected()
        }
        UserRole::Staff => {
            sqlx::query(r#"UPDATE staff SET "AccountStatus" = $2 WHERE "StaffID" = $1"#)
                .bind(user_id)
                .bind(status)
                .execute(pool)
                .await?
                .rows_affected()
        }
        UserRole::Admin => {
            return Err(AppError::Validation(
                "admin accounts do not have an account_status".to_string(),
            ));
        }
    };
    if affected == 0 {
        return Err(AppError::NotFound(format!("user {user_id} not found")));
    }
    Ok(())
}
