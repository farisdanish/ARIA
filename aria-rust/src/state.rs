use sqlx::PgPool;

pub const DEFAULT_SESSION_TTL_SECS: u64 = 86_400;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub valkey: redis::Client,
    pub device_api_token: String,
    pub session_ttl_secs: u64,
}

impl AppState {
    pub fn new(db: PgPool, valkey: redis::Client) -> Self {
        Self {
            db,
            valkey,
            device_api_token: String::new(),
            session_ttl_secs: DEFAULT_SESSION_TTL_SECS,
        }
    }

    pub fn with_auth(
        db: PgPool,
        valkey: redis::Client,
        device_api_token: String,
        session_ttl_secs: u64,
    ) -> Self {
        Self {
            db,
            valkey,
            device_api_token,
            session_ttl_secs,
        }
    }
}
