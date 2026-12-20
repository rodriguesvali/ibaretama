use std::time::Duration;

use ibaretama::{bootstrap::MIGRATOR, build_router, config::AppConfig};
use sqlx::postgres::PgPoolOptions;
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

    let app = build_router(pool, &config);
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;

    tracing::info!(
        app_env = %config.app_env,
        bind_addr = %config.bind_addr,
        swagger_enabled = config.swagger_enabled(),
        google_auth_configured = config.google_client_id.is_some(),
        "ibaretama backend listening"
    );

    axum::serve(listener, app).await?;
    Ok(())
}
