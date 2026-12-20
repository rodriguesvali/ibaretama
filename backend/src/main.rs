use std::time::Duration;

use ibaretama::{
    bootstrap::MIGRATOR,
    build_router,
    config::AppConfig,
    inventory::{
        adapters::outbound::pg_reservation_repository::PgReservationRepository,
        application::{
            reservation_service::ReservationService,
            reservation_worker::{
                DEFAULT_WORKER_INTERVAL, FailClosedUnconfiguredReconciler,
                ReservationReconciliationWorker,
            },
        },
    },
};
use sqlx::postgres::PgPoolOptions;
use tokio::sync::watch;
use tower_sessions::ExpiredDeletion;
use tower_sessions_sqlx_store::PostgresStore;
use tracing_subscriber::{EnvFilter, fmt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();

    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,ibaretama=debug")),
        )
        .json()
        .init();

    let config = AppConfig::from_env()?;

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await?;

    MIGRATOR.run(&pool).await?;

    let session_store = PostgresStore::new(pool.clone());
    session_store.migrate().await?;

    // Periodic cleanup of expired PostgreSQL sessions (ADR-007 / ADR-023).
    let cleanup_store = session_store.clone();
    tokio::spawn(async move {
        if let Err(err) = cleanup_store
            .continuously_delete_expired(Duration::from_secs(300))
            .await
        {
            tracing::error!(error = %err, "session expiration cleanup task exited");
        }
    });

    // DOM-08 / DAT-04: Recoverable 60-second reservation reconciliation worker.
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let worker_repo = PgReservationRepository::new(pool.clone());
    let worker = ReservationReconciliationWorker::new(
        ReservationService::new(worker_repo),
        FailClosedUnconfiguredReconciler,
    );
    let worker_handle = tokio::spawn(worker.run_loop(DEFAULT_WORKER_INTERVAL, shutdown_rx));

    let app = build_router(pool, &config);
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;

    tracing::info!(
        app_env = %config.app_env,
        bind_addr = %config.bind_addr,
        swagger_enabled = config.swagger_enabled(),
        google_auth_configured = config.google_client_id.is_some(),
        "ibaretama backend listening"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    let _ = shutdown_tx.send(true);
    let _ = worker_handle.await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
