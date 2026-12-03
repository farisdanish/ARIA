use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub valkey: redis::Client,
}

impl AppState {
    pub fn new(db: PgPool, valkey: redis::Client) -> Self {
        Self { db, valkey }
    }
}
