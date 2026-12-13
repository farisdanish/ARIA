use std::time::Duration;

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{Duration as ChronoDuration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::{
    config::now_myt,
    domain::booking::format_myt_iso,
    error::AppError,
    middleware::auth::{generate_urlsafe_token, sha256_hex},
    state::AppState,
};

pub const DEMO_COOKIE_NAME: &str = "aria_demo_session";
pub const DEMO_SESSION_HOURS: i64 = 1;
pub const DEMO_REQUIRED_SAMPLES: usize = 5;
pub const DEMO_FRAME_INTERVAL_MS: u64 = 600;
const MAX_CONCURRENT_DEMO_SESSIONS: i64 = 20;
const DEMO_VERIFY_THRESHOLD: f64 = 0.65;

#[derive(Debug, FromRow)]
struct GuestRow {
    #[sqlx(rename = "GuestID")]
    guest_id: String,
    #[sqlx(rename = "ExpiresAt")]
    expires_at: NaiveDateTime,
    #[sqlx(rename = "Status")]
    status: String,
}

#[derive(Debug, Serialize)]
pub struct DemoPageState {
    pub demo_state: String,
    pub sample_count: usize,
    pub expires_at: Option<String>,
}

impl Default for DemoPageState {
    fn default() -> Self {
        Self {
            demo_state: "no_session".to_string(),
            sample_count: 0,
            expires_at: None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct DemoImagePayload {
    pub image: String,
}

async fn load_guest_from_cookie(
    state: &AppState,
    jar: &CookieJar,
    include_expired: bool,
) -> Result<Option<GuestRow>, AppError> {
    let Some(cookie) = jar.get(DEMO_COOKIE_NAME) else {
        return Ok(None);
    };
    let token_hash = sha256_hex(cookie.value());
    let row = sqlx::query_as::<_, GuestRow>(
        r#"
        SELECT "GuestID", "ExpiresAt", "Status"::text AS "Status"
        FROM guest_user
        WHERE "TokenHash" = $1
        LIMIT 1
        "#,
    )
    .bind(token_hash)
    .fetch_optional(&state.db)
    .await?;

    let Some(guest) = row else {
        return Ok(None);
    };
    if !include_expired && guest.expires_at < now_myt() {
        return Ok(None);
    }
    Ok(Some(guest))
}

async fn load_guest_embeddings(
    state: &AppState,
    guest_id: &str,
) -> Result<Vec<Vec<f64>>, AppError> {
    let raw: Option<String> = sqlx::query_scalar(
        r#"
        SELECT "EmbeddingsJSON"
        FROM registeredfaces
        WHERE "GuestID" = $1
        ORDER BY "FaceID" DESC
        LIMIT 1
        "#,
    )
    .bind(guest_id)
    .fetch_optional(&state.db)
    .await?
    .flatten();

    let Some(json_str) = raw else {
        return Ok(Vec::new());
    };
    Ok(serde_json::from_str::<Vec<Vec<f64>>>(&json_str).unwrap_or_default())
}

async fn record_demo_log(state: &AppState, guest_id: &str, action: &str, message: &str) {
    let _ = sqlx::query(
        r#"
        INSERT INTO demo_visit_log ("Timestamp", "GuestID", "Action", "Message", "IPAddress")
        VALUES ($1, $2, $3, $4, NULL)
        "#,
    )
    .bind(now_myt())
    .bind(guest_id)
    .bind(action)
    .bind(message)
    .execute(&state.db)
    .await;
}

/// Hydrate `/demo` SSR template state from the `aria_demo_session` cookie if present.
pub async fn load_demo_state_for_page(state: &AppState, jar: &CookieJar) -> DemoPageState {
    let Ok(Some(guest)) = load_guest_from_cookie(state, jar, true).await else {
        return DemoPageState::default();
    };
    if guest.expires_at < now_myt() {
        return DemoPageState {
            demo_state: "expired".to_string(),
            sample_count: 0,
            expires_at: None,
        };
    }
    let sample_count = load_guest_embeddings(state, &guest.guest_id)
        .await
        .map(|v| v.len())
        .unwrap_or(0);
    DemoPageState {
        demo_state: guest.status,
        sample_count,
        expires_at: Some(format_myt_iso(guest.expires_at)),
    }
}

/// `POST /demo/session` — allocate a temporary 1-hour guest biometric session.
pub async fn create_session(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let now = now_myt();
    let active_count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM guest_user WHERE "ExpiresAt" > $1 AND "Status" != 'expired'::guest_user_status"#,
    )
    .bind(now)
    .fetch_one(&state.db)
    .await?;

    if active_count >= MAX_CONCURRENT_DEMO_SESSIONS {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "demo_busy"})),
        )
            .into_response());
    }

    let raw_token = generate_urlsafe_token();
    let token_hash = sha256_hex(&raw_token);
    let guest_id = format!("GUEST-{}", token_hash[..12].to_uppercase());
    let expires_at = now + ChronoDuration::hours(DEMO_SESSION_HOURS);

    sqlx::query(
        r#"
        INSERT INTO guest_user ("GuestID", "TokenHash", "CreatedAt", "ExpiresAt", "Status")
        VALUES ($1, $2, $3, $4, 'pending'::guest_user_status)
        "#,
    )
    .bind(&guest_id)
    .bind(&token_hash)
    .bind(now)
    .bind(expires_at)
    .execute(&state.db)
    .await?;

    record_demo_log(
        &state,
        &guest_id,
        "session_started",
        "Demo guest session created",
    )
    .await;

    let mut cookie = Cookie::new(DEMO_COOKIE_NAME, raw_token);
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Lax);
    cookie.set_secure(state.config.cookie_secure);
    cookie.set_path("/");

    Ok((
        jar.add(cookie),
        Json(json!({
            "status": "pending",
            "expires_in_hours": DEMO_SESSION_HOURS,
        })),
    )
        .into_response())
}

/// `GET /demo/status` — return current guest session state and sample progress.
pub async fn session_status(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(guest) = load_guest_from_cookie(&state, &jar, false).await? else {
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "no_active_session"})),
        )
            .into_response());
    };
    let sample_count = load_guest_embeddings(&state, &guest.guest_id).await?.len();
    Ok(Json(json!({
        "status": guest.status,
        "sample_count": sample_count,
        "required": DEMO_REQUIRED_SAMPLES,
        "expires_at": format_myt_iso(guest.expires_at),
    }))
    .into_response())
}

/// `POST /demo/register-frame` — extract 512-d face embedding via ML sidecar and append to guest profile.
pub async fn register_frame(
    State(state): State<AppState>,
    jar: CookieJar,
    Json(payload): Json<DemoImagePayload>,
) -> Result<Response, AppError> {
    let Some(guest) = load_guest_from_cookie(&state, &jar, false).await? else {
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "Session expired. Please start a new demo session."})),
        )
            .into_response());
    };

    let mut embeddings = load_guest_embeddings(&state, &guest.guest_id).await?;
    if embeddings.len() >= DEMO_REQUIRED_SAMPLES {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": "All required snapshots already captured.",
                "sample_count": embeddings.len(),
                "required": DEMO_REQUIRED_SAMPLES,
            })),
        )
            .into_response());
    }

    let endpoint = format!(
        "{}/ml/embed",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let mut req = state
        .http_client
        .post(&endpoint)
        .timeout(Duration::from_millis(
            state.config.ml_timeout_ms.max(15_000),
        ))
        .json(&json!({ "image": payload.image }));
    if !state.config.ml_internal_token.is_empty() {
        req = req.bearer_auth(&state.config.ml_internal_token);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("ML embed request failed: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.json::<Value>().await.unwrap_or_default();
        let msg = body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("No clear face detected in frame.");
        let code = if status.is_client_error() {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::BAD_GATEWAY
        };
        return Ok((code, Json(json!({"error": msg}))).into_response());
    }

    let body = resp
        .json::<Value>()
        .await
        .map_err(|e| AppError::BadGateway(format!("invalid ML embed response: {e}")))?;
    let vec_val = body
        .get("embedding")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::BadGateway("ML service returned missing embedding".to_string()))?;
    let embedding: Vec<f64> = vec_val.iter().filter_map(Value::as_f64).collect();
    if embedding.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "No clear face detected in frame."})),
        )
            .into_response());
    }

    embeddings.push(embedding);
    let serialized = serde_json::to_string(&embeddings)
        .map_err(|e| AppError::Internal(format!("serialize embeddings: {e}")))?;

    let existing_face: Option<i32> = sqlx::query_scalar(
        r#"SELECT "FaceID" FROM registeredfaces WHERE "GuestID" = $1 ORDER BY "FaceID" DESC LIMIT 1"#,
    )
    .bind(&guest.guest_id)
    .fetch_optional(&state.db)
    .await?;

    if let Some(face_id) = existing_face {
        sqlx::query(r#"UPDATE registeredfaces SET "EmbeddingsJSON" = $2 WHERE "FaceID" = $1"#)
            .bind(face_id)
            .bind(&serialized)
            .execute(&state.db)
            .await?;
    } else {
        sqlx::query(
            r#"INSERT INTO registeredfaces ("FaceIMG", "EmbeddingsJSON", "GuestID") VALUES ('in-memory-demo', $1, $2)"#,
        )
        .bind(&serialized)
        .bind(&guest.guest_id)
        .execute(&state.db)
        .await?;
    }

    sqlx::query(
        r#"UPDATE guest_user SET "Status" = 'enrolling'::guest_user_status WHERE "GuestID" = $1"#,
    )
    .bind(&guest.guest_id)
    .execute(&state.db)
    .await?;

    Ok(Json(json!({
        "sample_count": embeddings.len(),
        "required": DEMO_REQUIRED_SAMPLES,
    }))
    .into_response())
}

/// `POST /demo/register-complete` — finalize guest enrollment once 5 embeddings exist.
pub async fn register_complete(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    let Some(guest) = load_guest_from_cookie(&state, &jar, false).await? else {
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "Session expired."})),
        )
            .into_response());
    };
    let sample_count = load_guest_embeddings(&state, &guest.guest_id).await?.len();
    if sample_count < DEMO_REQUIRED_SAMPLES {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": format!("Need {DEMO_REQUIRED_SAMPLES} snapshots, only {sample_count} captured."),
            })),
        )
            .into_response());
    }

    sqlx::query(
        r#"UPDATE guest_user SET "Status" = 'ready'::guest_user_status WHERE "GuestID" = $1"#,
    )
    .bind(&guest.guest_id)
    .execute(&state.db)
    .await?;

    record_demo_log(
        &state,
        &guest.guest_id,
        "enrollment_complete",
        "Guest face profile ready",
    )
    .await;

    Ok(Json(json!({ "status": "ready" })).into_response())
}

/// `POST /demo/recognize` — verify a live webcam frame against the guest's stored embeddings.
pub async fn recognize(
    State(state): State<AppState>,
    jar: CookieJar,
    Json(payload): Json<DemoImagePayload>,
) -> Result<Response, AppError> {
    let Some(guest) = load_guest_from_cookie(&state, &jar, false).await? else {
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "Session expired."})),
        )
            .into_response());
    };
    if guest.status != "ready" {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Complete enrollment before testing recognition."})),
        )
            .into_response());
    }

    let stored = load_guest_embeddings(&state, &guest.guest_id).await?;
    if stored.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "No enrolled embeddings found for this session."})),
        )
            .into_response());
    }

    let endpoint = format!(
        "{}/ml/verify-embedding",
        state.config.ml_service_url.trim_end_matches('/')
    );
    let mut req = state
        .http_client
        .post(&endpoint)
        .timeout(Duration::from_millis(
            state.config.ml_timeout_ms.max(15_000),
        ))
        .json(&json!({
            "image": payload.image,
            "stored_embeddings": stored,
            "threshold": DEMO_VERIFY_THRESHOLD,
        }));
    if !state.config.ml_internal_token.is_empty() {
        req = req.bearer_auth(&state.config.ml_internal_token);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("ML verify request failed: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.json::<Value>().await.unwrap_or_default();
        let msg = body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Face verification failed.");
        let code = if status.is_client_error() {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::BAD_GATEWAY
        };
        return Ok((code, Json(json!({"error": msg}))).into_response());
    }

    let body = resp
        .json::<Value>()
        .await
        .map_err(|e| AppError::BadGateway(format!("invalid ML verify response: {e}")))?;
    let matched = body
        .get("matched")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let confidence = body
        .get("confidence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);

    let _ = sqlx::query(
        r#"
        UPDATE guest_user
        SET "LastRecognizedAt" = $2,
            "LastRecognitionResult" = $3,
            "LastRecognitionConfidence" = $4
        WHERE "GuestID" = $1
        "#,
    )
    .bind(&guest.guest_id)
    .bind(now_myt())
    .bind(matched)
    .bind(confidence)
    .execute(&state.db)
    .await;

    record_demo_log(
        &state,
        &guest.guest_id,
        if matched {
            "recognize_granted"
        } else {
            "recognize_denied"
        },
        &format!("confidence={:.3}", confidence),
    )
    .await;

    Ok(Json(json!({
        "matched": matched,
        "confidence": confidence,
    }))
    .into_response())
}

/// `POST /demo/reset` — delete current guest biometric data and clear session cookie.
pub async fn reset_session(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Response, AppError> {
    if let Ok(Some(guest)) = load_guest_from_cookie(&state, &jar, true).await {
        let _ = sqlx::query(r#"DELETE FROM registeredfaces WHERE "GuestID" = $1"#)
            .bind(&guest.guest_id)
            .execute(&state.db)
            .await;
        let _ = sqlx::query(r#"DELETE FROM guest_user WHERE "GuestID" = $1"#)
            .bind(&guest.guest_id)
            .execute(&state.db)
            .await;
        record_demo_log(
            &state,
            &guest.guest_id,
            "session_reset",
            "Guest session reset",
        )
        .await;
    }

    let mut removal = Cookie::from(DEMO_COOKIE_NAME);
    removal.set_path("/");
    Ok((jar.remove(removal), Json(json!({ "status": "no_session" }))).into_response())
}
