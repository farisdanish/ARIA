use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    domain::auth::{AuthenticatedUser, UserRole},
    error::AppError,
    middleware::auth::{generate_urlsafe_token, sha256_hex},
    state::AppState,
};

pub const WEB_SESSION_COOKIE: &str = "aria_session";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSessionRecord {
    pub user: AuthenticatedUser,
    pub csrf_token: String,
}

fn web_session_key(token: &str) -> String {
    format!("web_session:{}", sha256_hex(token))
}

/// Persist a browser cookie session in Valkey and return the updated `CookieJar`.
pub async fn set_web_session(
    state: &AppState,
    jar: CookieJar,
    user: &AuthenticatedUser,
) -> Result<CookieJar, AppError> {
    let token = generate_urlsafe_token();
    let csrf_token = generate_urlsafe_token();
    let record = WebSessionRecord {
        user: user.clone(),
        csrf_token,
    };
    let payload = serde_json::to_string(&record)
        .map_err(|e| AppError::Internal(format!("serialize web session: {e}")))?;

    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;
    conn.set_ex::<_, _, ()>(web_session_key(&token), payload, state.session_ttl_secs)
        .await
        .map_err(|e| AppError::Internal(format!("valkey set web session: {e}")))?;

    let mut cookie = Cookie::new(WEB_SESSION_COOKIE, token);
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Lax);
    cookie.set_path("/");
    Ok(jar.add(cookie))
}

/// Load the authenticated browser user from the `aria_session` cookie (if present & valid).
pub async fn load_web_session(
    state: &AppState,
    jar: &CookieJar,
) -> Result<Option<WebSessionRecord>, AppError> {
    let Some(cookie) = jar.get(WEB_SESSION_COOKIE) else {
        return Ok(None);
    };
    let token = cookie.value().trim();
    if token.is_empty() {
        return Ok(None);
    }

    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;
    let raw: Option<String> = conn
        .get(web_session_key(token))
        .await
        .map_err(|e| AppError::Internal(format!("valkey get web session: {e}")))?;
    match raw {
        Some(json_str) => {
            let rec: WebSessionRecord = serde_json::from_str(&json_str)
                .map_err(|e| AppError::Internal(format!("corrupt web session: {e}")))?;
            Ok(Some(rec))
        }
        None => Ok(None),
    }
}

/// Revoke a browser cookie session in Valkey and expire the cookie.
pub async fn clear_web_session(state: &AppState, jar: CookieJar) -> Result<CookieJar, AppError> {
    if let Some(cookie) = jar.get(WEB_SESSION_COOKIE) {
        let mut conn = state
            .valkey
            .get_multiplexed_async_connection()
            .await
            .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;
        let _: redis::RedisResult<i64> = conn.del(web_session_key(cookie.value())).await;
    }
    let mut removal = Cookie::from(WEB_SESSION_COOKIE);
    removal.set_path("/");
    Ok(jar.remove(removal))
}

/// Build a Jinja2/MiniJinja-compatible `user` template object matching Flask-Login's `current_user`.
pub fn user_template_value(user: Option<&AuthenticatedUser>) -> Value {
    match user {
        Some(u) => json!({
            "is_authenticated": true,
            "user_id": u.user_id,
            "name": u.name,
            "email": u.email,
            "role": u.role,
            "is_student": u.role == UserRole::Student,
            "is_staff": u.role == UserRole::Staff,
            "is_admin": u.role == UserRole::Admin,
            "StudID": if u.role == UserRole::Student { Some(&u.user_id) } else { None },
            "StudName": if u.role == UserRole::Student { Some(&u.name) } else { None },
            "StudEmail": if u.role == UserRole::Student { Some(&u.email) } else { None },
            "StaffID": if u.role == UserRole::Staff { Some(&u.user_id) } else { None },
            "StaffName": if u.role == UserRole::Staff { Some(&u.name) } else { None },
            "StaffEmail": if u.role == UserRole::Staff { Some(&u.email) } else { None },
            "AdminID": if u.role == UserRole::Admin { Some(&u.user_id) } else { None },
            "AdminName": if u.role == UserRole::Admin { Some(&u.name) } else { None },
            "AdminEmail": if u.role == UserRole::Admin { Some(&u.email) } else { None },
        }),
        None => json!({
            "is_authenticated": false,
            "is_student": false,
            "is_staff": false,
            "is_admin": false,
        }),
    }
}
