use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    config::AppConfig,
    observability::{AppMetrics, shared_metrics},
};

pub const DEFAULT_SESSION_TTL_SECS: u64 = 86_400;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub valkey: redis::Client,
    pub device_api_token: String,
    pub session_ttl_secs: u64,
    pub config: Arc<AppConfig>,
    pub http_client: reqwest::Client,
    pub metrics: Arc<AppMetrics>,
}

impl AppState {
    pub fn new(db: PgPool, valkey: redis::Client) -> Self {
        Self::from_config(db, valkey, AppConfig::default())
    }

    pub fn with_auth(
        db: PgPool,
        valkey: redis::Client,
        device_api_token: String,
        session_ttl_secs: u64,
    ) -> Self {
        let cfg = AppConfig {
            device_api_token,
            session_ttl_secs,
            ..AppConfig::default()
        };
        Self::from_config(db, valkey, cfg)
    }

    pub fn from_config(db: PgPool, valkey: redis::Client, config: AppConfig) -> Self {
        Self {
            db,
            valkey,
            device_api_token: config.device_api_token.clone(),
            session_ttl_secs: config.session_ttl_secs,
            config: Arc::new(config),
            http_client: reqwest::Client::new(),
            metrics: shared_metrics(),
        }
    }
}
