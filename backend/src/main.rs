use std::time::Duration;

use ibaretama::{build_router, config::AppConfig};
use sqlx::postgres::PgPoolOptions;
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

    let app = build_router(pool);
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;

    tracing::info!(
        app_env = %config.app_env,
        bind_addr = %config.bind_addr,
        "ibaretama backend listening"
    );

    axum::serve(listener, app).await?;
    Ok(())
}
