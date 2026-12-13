use std::{env, time::Duration};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();

    let database_url =
        env::var("DATABASE_URL").map_err(|_| "DATABASE_URL environment variable is required")?;

    let pg_opts = database_url
        .parse::<PgConnectOptions>()?
        .statement_cache_capacity(0);

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(pg_opts)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;
    println!("ARIA SQLx migrations applied successfully.");

    Ok(())
}
