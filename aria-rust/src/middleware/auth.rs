use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use redis::AsyncCommands;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{
    domain::auth::{AuthenticatedUser, UserRole},
    error::AppError,
    state::AppState,
};

/// Constant-time string equality that always rejects an empty expected secret.
pub fn constant_time_eq(provided: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    provided.len() == expected.len() && bool::from(provided.as_bytes().ct_eq(expected.as_bytes()))
}

/// Generate a cryptographically secure 32-byte URL-safe token (no padding).
pub fn generate_urlsafe_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Compute lowercase hex SHA-256 digest of a token string.
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn session_key(token: &str) -> String {
    format!("session:{}", sha256_hex(token))
}

fn extract_bearer_token(parts: &Parts) -> Option<&str> {
    let header_val = parts.headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = header_val.strip_prefix("Bearer ")?.trim();
    if token.is_empty() { None } else { Some(token) }
}

/// Persist an opaque user session in Valkey and return the plaintext bearer token.
pub async fn create_session(
    state: &AppState,
    user: &AuthenticatedUser,
) -> Result<String, AppError> {
    let token = generate_urlsafe_token();
    let key = session_key(&token);
    let payload = serde_json::to_string(user)
        .map_err(|e| AppError::Internal(format!("failed to serialize session: {e}")))?;

    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey connection error: {e}")))?;

    conn.set_ex::<_, _, ()>(&key, payload, state.session_ttl_secs)
        .await
        .map_err(|e| AppError::Internal(format!("valkey session write error: {e}")))?;

    let index_key = format!("aria:api_sessions:{}:{}", user.role.as_str(), user.user_id);
    let _: redis::RedisResult<i64> = conn.sadd(&index_key, &key).await;
    let _: redis::RedisResult<bool> = conn.expire(&index_key, state.session_ttl_secs as i64).await;

    Ok(token)
}

/// Revoke an active user session token in Valkey.
pub async fn revoke_session(state: &AppState, token: &str) -> Result<(), AppError> {
    let key = session_key(token);
    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey connection error: {e}")))?;

    conn.del::<_, ()>(&key)
        .await
        .map_err(|e| AppError::Internal(format!("valkey session delete error: {e}")))?;

    Ok(())
}

async fn load_session_user(
    state: &AppState,
    token: &str,
) -> Result<Option<AuthenticatedUser>, AppError> {
    let key = session_key(token);
    let mut conn = state
        .valkey
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| AppError::Internal(format!("valkey connection error: {e}")))?;

    let raw: Option<String> = conn
        .get(&key)
        .await
        .map_err(|e| AppError::Internal(format!("valkey session read error: {e}")))?;

    match raw {
        Some(json) => {
            let user = serde_json::from_str::<AuthenticatedUser>(&json)
                .map_err(|e| AppError::Internal(format!("corrupt session payload: {e}")))?;
            Ok(Some(user))
        }
        None => Ok(None),
    }
}

/// Extractor requiring a valid Valkey-backed user session (`Authorization: Bearer <session_token>`).
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: AuthenticatedUser,
    pub token: String,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_bearer_token(parts)
            .ok_or_else(|| AppError::Unauthorized("missing bearer token".to_string()))?
            .to_string();

        let user = load_session_user(state, &token)
            .await?
            .ok_or_else(|| AppError::Unauthorized("invalid or expired session".to_string()))?;

        Ok(Self { user, token })
    }
}

/// Extractor requiring an authenticated `Admin` user session.
#[derive(Debug, Clone)]
pub struct AdminUser(pub AuthenticatedUser);

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser { user, .. } = AuthUser::from_request_parts(parts, state).await?;
        if user.role != UserRole::Admin {
            return Err(AppError::Forbidden("admin role required".to_string()));
        }
        Ok(Self(user))
    }
}

/// Extractor requiring a valid per-device hashed token (`device_tokens` table)
/// or an explicitly enabled legacy `DEVICE_API_TOKEN`.
#[derive(Debug, Clone, Copy)]
pub struct DeviceAuth {
    pub room_id: Option<i32>,
    pub token_id: Option<i32>,
}

impl DeviceAuth {
    /// Enforce that a room-bound device token matches the requested `target_room_id`.
    pub fn ensure_room(&self, target_room_id: i32) -> Result<(), AppError> {
        if let Some(bound_room_id) = self.room_id
            && bound_room_id != target_room_id
        {
            return Err(AppError::Forbidden(format!(
                "device token is bound to room {bound_room_id}, not room {target_room_id}"
            )));
        }
        Ok(())
    }
}

impl FromRequestParts<AppState> for DeviceAuth {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_bearer_token(parts)
            .ok_or_else(|| AppError::Unauthorized("missing device bearer token".to_string()))?;

        let token_hash = sha256_hex(token);
        if let Ok(Some((id, room_id))) = sqlx::query_as::<_, (i32, i32)>(
            r#"
            SELECT id, room_id
            FROM device_tokens
            WHERE token_hash = $1 AND revoked_at IS NULL
            "#,
        )
        .bind(&token_hash)
        .fetch_optional(&state.db)
        .await
        {
            return Ok(Self {
                room_id: Some(room_id),
                token_id: Some(id),
            });
        }

        if state.config.allow_legacy_device_token
            && constant_time_eq(token, &state.device_api_token)
        {
            return Ok(Self {
                room_id: None,
                token_id: None,
            });
        }

        Err(AppError::Unauthorized("invalid device token".to_string()))
    }
}

/// Extractor accepting either a valid user session or a valid device token.
#[derive(Debug, Clone)]
pub enum SessionOrDevice {
    Session(AuthenticatedUser),
    Device,
}

impl FromRequestParts<AppState> for SessionOrDevice {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_bearer_token(parts)
            .ok_or_else(|| AppError::Unauthorized("missing bearer token".to_string()))?;

        if constant_time_eq(token, &state.device_api_token) {
            return Ok(Self::Device);
        }

        if let Some(user) = load_session_user(state, token).await? {
            return Ok(Self::Session(user));
        }

        Err(AppError::Unauthorized(
            "invalid session or device token".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_rejects_empty_expected_secret() {
        assert!(!constant_time_eq("", ""));
        assert!(!constant_time_eq("abc", ""));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(constant_time_eq("secret-token", "secret-token"));
    }

    #[test]
    fn generated_tokens_are_unique_and_urlsafe() {
        let t1 = generate_urlsafe_token();
        let t2 = generate_urlsafe_token();
        assert_ne!(t1, t2);
        assert!(t1.len() >= 40);
        assert_eq!(sha256_hex(&t1).len(), 64);
    }
}
