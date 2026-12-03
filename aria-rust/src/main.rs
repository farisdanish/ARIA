use std::time::Duration;

use aria_rust::{build_router, config::AppConfig, state::AppState};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tracing_subscriber::{EnvFilter, fmt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();

    fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .json()
        .init();

    let cfg = AppConfig::from_env()?;

    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy(&cfg.database_url)?;

    let valkey = redis::Client::open(cfg.valkey_url.as_str())?;

    let state = AppState::with_auth(
        db,
        valkey,
        cfg.device_api_token.clone(),
        cfg.session_ttl_secs,
    );
    let app = build_router(state);

    let addr = cfg.bind_addr();
    tracing::info!(%addr, "Starting ARIA Laravel Rust PoC server");
    let listener = TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
