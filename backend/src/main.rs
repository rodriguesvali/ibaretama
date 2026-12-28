use std::net::SocketAddr;
use std::time::Duration;

use chrono::Utc;
use ibaretama::{
    bootstrap::{
        MIGRATOR, build_email_sender, build_payment_provider, build_payment_service,
        build_router_with_runtime_deps, build_shipping_provider,
    },
    checkout::{
        adapters::outbound::pg_cart_repository::PgCartRepository, application::CartService,
    },
    config::{AppConfig, PaymentConfig, ShippingConfig, SmtpConfig},
    identity::adapters::{
        inbound::http::{SharedTokenVerifier, UnconfiguredTokenVerifier},
        outbound::google_oidc::GoogleIdTokenVerifier,
    },
    inventory::{
        adapters::outbound::pg_reservation_repository::PgReservationRepository,
        application::{
            reservation_service::ReservationService,
            reservation_worker::{DEFAULT_WORKER_INTERVAL, ReservationReconciliationWorker},
        },
    },
    orders::{
        adapters::outbound::pg_support_repository::PgSupportRepository,
        application::support_service::SupportService,
    },
    payments::application::PaymentReservationReconciler,
    shipping::{
        adapters::outbound::{
            melhor_envio::UnconfiguredShippingProvider,
            pg_shipment_repository::PgShipmentRepository,
            pg_shipping_repository::PgShippingRepository,
        },
        application::{
            fulfillment_ports::SharedShippingFulfillmentProvider, shipment_service::ShipmentService,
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
    let shipping_config = ShippingConfig::from_env()?;
    let payment_config = PaymentConfig::from_env()?;
    payment_config.validate_for_env(config.app_env)?;
    let smtp_config = SmtpConfig::from_env()?;

    let max_connections: u32 = match std::env::var("DATABASE_MAX_CONNECTIONS") {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (2..=100).contains(n))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "DATABASE_MAX_CONNECTIONS inválido: use um inteiro entre 2 e 100",
                )
            })?,
        _ => 20,
    };

    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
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

    // DOM-08 / COM-07 / COM-08 / DAT-04: Real 60-second reservation & payment reconciliation worker.
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let payment_provider = build_payment_provider(&payment_config);
    let payment_service =
        build_payment_service(pool.clone(), &config, &payment_config, payment_provider);
    let reconciler = PaymentReservationReconciler::new(payment_service.clone());
    let worker_repo = PgReservationRepository::new(pool.clone());
    let worker =
        ReservationReconciliationWorker::new(ReservationService::new(worker_repo), reconciler);
    let worker_handle = tokio::spawn(worker.run_loop(DEFAULT_WORKER_INTERVAL, shutdown_rx.clone()));

    // COM-07: Periodic durable payment_inbox drain (recovers pending/failed webhook deliveries across restarts).
    let inbox_payment_service = payment_service.clone();
    let mut inbox_shutdown_rx = shutdown_rx.clone();
    let inbox_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(DEFAULT_WORKER_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match inbox_payment_service.drain_pending_inbox(Utc::now(), 50).await {
                        Ok(n) if n > 0 => {
                            tracing::info!(processed = n, "payment_inbox drain processed pending webhook events");
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::error!(error = %err, "payment_inbox drain failed");
                        }
                    }
                }
                _ = inbox_shutdown_rx.changed() => {
                    if *inbox_shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // LOG-05: Periodic tracking sync worker (every 30 min polls shipments due on their 6h schedule).
    // Build shipping provider ONCE so HTTP routes and background worker share the exact same
    // OAuth refresh_lock and reqwest::Client pool (prevents refresh_token rotation races).
    let (shipping_provider, melhor_envio_adapter) =
        build_shipping_provider(&shipping_config, PgShippingRepository::new(pool.clone()));
    let fulfillment_provider = match &melhor_envio_adapter {
        Some(adapter) => SharedShippingFulfillmentProvider::new(adapter.clone()),
        None => SharedShippingFulfillmentProvider::new(UnconfiguredShippingProvider),
    };
    let tracking_service = ShipmentService::new(
        PgShipmentRepository::new(pool.clone()),
        fulfillment_provider,
        shipping_config.origin_postal_code.clone(),
    );
    let mut tracking_shutdown_rx = shutdown_rx.clone();
    let tracking_worker_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(1800));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match tracking_service.run_tracking_sync_tick(Utc::now(), 50).await {
                        Ok(n) if n > 0 => {
                            tracing::info!(synced = n, "periodic shipment tracking sync completed (LOG-05)");
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::error!(error = %err, "periodic shipment tracking sync failed");
                        }
                    }
                }
                _ = tracking_shutdown_rx.changed() => {
                    if *tracking_shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // LOG-08: Periodic selective email_outbox drain (5m -> 30m -> 2h -> FAILED_FINAL).
    let email_sender = build_email_sender(&smtp_config);
    let email_support_service =
        SupportService::new(PgSupportRepository::new(pool.clone()), email_sender.clone());
    let mut email_shutdown_rx = shutdown_rx.clone();
    let email_outbox_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(DEFAULT_WORKER_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match email_support_service.drain_due_outbox(Utc::now(), 25).await {
                        Ok((sent, failed)) if sent > 0 || failed > 0 => {
                            tracing::info!(sent, failed, "email_outbox drain tick completed (LOG-08)");
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::error!(error = %err, "email_outbox drain tick failed");
                        }
                    }
                }
                _ = email_shutdown_rx.changed() => {
                    if *email_shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // COM-02: Periodic expiration (30d inactivity) and purge (+30d grace) of carts.
    let cart_service = CartService::new(PgCartRepository::new(pool.clone()));
    let mut cart_shutdown_rx = shutdown_rx;
    let cart_worker_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(3600));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match cart_service.expire_and_purge_inactive_carts(Utc::now()).await {
                        Ok(stats) if stats.expired_inactive_count > 0 || stats.purged_expired_count > 0 => {
                            tracing::info!(
                                expired = stats.expired_inactive_count,
                                purged = stats.purged_expired_count,
                                "cart inactivity maintenance completed"
                            );
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::error!(error = %err, "cart inactivity maintenance failed");
                        }
                    }
                }
                _ = cart_shutdown_rx.changed() => {
                    if *cart_shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    let verifier = match &config.google_client_id {
        Some(client_id) => match GoogleIdTokenVerifier::for_google(client_id.clone()) {
            Ok(v) => SharedTokenVerifier::new(v),
            Err(err) => {
                tracing::error!(error = %err, "invalid Google OIDC configuration");
                SharedTokenVerifier::new(UnconfiguredTokenVerifier)
            }
        },
        None => SharedTokenVerifier::new(UnconfiguredTokenVerifier),
    };

    let app = build_router_with_runtime_deps(
        pool,
        &config,
        verifier,
        &shipping_config,
        shipping_provider,
        melhor_envio_adapter,
        payment_service,
        email_sender,
    );
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;

    tracing::info!(
        app_env = %config.app_env,
        bind_addr = %config.bind_addr,
        swagger_enabled = config.swagger_enabled(),
        google_auth_configured = config.google_client_id.is_some(),
        melhor_envio_configured = shipping_config.melhor_envio.is_some(),
        mercado_pago_configured = payment_config.mercado_pago.access_token.is_some(),
        mercado_pago_mode = payment_config.mercado_pago.mode.as_str(),
        smtp_configured = smtp_config.is_configured(),
        "ibaretama backend listening"
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    let _ = shutdown_tx.send(true);
    let _ = worker_handle.await;
    let _ = inbox_handle.await;
    let _ = tracking_worker_handle.await;
    let _ = email_outbox_handle.await;
    let _ = cart_worker_handle.await;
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
