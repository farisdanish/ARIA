use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    domain::auth::{AuthenticatedUser, UserRole},
    error::AppError,
    middleware::auth::{constant_time_eq, generate_urlsafe_token, sha256_hex},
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

fn user_sessions_index_key(role: UserRole, user_id: &str) -> String {
    format!("aria:user_sessions:{}:{}", role.as_str(), user_id)
}

fn api_sessions_index_key(role: UserRole, user_id: &str) -> String {
    format!("aria:api_sessions:{}:{}", role.as_str(), user_id)
}

fn flash_key(token: &str) -> String {
    format!("aria:flash:{}", sha256_hex(token))
}

/// Validate a submitted CSRF token against the active web session in constant time.
pub fn verify_csrf_token(session: &WebSessionRecord, candidate: &str) -> Result<(), AppError> {
    if !constant_time_eq(candidate.trim(), &session.csrf_token) {
        return Err(AppError::Forbidden(
            "Invalid or missing CSRF token".to_string(),
        ));
    }
    Ok(())
}

/// Revoke all active web and API bearer sessions for a user (e.g. on account rejection).
pub async fn revoke_user_sessions(
    state: &AppState,
    role: UserRole,
    user_id: &str,
) -> Result<(), AppError> {
    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;

    for idx_key in [
        user_sessions_index_key(role, user_id),
        api_sessions_index_key(role, user_id),
    ] {
        let members: Vec<String> = conn.smembers(&idx_key).await.unwrap_or_default();
        for key in members {
            let _: redis::RedisResult<i64> = conn.del(&key).await;
        }
        let _: redis::RedisResult<i64> = conn.del(&idx_key).await;
    }

    Ok(())
}

/// Queue a flash message for the current browser session.
pub async fn push_flash(
    state: &AppState,
    jar: &CookieJar,
    category: &str,
    message: &str,
) -> Result<(), AppError> {
    let Some(cookie) = jar.get(WEB_SESSION_COOKIE) else {
        return Ok(());
    };
    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;
    let payload = serde_json::to_string(&(category, message))
        .map_err(|e| AppError::Internal(format!("serialize flash: {e}")))?;
    let key = flash_key(cookie.value());
    let _: redis::RedisResult<i64> = conn.rpush(&key, payload).await;
    let _: redis::RedisResult<bool> = conn.expire(&key, 300).await;
    Ok(())
}

/// Pop all pending flash messages for the current browser session.
pub async fn pop_flashes(
    state: &AppState,
    jar: &CookieJar,
) -> Result<Vec<(String, String)>, AppError> {
    let Some(cookie) = jar.get(WEB_SESSION_COOKIE) else {
        return Ok(Vec::new());
    };
    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey conn: {e}")))?;
    let key = flash_key(cookie.value());
    let items: Vec<String> = conn.lrange(&key, 0, -1).await.unwrap_or_default();
    if !items.is_empty() {
        let _: redis::RedisResult<i64> = conn.del(&key).await;
    }
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        if let Ok(pair) = serde_json::from_str::<(String, String)>(&raw) {
            out.push(pair);
        }
    }
    Ok(out)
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
    let sess_key = web_session_key(&token);
    conn.set_ex::<_, _, ()>(&sess_key, payload, state.session_ttl_secs)
        .await
        .map_err(|e| AppError::Internal(format!("valkey set web session: {e}")))?;

    let idx_key = user_sessions_index_key(user.role, &user.user_id);
    let _: redis::RedisResult<i64> = conn.sadd(&idx_key, &sess_key).await;
    let _: redis::RedisResult<bool> = conn.expire(&idx_key, state.session_ttl_secs as i64).await;

    let mut cookie = Cookie::new(WEB_SESSION_COOKIE, token);
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Lax);
    cookie.set_secure(state.config.cookie_secure);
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
