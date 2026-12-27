use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::build_router_with_providers,
    checkout::adapters::inbound::http::CART_COOKIE_NAME,
    config::{AppConfig, AppEnv, ShippingConfig},
    identity::{
        adapters::inbound::{
            csrf::CSRF_HEADER_NAME,
            http::{AddressDto, MeResponse, SharedTokenVerifier},
            session::SESSION_COOKIE_NAME,
        },
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims},
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
    shipping::{
        adapters::{
            inbound::http::{CheckoutQuoteResponseDto, ShippingQuoteResponseDto},
            outbound::melhor_envio::MelhorEnvioShippingAdapter,
        },
        application::ports::SharedShippingProvider,
    },
};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

struct MockVerifier;

impl IdentityTokenVerifier for MockVerifier {
    async fn verify_id_token(
        &self,
        raw_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new(
                "https://accounts.google.com",
                format!("sub-{raw_token}"),
            )?,
            email: Some(format!("{raw_token}@example.com")),
            email_verified: true,
            full_name: format!("Cliente {raw_token}"),
        })
    }
}

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Test,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 3000),
        database_url: "postgres://unused".into(),
        allowed_origins: vec!["http://localhost:4200".into()],
        cookie_secure: false,
        google_client_id: Some("test-client-id.apps.googleusercontent.com".into()),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-ship-{}", Uuid::new_v4())),
        public_base_url: "http://localhost:4200".into(),
    }
}

fn extract_cookie_pair(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    for val in headers.get_all(header::SET_COOKIE) {
        if let Ok(s) = val.to_str() {
            let first = s.split(';').next().unwrap_or_default().trim();
            if first.starts_with(&format!("{name}=")) {
                return Some(first.to_string());
            }
        }
    }
    None
}

async fn seed_product(pool: &PgPool, sku: &str, price: Decimal) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE,
            $5, 130, 8.00, 8.00, 7.00
         )",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .bind(price)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn shipping_and_checkout_quote_http_enforce_cep_eligibility_ownership_and_divergences(
    pool: PgPool,
) {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.unwrap();

    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/calculate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 2,
                "name": "SEDEX",
                "price": "31.40",
                "custom_price": "31.40",
                "delivery_time": 2,
                "company": { "id": 1, "name": "Correios" },
                "error": null
            }
        ])))
        .mount(&mock_server)
        .await;

    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active, evidence_note
         ) VALUES ($1, 'MELHOR_ENVIO', '2', 'SEDEX', 'MG', ARRAY['MG','SP'], TRUE, 4, TRUE, 'Teste HTTP')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let prod_id = seed_product(&pool, "SHIP-HTTP-01", Decimal::new(5000, 2)).await;
    inv_svc
        .register_initial_entry(prod_id, 10, Uuid::new_v4(), "Inicial", None)
        .await
        .unwrap();

    let adapter = MelhorEnvioShippingAdapter::new(
        mock_server.uri(),
        "me-http-token",
        "Ibaretama (dev@ibaretama.example)",
    )
    .unwrap();
    let app = build_router_with_providers(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(MockVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(adapter),
    );

    // 1. Add item to anonymous cart
    let add_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/cart/items")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(
                    json!({ "product_id": prod_id, "quantity": 2 }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);
    let cart_cookie = extract_cookie_pair(add_resp.headers(), CART_COOKIE_NAME).unwrap();

    // 2. Invalid CEP returns 400
    let bad_cep = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/shipping/quotes")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cart_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(json!({ "postal_code": "123" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_cep.status(), StatusCode::BAD_REQUEST);

    // 3. Unlisted destination state (RS -> 90010000) returns 422 fail-closed
    let unlisted = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/shipping/quotes")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cart_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(
                    json!({ "postal_code": "90010-000" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unlisted.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // 4. Eligible destination SP (01153-000) returns 200 OK with no-store & bare_root_notice
    let est_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/shipping/quotes")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cart_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(
                    json!({ "postal_code": "01153-000" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(est_resp.status(), StatusCode::OK);
    assert_eq!(
        est_resp
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let est_quote: ShippingQuoteResponseDto =
        serde_json::from_slice(&est_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(est_quote.options.len(), 1);
    assert_eq!(est_quote.options[0].price, "31.40");
    assert!(est_quote.bare_root_notice.contains("raiz nua"));

    // 5. Anonymous POST /api/v1/checkout/quote returns 401
    let anon_cq = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/checkout/quote")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "address_id": Uuid::new_v4(),
                        "selected_service_code": "2"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(anon_cq.status(), StatusCode::UNAUTHORIZED);

    // 6. Customer Alice logs in (merging anonymous cart) and creates her address
    let login_alice = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cart_cookie)
                .body(Body::from(json!({ "id_token": "alice-ship" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_alice.status(), StatusCode::OK);
    let alice_cookie = extract_cookie_pair(login_alice.headers(), SESSION_COOKIE_NAME).unwrap();
    let alice_me: MeResponse =
        serde_json::from_slice(&login_alice.into_body().collect().await.unwrap().to_bytes())
            .unwrap();

    let addr_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/me/addresses")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &alice_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header(CSRF_HEADER_NAME, &alice_me.csrf_token)
                .body(Body::from(
                    json!({
                        "recipient_name": "Alice",
                        "postal_code": "01153000",
                        "street": "Rua A",
                        "number": "10",
                        "neighborhood": "Barra Funda",
                        "city": "Sao Paulo",
                        "state": "SP",
                        "is_default": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(addr_resp.status(), StatusCode::CREATED);
    let alice_addr: AddressDto =
        serde_json::from_slice(&addr_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();

    // 7. Customer Bob cannot quote using Alice's address_id -> 404 Not Found
    let login_bob = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "id_token": "bob-ship" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let bob_cookie = extract_cookie_pair(login_bob.headers(), SESSION_COOKIE_NAME).unwrap();
    let bob_me: MeResponse =
        serde_json::from_slice(&login_bob.into_body().collect().await.unwrap().to_bytes()).unwrap();

    let bob_idor = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/checkout/quote")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &bob_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header(CSRF_HEADER_NAME, &bob_me.csrf_token)
                .body(Body::from(
                    json!({
                        "address_id": alice_addr.id,
                        "selected_service_code": "2"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bob_idor.status(), StatusCode::NOT_FOUND);

    // 8. Alice generates definitive CheckoutQuote (items 100.00 + shipping 31.40 = 131.40)
    let cq_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/checkout/quote")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &alice_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header(CSRF_HEADER_NAME, &alice_me.csrf_token)
                .body(Body::from(
                    json!({
                        "address_id": alice_addr.id,
                        "selected_service_code": "2",
                        "shipping_quote_id": est_quote.quote_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cq_resp.status(), StatusCode::OK);
    let cq: CheckoutQuoteResponseDto =
        serde_json::from_slice(&cq_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(cq.items_subtotal, "100.00");
    assert_eq!(cq.shipping_amount, "31.40");
    assert_eq!(cq.total_amount, "131.40");
    assert_eq!(cq.quote_hash.len(), 64);
}
