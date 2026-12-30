pub mod config;
pub mod open_graph;
pub mod openapi;
pub mod operations_http;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware,
    routing::get,
};
use serde::Serialize;
use sqlx::PgPool;
use tower::ServiceBuilder;
use tower_http::{
    ServiceBuilderExt,
    cors::{AllowOrigin, CorsLayer},
    request_id::{MakeRequestUuid, PropagateRequestIdLayer},
    trace::TraceLayer,
};
use tower_sessions_sqlx_store::PostgresStore;
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;

use crate::bootstrap::config::{AppConfig, PaymentConfig, ShippingConfig, SmtpConfig};
use crate::bootstrap::open_graph::{OpenGraphState, StorefrontShellLoader, open_graph_routes};
use crate::bootstrap::openapi::ApiDoc;
use crate::bootstrap::operations_http::{OperationsHttpState, operations_routes};
use crate::catalog::adapters::{
    inbound::{
        http::{CatalogHttpState, catalog_admin_routes},
        images_http::{media_public_routes, product_images_admin_routes},
        public_http::catalog_public_routes,
        stands_http::{stands_admin_routes, stands_public_routes},
    },
    outbound::{
        local_image_storage::LocalImageStorage, pg_repository::PgCatalogRepository,
        pg_stand_repository::PgStandRepository,
    },
};
use crate::checkout::{
    adapters::{
        inbound::http::{CheckoutHttpState, cart_routes},
        outbound::{
            pg_cart_repository::PgCartRepository, pg_confirm_checkout::PgConfirmCheckoutRepository,
        },
    },
    application::confirm_checkout::SharedCheckoutPaymentStarter,
};
use crate::identity::adapters::{
    inbound::{
        csrf::CSRF_HEADER_NAME,
        http::{
            IdentityHttpState, SharedTokenVerifier, UnconfiguredTokenVerifier, identity_routes,
        },
        session::build_session_layer,
    },
    outbound::{google_oidc::GoogleIdTokenVerifier, pg_repository::PgIdentityRepository},
};
use crate::inventory::adapters::{
    inbound::http::{InventoryHttpState, inventory_admin_routes},
    outbound::pg_repository::PgInventoryRepository,
};
use crate::orders::{
    adapters::{
        inbound::{
            http::{OrdersHttpState, orders_routes},
            support_http::{SupportHttpState, support_routes},
        },
        outbound::{
            pg_order_repository::PgOrderRepository,
            pg_support_repository::PgSupportRepository,
            smtp_email::{LettreSmtpEmailSender, SharedEmailSender, UnconfiguredEmailSender},
        },
    },
    application::support_service::SupportService,
};
use crate::payments::{
    adapters::{
        inbound::{
            financial_http::{FinancialHttpState, financial_admin_routes},
            refunds_http::{RefundsHttpState, refund_routes},
            webhook_http::{PaymentsHttpState, payment_routes},
        },
        outbound::{
            mercadopago::{MercadoPagoPaymentAdapter, UnconfiguredPaymentProvider},
            pg_financial_repository::PgFinancialRepository,
            pg_payment_repository::PgPaymentRepository,
            pg_refund_repository::PgRefundRepository,
        },
    },
    application::{PaymentService, ports::SharedPaymentProvider, refund_service::RefundService},
};
use crate::shared::{
    problem::{ProblemDetails, extract_request_id},
    security::{
        ApiRateLimitState, SecurityHeadersConfig, api_rate_limit_middleware,
        security_headers_middleware,
    },
};
use crate::shipping::{
    adapters::{
        inbound::{
            fulfillment_http::{FulfillmentHttpState, fulfillment_admin_routes},
            http::{ShippingHttpState, shipping_routes},
        },
        outbound::{
            melhor_envio::{
                MelhorEnvioOAuthCredentials, MelhorEnvioShippingAdapter,
                UnconfiguredShippingProvider,
            },
            pg_shipment_repository::PgShipmentRepository,
            pg_shipping_repository::PgShippingRepository,
        },
    },
    application::{
        fulfillment_ports::SharedShippingFulfillmentProvider, ports::SharedShippingProvider,
        shipment_service::ShipmentService,
    },
};

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
}

pub fn build_router(db: PgPool, config: &AppConfig) -> Router {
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

    let shipping_config = ShippingConfig::from_env().unwrap_or_else(|err| {
        tracing::error!(error = %err, "invalid shipping configuration; falling back to defaults");
        ShippingConfig::default()
    });
    let payment_config = PaymentConfig::from_env().unwrap_or_else(|err| {
        tracing::error!(error = %err, "invalid payment configuration; falling back to defaults");
        PaymentConfig::default()
    });
    let shipping_repo = PgShippingRepository::new(db.clone());
    let (shipping_provider, melhor_envio_oauth) =
        build_shipping_provider(&shipping_config, shipping_repo);
    let payment_provider = build_payment_provider(&payment_config);
    let payment_service =
        build_payment_service(db.clone(), config, &payment_config, payment_provider);

    build_router_with_all(
        db,
        config,
        verifier,
        &shipping_config,
        shipping_provider,
        melhor_envio_oauth,
        payment_service,
    )
}

pub fn build_email_sender(smtp_config: &SmtpConfig) -> SharedEmailSender {
    if let (Some(host), Some(user), Some(pass), Some(from)) = (
        smtp_config.host.as_deref(),
        smtp_config.username.as_deref(),
        smtp_config.password.as_deref(),
        smtp_config.from_address.as_deref(),
    ) {
        match LettreSmtpEmailSender::new(host, smtp_config.port, user, pass, from) {
            Ok(sender) => SharedEmailSender::new(sender),
            Err(err) => {
                tracing::error!(error = %err, "invalid SMTP configuration");
                SharedEmailSender::new(UnconfiguredEmailSender)
            }
        }
    } else {
        SharedEmailSender::new(UnconfiguredEmailSender)
    }
}

pub fn build_payment_provider(payment_config: &PaymentConfig) -> SharedPaymentProvider {
    let mp = &payment_config.mercado_pago;
    match &mp.access_token {
        Some(token) => match MercadoPagoPaymentAdapter::new(
            mp.base_url.clone(),
            token.clone(),
            mp.mode,
            mp.use_sandbox_init_point,
        ) {
            Ok(adapter) => SharedPaymentProvider::new(adapter),
            Err(err) => {
                tracing::error!(error = %err, "invalid Mercado Pago configuration");
                SharedPaymentProvider::new(UnconfiguredPaymentProvider { mode: mp.mode })
            }
        },
        None => SharedPaymentProvider::new(UnconfiguredPaymentProvider { mode: mp.mode }),
    }
}

pub fn build_payment_service(
    db: PgPool,
    config: &AppConfig,
    payment_config: &PaymentConfig,
    provider: SharedPaymentProvider,
) -> PaymentService {
    PaymentService::new(
        PgPaymentRepository::new(db)
            .with_expected_collector_id(payment_config.mercado_pago.collector_id.clone()),
        provider,
        config.public_base_url.clone(),
        payment_config.mercado_pago.webhook_secret.clone(),
    )
}

pub fn build_shipping_provider(
    shipping_config: &ShippingConfig,
    shipping_repo: PgShippingRepository,
) -> (SharedShippingProvider, Option<MelhorEnvioShippingAdapter>) {
    match &shipping_config.melhor_envio {
        Some(me) => {
            if let (Some(client_id), Some(client_secret), Some(redirect_uri)) = (
                me.client_id.clone(),
                me.client_secret.clone(),
                me.redirect_uri.clone(),
            ) {
                match MelhorEnvioShippingAdapter::with_oauth(
                    me.base_url.clone(),
                    MelhorEnvioOAuthCredentials {
                        client_id,
                        client_secret,
                        redirect_uri,
                    },
                    me.user_agent.clone(),
                    shipping_repo,
                ) {
                    Ok(adapter) => (SharedShippingProvider::new(adapter.clone()), Some(adapter)),
                    Err(err) => {
                        tracing::error!(error = %err, "invalid Melhor Envio OAuth configuration");
                        (
                            SharedShippingProvider::new(UnconfiguredShippingProvider),
                            None,
                        )
                    }
                }
            } else if let Some(static_token) = me.static_api_token.clone() {
                match MelhorEnvioShippingAdapter::new(
                    me.base_url.clone(),
                    static_token,
                    me.user_agent.clone(),
                ) {
                    Ok(adapter) => (SharedShippingProvider::new(adapter.clone()), Some(adapter)),
                    Err(err) => {
                        tracing::error!(error = %err, "invalid Melhor Envio token configuration");
                        (
                            SharedShippingProvider::new(UnconfiguredShippingProvider),
                            None,
                        )
                    }
                }
            } else {
                (
                    SharedShippingProvider::new(UnconfiguredShippingProvider),
                    None,
                )
            }
        }
        None => (
            SharedShippingProvider::new(UnconfiguredShippingProvider),
            None,
        ),
    }
}

pub fn build_router_with_verifier(
    db: PgPool,
    config: &AppConfig,
    verifier: SharedTokenVerifier,
) -> Router {
    let shipping_config = ShippingConfig::default();
    let shipping_provider = SharedShippingProvider::new(UnconfiguredShippingProvider);
    build_router_with_shipping(
        db,
        config,
        verifier,
        &shipping_config,
        shipping_provider,
        None,
    )
}

pub fn build_router_with_providers(
    db: PgPool,
    config: &AppConfig,
    verifier: SharedTokenVerifier,
    shipping_config: &ShippingConfig,
    shipping_provider: SharedShippingProvider,
) -> Router {
    build_router_with_shipping(
        db,
        config,
        verifier,
        shipping_config,
        shipping_provider,
        None,
    )
}

pub fn build_router_with_shipping(
    db: PgPool,
    config: &AppConfig,
    verifier: SharedTokenVerifier,
    shipping_config: &ShippingConfig,
    shipping_provider: SharedShippingProvider,
    melhor_envio_oauth: Option<MelhorEnvioShippingAdapter>,
) -> Router {
    let payment_config = PaymentConfig::default();
    let payment_provider = build_payment_provider(&payment_config);
    let payment_service =
        build_payment_service(db.clone(), config, &payment_config, payment_provider);
    build_router_with_all(
        db,
        config,
        verifier,
        shipping_config,
        shipping_provider,
        melhor_envio_oauth,
        payment_service,
    )
}

pub fn build_router_with_all(
    db: PgPool,
    config: &AppConfig,
    verifier: SharedTokenVerifier,
    shipping_config: &ShippingConfig,
    shipping_provider: SharedShippingProvider,
    melhor_envio_oauth: Option<MelhorEnvioShippingAdapter>,
    payment_service: PaymentService,
) -> Router {
    let smtp_config = SmtpConfig::from_env().unwrap_or_default();
    let email_sender = build_email_sender(&smtp_config);
    build_router_with_runtime_deps(
        db,
        config,
        verifier,
        shipping_config,
        shipping_provider,
        melhor_envio_oauth,
        payment_service,
        email_sender,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_router_with_runtime_deps(
    db: PgPool,
    config: &AppConfig,
    verifier: SharedTokenVerifier,
    shipping_config: &ShippingConfig,
    shipping_provider: SharedShippingProvider,
    melhor_envio_oauth: Option<MelhorEnvioShippingAdapter>,
    payment_service: PaymentService,
    email_sender: SharedEmailSender,
) -> Router {
    let request_id_header = HeaderName::from_static("x-request-id");
    let session_store = PostgresStore::new(db.clone());
    let session_layer = build_session_layer(session_store, config.cookie_secure);

    let identity_repo = PgIdentityRepository::new(db.clone());
    let catalog_repo = PgCatalogRepository::new(db.clone());
    let stand_repo = PgStandRepository::new(db.clone());
    let inventory_repo = PgInventoryRepository::new(db.clone());
    let cart_repo = PgCartRepository::new(db.clone());
    let shipping_repo = PgShippingRepository::new(db.clone());
    let image_storage = LocalImageStorage::new(config.image_storage_path.clone());

    let checkout_state = CheckoutHttpState::new(
        identity_repo.clone(),
        cart_repo,
        config.allowed_origins.clone(),
        config.cookie_secure,
    )
    .with_confirm_checkout(
        PgConfirmCheckoutRepository::new(db.clone())
            .with_shipping_policy(shipping_config.policy.clone()),
        SharedCheckoutPaymentStarter::new(payment_service.clone()),
    );
    let shipping_state = ShippingHttpState::new(
        identity_repo.clone(),
        shipping_repo,
        shipping_provider,
        shipping_config.origin_postal_code.clone(),
        shipping_config.origin_state.clone(),
        config.allowed_origins.clone(),
    )
    .with_policy(shipping_config.policy.clone())
    .with_public_base_url(config.public_base_url.clone())
    .with_melhor_envio_oauth(melhor_envio_oauth.clone());
    let identity_state = IdentityHttpState::new(
        identity_repo.clone(),
        verifier,
        config.google_client_id.clone(),
        config.allowed_origins.clone(),
    )
    .with_cart_service(checkout_state.cart_service.clone(), config.cookie_secure);
    let catalog_state = CatalogHttpState::new(
        identity_repo.clone(),
        catalog_repo,
        stand_repo,
        inventory_repo.clone(),
        image_storage.clone(),
        config.allowed_origins.clone(),
    );
    let inventory_state = InventoryHttpState::new(
        identity_repo.clone(),
        inventory_repo,
        config.allowed_origins.clone(),
    );
    let fulfillment_provider = match &melhor_envio_oauth {
        Some(adapter) => SharedShippingFulfillmentProvider::new(adapter.clone()),
        None => SharedShippingFulfillmentProvider::new(UnconfiguredShippingProvider),
    };
    let shipment_service = ShipmentService::new(
        PgShipmentRepository::new(db.clone()),
        fulfillment_provider,
        shipping_config.origin_postal_code.clone(),
    );
    let fulfillment_state = FulfillmentHttpState::new(
        identity_repo.clone(),
        shipment_service,
        config.allowed_origins.clone(),
    );
    let orders_state = OrdersHttpState::new(
        identity_repo.clone(),
        PgOrderRepository::new(db.clone()),
        PgCartRepository::new(db.clone()),
        config.allowed_origins.clone(),
    );
    let refund_service = RefundService::new(
        PgRefundRepository::new(db.clone()),
        payment_service.repository(),
        payment_service.provider(),
    );
    let refunds_state = RefundsHttpState::new(
        identity_repo.clone(),
        refund_service,
        config.allowed_origins.clone(),
    );
    let support_service = SupportService::new(PgSupportRepository::new(db.clone()), email_sender);
    let support_state = SupportHttpState::new(
        identity_repo.clone(),
        support_service,
        config.allowed_origins.clone(),
    );
    let financial_state = FinancialHttpState::new(
        identity_repo.clone(),
        PgFinancialRepository::new(db.clone()),
        config.allowed_origins.clone(),
    );
    let operations_state = OperationsHttpState::new(db.clone(), identity_repo.clone());
    let payments_state = PaymentsHttpState::new(
        identity_repo,
        payment_service,
        config.allowed_origins.clone(),
    );

    let og_state = OpenGraphState {
        catalog_service: catalog_state.catalog_service.clone(),
        stand_service: catalog_state.stand_service.clone(),
        public_base_url: config.public_base_url.clone(),
        shell_loader: StorefrontShellLoader::from_env(),
    };

    let api_v1 = identity_routes(identity_state)
        .merge(catalog_public_routes(catalog_state.clone()))
        .merge(stands_public_routes(catalog_state.clone()))
        .merge(catalog_admin_routes(catalog_state.clone()))
        .merge(product_images_admin_routes(catalog_state.clone()))
        .merge(stands_admin_routes(catalog_state))
        .merge(inventory_admin_routes(inventory_state))
        .merge(cart_routes(checkout_state))
        .merge(shipping_routes(shipping_state))
        .merge(fulfillment_admin_routes(fulfillment_state))
        .merge(orders_routes(orders_state))
        .merge(support_routes(support_state))
        .merge(payment_routes(payments_state))
        .merge(refund_routes(refunds_state))
        .merge(financial_admin_routes(financial_state))
        .merge(operations_routes(operations_state))
        .layer(session_layer)
        .fallback(api_not_found);

    let mut router = Router::new()
        .route("/health/live", get(health_live))
        .route("/health/ready", get(health_ready))
        .with_state(AppState { db })
        .merge(media_public_routes(image_storage))
        .merge(open_graph_routes(og_state))
        .nest("/api/v1", api_v1);

    if config.swagger_enabled() {
        router = router
            .merge(SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()));
    }

    let cors = build_cors_layer(&config.allowed_origins);
    let security_cfg = SecurityHeadersConfig {
        enable_hsts: config.cookie_secure,
    };
    let trust_headers_without_peer =
        !matches!(config.app_env, crate::bootstrap::config::AppEnv::Production);
    let rate_limit_state = ApiRateLimitState::new(trust_headers_without_peer);

    router
        .layer(middleware::from_fn_with_state(
            rate_limit_state,
            api_rate_limit_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            security_cfg,
            security_headers_middleware,
        ))
        .layer(
            ServiceBuilder::new()
                .set_x_request_id(MakeRequestUuid)
                .layer(TraceLayer::new_for_http())
                .layer(PropagateRequestIdLayer::new(request_id_header))
                .layer(cors),
        )
}

fn build_cors_layer(allowed_origins: &[String]) -> CorsLayer {
    let origins: Vec<HeaderValue> = allowed_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect();

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static(CSRF_HEADER_NAME),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("x-request-id"),
        ])
}

#[utoipa::path(
    get,
    path = "/health/live",
    tag = "health",
    responses(
        (status = 200, description = "Serviço ativo", body = HealthResponse)
    )
)]
pub async fn health_live() -> (StatusCode, Json<HealthResponse>) {
    (StatusCode::OK, Json(HealthResponse { status: "ok" }))
}

#[utoipa::path(
    get,
    path = "/health/ready",
    tag = "health",
    responses(
        (status = 200, description = "Serviço pronto e banco acessível", body = HealthResponse),
        (status = 503, description = "Dependência obrigatória indisponível", body = HealthResponse)
    )
)]
pub async fn health_ready(State(state): State<AppState>) -> (StatusCode, Json<HealthResponse>) {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await
    {
        Ok(1) => (StatusCode::OK, Json(HealthResponse { status: "ready" })),
        Ok(_) | Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: "unavailable",
            }),
        ),
    }
}

async fn api_not_found(headers: HeaderMap) -> ProblemDetails {
    ProblemDetails::not_found("The requested API endpoint does not exist.")
        .with_request_id(extract_request_id(&headers))
}
