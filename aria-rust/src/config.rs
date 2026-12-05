use std::env;

use chrono::{FixedOffset, NaiveDateTime, Utc};

/// Malaysia Time (UTC+8, Asia/Kuala_Lumpur).
pub const APP_TZ_OFFSET_SECS: i32 = 8 * 3600;

/// Return the current wall-clock timestamp in Malaysia Time (UTC+8).
pub fn now_myt() -> NaiveDateTime {
    let offset =
        FixedOffset::east_opt(APP_TZ_OFFSET_SECS).expect("UTC+8 fixed offset is always valid");
    Utc::now().with_timezone(&offset).naive_local()
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub database_url: String,
    pub valkey_url: String,
    pub device_api_token: String,
    pub allow_legacy_device_token: bool,
    pub session_ttl_secs: u64,
    pub ml_service_url: String,
    pub ml_internal_token: String,
    pub ml_timeout_ms: u64,
    pub faces_db_path: String,
    pub faces_db_file: String,
    pub faces_embeds_file: String,
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_user: Option<String>,
    pub smtp_pass: Option<String>,
    pub smtp_from: String,
    pub flask_upstream_url: Option<String>,
    pub static_dir: String,
    pub templates_dir: String,
    pub skip_background_workers: bool,
    pub rate_limit_enabled: bool,
    pub cookie_secure: bool,
    pub metrics_token: Option<String>,
    pub otel_endpoint: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8001,
            database_url: String::new(),
            valkey_url: "redis://127.0.0.1:6379/0".to_string(),
            device_api_token: String::new(),
            allow_legacy_device_token: true,
            session_ttl_secs: 86_400,
            ml_service_url: "http://127.0.0.1:8002".to_string(),
            ml_internal_token: String::new(),
            ml_timeout_ms: 5_000,
            faces_db_path: "../aria-app/website/static/MalaysianFacesDB".to_string(),
            faces_db_file: "../aria-app/instance/registered-faces-db.npz".to_string(),
            faces_embeds_file: "../aria-app/instance/registered-faces-db-embeddings.npz"
                .to_string(),
            smtp_host: None,
            smtp_port: 587,
            smtp_user: None,
            smtp_pass: None,
            smtp_from: "noreply@aria.local".to_string(),
            flask_upstream_url: None,
            static_dir: "./static".to_string(),
            templates_dir: "./templates".to_string(),
            skip_background_workers: false,
            rate_limit_enabled: false,
            cookie_secure: true,
            metrics_token: None,
            otel_endpoint: None,
        }
    }
}

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let host = env::var("APP_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let port = env::var("APP_PORT")
            .unwrap_or_else(|_| "8001".to_string())
            .parse::<u16>()
            .map_err(|e| format!("Invalid APP_PORT: {e}"))?;
        let database_url = env::var("DATABASE_URL")
            .map_err(|_| "DATABASE_URL environment variable is required".to_string())?;
        let valkey_url =
            env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/0".to_string());
        let device_api_token = env::var("DEVICE_API_TOKEN").unwrap_or_default();
        let allow_legacy_device_token = env::var("ALLOW_LEGACY_DEVICE_TOKEN")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        let session_ttl_secs = env::var("SESSION_TTL_SECS")
            .unwrap_or_else(|_| "86400".to_string())
            .parse::<u64>()
            .map_err(|e| format!("Invalid SESSION_TTL_SECS: {e}"))?;

        let ml_service_url =
            env::var("ML_SERVICE_URL").unwrap_or_else(|_| "http://127.0.0.1:8002".to_string());
        let ml_internal_token = env::var("ML_INTERNAL_TOKEN").unwrap_or_default();
        let ml_timeout_ms = env::var("ML_TIMEOUT_MS")
            .unwrap_or_else(|_| "5000".to_string())
            .parse::<u64>()
            .map_err(|e| format!("Invalid ML_TIMEOUT_MS: {e}"))?;

        let faces_db_path = env::var("FACES_DB_PATH")
            .unwrap_or_else(|_| "../aria-app/website/static/MalaysianFacesDB".to_string());
        let faces_db_file = env::var("FACES_DB_FILE")
            .unwrap_or_else(|_| "../aria-app/instance/registered-faces-db.npz".to_string());
        let faces_embeds_file = env::var("FACES_EMBEDS_FILE").unwrap_or_else(|_| {
            "../aria-app/instance/registered-faces-db-embeddings.npz".to_string()
        });

        let smtp_host = non_empty_env("SMTP_HOST");
        let smtp_port = env::var("SMTP_PORT")
            .unwrap_or_else(|_| "587".to_string())
            .parse::<u16>()
            .map_err(|e| format!("Invalid SMTP_PORT: {e}"))?;
        let smtp_user = non_empty_env("SMTP_USER");
        let smtp_pass = non_empty_env("SMTP_PASS");
        let smtp_from = env::var("SMTP_FROM").unwrap_or_else(|_| "noreply@aria.local".to_string());

        let flask_upstream_url = non_empty_env("FLASK_UPSTREAM_URL");
        let static_dir = env::var("STATIC_DIR").unwrap_or_else(|_| "./static".to_string());
        let templates_dir = env::var("TEMPLATES_DIR").unwrap_or_else(|_| "./templates".to_string());
        let skip_background_workers = env::var("SKIP_BACKGROUND_WORKERS")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        let rate_limit_enabled = env::var("RATE_LIMIT_ENABLED")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(true);
        let cookie_secure = env::var("COOKIE_SECURE")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(true);
        let metrics_token = non_empty_env("METRICS_TOKEN");
        let otel_endpoint = non_empty_env("OTEL_EXPORTER_OTLP_ENDPOINT");

        Ok(Self {
            host,
            port,
            database_url,
            valkey_url,
            device_api_token,
            allow_legacy_device_token,
            session_ttl_secs,
            ml_service_url,
            ml_internal_token,
            ml_timeout_ms,
            faces_db_path,
            faces_db_file,
            faces_embeds_file,
            smtp_host,
            smtp_port,
            smtp_user,
            smtp_pass,
            smtp_from,
            flask_upstream_url,
            static_dir,
            templates_dir,
            skip_background_workers,
            rate_limit_enabled,
            cookie_secure,
            metrics_token,
            otel_endpoint,
        })
    }

    pub fn bind_addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_myt_is_utc_plus_eight_hours() {
        let diff_mins = (now_myt() - Utc::now().naive_utc()).num_minutes();
        assert!(
            (479..=481).contains(&diff_mins),
            "expected UTC+8 (~480m), got {diff_mins}m"
        );
    }
}
