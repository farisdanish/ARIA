use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::Serialize;

use crate::state::AppState;

#[derive(Debug, Serialize)]
struct LiveResponse {
    status: &'static str,
}

#[derive(Debug, Serialize)]
struct ReadyResponse {
    status: &'static str,
    postgres: &'static str,
    valkey: &'static str,
}

/// Process liveness probe — performs zero external I/O.
pub async fn live() -> impl IntoResponse {
    (StatusCode::OK, Json(LiveResponse { status: "alive" }))
}

/// Readiness probe — verifies PostgreSQL (`SELECT 1`) and Valkey (`PING`).
pub async fn ready(State(state): State<AppState>) -> impl IntoResponse {
    let pg_ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();

    let valkey_ok = state
        .valkey_cmd::<String>(&redis::cmd("PING"))
        .await
        .map(|pong| pong == "PONG")
        .unwrap_or(false);

    let (code, overall) = if pg_ok && valkey_ok {
        (StatusCode::OK, "ready")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "not_ready")
    };

    (
        code,
        Json(ReadyResponse {
            status: overall,
            postgres: if pg_ok { "ok" } else { "error" },
            valkey: if valkey_ok { "ok" } else { "error" },
        }),
    )
}
