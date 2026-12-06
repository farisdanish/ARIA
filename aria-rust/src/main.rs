use std::time::Duration;

use aria_rust::{
    build_router,
    config::AppConfig,
    jobs::{scheduler::run_scheduler_loop, worker::run_worker_loop},
    observability::init_tracing,
    state::AppState,
};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::{net::TcpListener, sync::watch};

async fn shutdown_signal(shutdown_tx: watch::Sender<bool>) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    tracing::info!("Shutdown signal received; draining server and background tasks");
    let _ = shutdown_tx.send(true);
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();

    let cfg = AppConfig::from_env()?;
    init_tracing(cfg.otel_endpoint.as_deref());

    let pg_opts = cfg
        .database_url
        .parse::<PgConnectOptions>()?
        .statement_cache_capacity(0);
    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy_with(pg_opts);

    let valkey = redis::Client::open(cfg.valkey_url.as_str())?;
    let state = AppState::from_config(db, valkey, cfg.clone());

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let mut background_handles = Vec::new();
    if !cfg.skip_background_workers {
        background_handles.push(tokio::spawn(run_worker_loop(
            state.clone(),
            shutdown_rx.clone(),
        )));
        background_handles.push(tokio::spawn(run_scheduler_loop(state.clone(), shutdown_rx)));
        tracing::info!("Spawned Valkey background job worker and scheduler");
    }

    let app = build_router(state);
    let addr = cfg.bind_addr();
    tracing::info!(%addr, "Starting ARIA Laravel Rust server");
    let listener = TcpListener::bind(&addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(shutdown_tx))
    .await?;

    for handle in background_handles {
        let _ = tokio::time::timeout(Duration::from_secs(10), handle).await;
    }

    Ok(())
}
