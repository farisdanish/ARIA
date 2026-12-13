use std::{path::Path, sync::Arc};

use minijinja::Environment;
use sqlx::PgPool;
use tokio::sync::RwLock;

use crate::{
    config::AppConfig,
    observability::{AppMetrics, shared_metrics},
    templates::build_shared_template_env,
};

pub const DEFAULT_SESSION_TTL_SECS: u64 = 86_400;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub valkey: redis::Client,
    valkey_conn: Arc<RwLock<Option<redis::aio::MultiplexedConnection>>>,
    pub templates: Arc<Environment<'static>>,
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
        let templates = Arc::new(build_shared_template_env(Path::new(&config.templates_dir)));
        Self {
            db,
            valkey,
            valkey_conn: Arc::new(RwLock::new(None)),
            templates,
            device_api_token: config.device_api_token.clone(),
            session_ttl_secs: config.session_ttl_secs,
            config: Arc::new(config),
            http_client: reqwest::Client::new(),
            metrics: shared_metrics(),
        }
    }

    /// Reuse a single multiplexed Valkey connection across requests instead of opening a new TCP socket per call.
    pub async fn valkey_conn(
        &self,
    ) -> Result<redis::aio::MultiplexedConnection, redis::RedisError> {
        if let Some(conn) = self.valkey_conn.read().await.as_ref() {
            return Ok(conn.clone());
        }
        let conn = self.valkey.get_multiplexed_async_connection().await?;
        *self.valkey_conn.write().await = Some(conn.clone());
        Ok(conn)
    }

    /// Drop the cached multiplexed Valkey connection so the next call reconnects cleanly.
    pub async fn reset_valkey_conn(&self) {
        *self.valkey_conn.write().await = None;
    }

    /// Execute a Valkey command on the shared multiplexed connection, reconnecting once if the cached handle broke.
    pub async fn valkey_cmd<T: redis::FromRedisValue>(
        &self,
        cmd: &redis::Cmd,
    ) -> Result<T, redis::RedisError> {
        let mut conn = self.valkey_conn().await?;
        match cmd.query_async(&mut conn).await {
            Ok(val) => Ok(val),
            Err(_) => {
                self.reset_valkey_conn().await;
                let mut fresh = self.valkey_conn().await?;
                cmd.query_async(&mut fresh).await
            }
        }
    }
}
