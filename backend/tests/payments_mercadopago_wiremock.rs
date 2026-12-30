use std::net::SocketAddr;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::{MIGRATOR, build_router_with_all},
    config::{AppConfig, AppEnv, ShippingConfig},
    identity::{
        adapters::inbound::http::SharedTokenVerifier,
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims},
    },
    inventory::{
        adapters::outbound::{
            pg_repository::PgInventoryRepository,
            pg_reservation_repository::PgReservationRepository,
        },
        application::{
            InventoryService, reservation_service::ReservationService,
            reservation_worker::ReservationReconciliationWorker,
        },
    },
    payments::{
        adapters::outbound::{
            mercadopago::MercadoPagoPaymentAdapter, pg_payment_repository::PgPaymentRepository,
        },
        application::{
            PaymentReservationReconciler, PaymentService,
            ports::{
                CheckoutSessionLineItem, CreateCheckoutSessionRequest, PaymentProvider,
                SharedPaymentProvider,
            },
        },
        domain::{MercadoPagoMode, hmac_sha256},
    },
    shipping::{
        application::ports::{
            SharedShippingProvider, ShippingProvider, ShippingQuoteProviderRequest,
        },
        domain::{ShippingError, eligibility::RawShippingOption},
    },
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

const WEBHOOK_SECRET: &str = "test-mp-webhook-secret-2026";

struct StubGoogleVerifier;

impl IdentityTokenVerifier for StubGoogleVerifier {
    async fn verify_id_token(
        &self,
        id_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", id_token)?,
            email: Some(format!("{id_token}@example.com")),
            email_verified: true,
            full_name: format!("Cliente {id_token}"),
        })
    }
}

struct StubShipping;

impl ShippingProvider for StubShipping {
    fn provider_code(&self) -> &'static str {
        "MELHOR_ENVIO"
    }

    async fn quote(
        &self,
        _req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        Ok(vec![RawShippingOption {
            service_code: "2".into(),
            service_name: "SEDEX".into(),
            carrier: "Correios".into(),
            price: Decimal::new(2000, 2),
            delivery_days: 3,
            provider_expires_at: None,
        }])
    }
}

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-pay-{}", Uuid::new_v4())),
        public_base_url: "http://localhost:4200".into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec!["http://localhost:4200".into()],
        cookie_secure: false,
    }
}

fn sign_mp_webhook(data_id: &str, request_id: &str, ts: &str, secret: &str) -> String {
    let manifest = format!(
        "id:{};request-id:{request_id};ts:{ts};",
        data_id.to_ascii_lowercase()
    );
    let mac = hex::encode(hmac_sha256(secret.as_bytes(), manifest.as_bytes()));
    format!("ts={ts},v1={mac}")
}

async fn login_customer(app: &axum::Router, sub: &str) -> (String, String, Uuid) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(json!({ "id_token": sub }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find_map(|v| {
            let s = v.to_str().ok()?;
            s.starts_with("ibaretama_sid=")
                .then(|| s.split(';').next().unwrap().to_string())
        })
        .expect("session cookie");
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json_body: Value = serde_json::from_slice(&body).unwrap();
    let csrf = json_body["csrf_token"].as_str().unwrap().to_string();
    let user_id = Uuid::parse_str(json_body["user"]["id"].as_str().unwrap()).unwrap();
    (cookie, csrf, user_id)
}

async fn seed_store_fixtures(pool: &PgPool, sku: &str, price: &str, qty: i32) -> Uuid {
    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name,
            allowed_origin_state, allowed_destination_states,
            bare_root_confirmed, max_transit_days, is_active, evidence_note
         ) VALUES (
            $1, 'MELHOR_ENVIO', '2', 'SEDEX',
            'MG', ARRAY['MG', 'SP'], TRUE, 5, TRUE, 'Teste pagamentos'
         ) ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .execute(pool)
    .await
    .unwrap();

    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE,
            $5::numeric, 150, 10, 10, 8
         )",
    )
    .bind(prod_id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Suculenta {sku}"))
    .bind(price)
    .execute(pool)
    .await
    .unwrap();

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    inv_svc
        .register_initial_entry(prod_id, qty, Uuid::new_v4(), "Inicial", None)
        .await
        .unwrap();

    prod_id
}

async fn create_customer_address(app: &axum::Router, cookie: &str, csrf: &str) -> Uuid {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/me/addresses")
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "recipient_name": "Cliente Teste",
                        "postal_code": "30140071",
                        "street": "Rua das Flores",
                        "number": "10",
                        "neighborhood": "Funcionarios",
                        "city": "Belo Horizonte",
                        "state": "MG",
                        "is_default": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    Uuid::parse_str(body["id"].as_str().unwrap()).unwrap()
}

async fn run_checkout_confirm_via_http(
    app: &axum::Router,
    cookie: &str,
    csrf: &str,
    prod_id: Uuid,
    addr_id: Uuid,
    idem_key: &str,
) -> Value {
    // 1. Add item to cart
    let add_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/cart/items")
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "product_id": prod_id, "quantity": 1 }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);

    // 2. Create CheckoutQuote
    let quote_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/checkout/quote")
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "address_id": addr_id, "selected_service_code": "2" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(quote_resp.status(), StatusCode::OK);
    let quote_json: Value =
        serde_json::from_slice(&quote_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();

    // 3. Confirm checkout atomically
    let confirm_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/checkout/confirm")
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", csrf)
                .header("idempotency-key", idem_key)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "checkout_quote_id": quote_json["checkout_quote_id"],
                        "quote_hash": quote_json["quote_hash"],
                        "terms_version": "2026-v1",
                        "terms_accepted": true,
                        "bare_root_acknowledged": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(confirm_resp.status(), StatusCode::OK);
    serde_json::from_slice(&confirm_resp.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn mercadopago_webhook_security_happy_path_duplicate_and_second_payment_exception(
    pool: PgPool,
) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mock_server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/v1/orders"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "ORD-MP-001",
            "status": "created",
            "checkout_url": "https://sandbox.mercadopago.com.br/checkout/v1/redirect?pref_id=ORD-MP-001"
        })))
        .mount(&mock_server)
        .await;

    let adapter = MercadoPagoPaymentAdapter::new(
        mock_server.uri(),
        "TEST-MP-ACCESS-TOKEN",
        MercadoPagoMode::Orders,
        true,
    )
    .unwrap();
    let payment_service = PaymentService::new(
        PgPaymentRepository::new(pool.clone()),
        SharedPaymentProvider::new(adapter),
        "http://localhost:4200",
        Some(WEBHOOK_SECRET.into()),
    );

    let app = build_router_with_all(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(StubShipping),
        None,
        payment_service,
    );

    // 1. Invalid HMAC signature MUST be rejected with 401 and leave payment_inbox empty
    let bad_sig_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=999&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-bad-1")
                .header("x-signature", "ts=1742505638683,v1=0000000000000000000000000000000000000000000000000000000000000000")
                .body(Body::from(json!({ "type": "payment", "data": { "id": "999" } }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_sig_resp.status(), StatusCode::UNAUTHORIZED);

    // 2. Oversized payload (> 64 KiB) MUST return 413 Payload Too Large
    let big_body = "x".repeat(70 * 1024);
    let too_big_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=999&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(big_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(too_big_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let inbox_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payment_inbox")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(inbox_count, 0);

    // 3. Full customer checkout -> PENDING_PAYMENT order + Checkout Pro URL
    let prod_id = seed_store_fixtures(&pool, "MP-FLOW-1", "80.00", 3).await;
    let (cookie, csrf, _cust_id) = login_customer(&app, "mp-buyer-1").await;
    let addr_id = create_customer_address(&app, &cookie, &csrf).await;
    let confirm_json =
        run_checkout_confirm_via_http(&app, &cookie, &csrf, prod_id, addr_id, "idem-mp-flow-1")
            .await;

    let order_id = Uuid::parse_str(confirm_json["order"]["order_id"].as_str().unwrap()).unwrap();
    assert_eq!(confirm_json["order"]["total_amount"], "100.00"); // 80.00 + 20.00
    assert_eq!(confirm_json["payment"]["intent_status"], "READY");
    assert!(
        confirm_json["payment"]["checkout_url"]
            .as_str()
            .unwrap()
            .contains("ORD-MP-001")
    );

    // 4. Signed webhook for approved payment #777001 -> Order PAID + Stock CONSUMED (sold=1, available=2)!
    Mock::given(method("GET"))
        .and(path("/v1/payments/777001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 777001,
            "status": "approved",
            "status_detail": "accredited",
            "currency_id": "BRL",
            "transaction_amount": 100.00,
            "external_reference": order_id.to_string()
        })))
        .mount(&mock_server)
        .await;

    let sig_1 = sign_mp_webhook("777001", "req-mp-1", "1742505638683", WEBHOOK_SECRET);
    let wh_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=777001&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-mp-1")
                .header("x-signature", &sig_1)
                .body(Body::from(
                    json!({ "type": "payment", "data": { "id": "777001" } }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wh_resp.status(), StatusCode::OK);

    // Order is now PAID, reservation CONSUMED, stock sold=1
    let order_status: String = sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
        .bind(order_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(order_status, "PAID");

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let bal = inv_svc.get_single_balance(prod_id).await.unwrap().unwrap();
    assert_eq!(
        (bal.physical, bal.reserved, bal.sold, bal.available()),
        (3, 0, 1, 2)
    );

    // 5. Duplicate webhook (same payment id, new request-id) -> 200 OK & zero extra stock deduction!
    let sig_dup = sign_mp_webhook("777001", "req-mp-1-retry", "1742505640000", WEBHOOK_SECRET);
    let dup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=777001&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-mp-1-retry")
                .header("x-signature", &sig_dup)
                .body(Body::from(
                    json!({ "type": "payment", "data": { "id": "777001" } }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_resp.status(), StatusCode::OK);
    let bal_after_dup = inv_svc.get_single_balance(prod_id).await.unwrap().unwrap();
    assert_eq!(bal_after_dup.sold, 1);

    // 6. Second DISTINCT approved payment (#777002) for already-PAID order -> DUPLICATE_PAYMENT_EXCEPTION + blocking incident, sold STAYS 1!
    Mock::given(method("GET"))
        .and(path("/v1/payments/777002"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 777002,
            "status": "approved",
            "status_detail": "accredited",
            "currency_id": "BRL",
            "transaction_amount": 100.00,
            "external_reference": order_id.to_string()
        })))
        .mount(&mock_server)
        .await;

    let sig_2 = sign_mp_webhook("777002", "req-mp-2", "1742505650000", WEBHOOK_SECRET);
    let wh_dup_pay = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=777002&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-mp-2")
                .header("x-signature", &sig_2)
                .body(Body::from(
                    json!({ "type": "payment", "data": { "id": "777002" } }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wh_dup_pay.status(), StatusCode::OK);

    let dup_inc_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM order_incidents
         WHERE order_id = $1 AND incident_type = 'DUPLICATE_PAYMENT_APPROVED' AND status = 'OPEN'",
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(dup_inc_count, 1);
    assert_eq!(
        inv_svc
            .get_single_balance(prod_id)
            .await
            .unwrap()
            .unwrap()
            .sold,
        1
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn mercadopago_mismatch_timeout_retry_recovery_late_payment_and_worker_inbox_drain(
    pool: PgPool,
) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mock_server = MockServer::start().await;

    // Preferences mode test + simulated 504 on first checkout session creation!
    Mock::given(method("POST"))
        .and(path("/checkout/preferences"))
        .respond_with(ResponseTemplate::new(504))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/checkout/preferences"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "PREF-MP-002",
            "sandbox_init_point": "https://sandbox.mercadopago.com.br/checkout/v1/redirect?pref_id=PREF-MP-002"
        })))
        .mount(&mock_server)
        .await;

    let adapter = MercadoPagoPaymentAdapter::new(
        mock_server.uri(),
        "TEST-MP-ACCESS-TOKEN",
        MercadoPagoMode::Preferences,
        true,
    )
    .unwrap();
    let payment_service = PaymentService::new(
        PgPaymentRepository::new(pool.clone()),
        SharedPaymentProvider::new(adapter),
        "http://localhost:4200",
        Some(WEBHOOK_SECRET.into()),
    );

    let app = build_router_with_all(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(StubShipping),
        None,
        payment_service.clone(),
    );

    let prod_id = seed_store_fixtures(&pool, "MP-EDGE-1", "60.00", 5).await;

    // --- Scenario A: Initial 504 timeout -> Order preserved -> Mismatched webhook rejected -> Retry recovers approved payment by external_reference! ---
    let (cookie_a, csrf_a, _) = login_customer(&app, "mp-edge-a").await;
    let addr_a = create_customer_address(&app, &cookie_a, &csrf_a).await;
    let confirm_a =
        run_checkout_confirm_via_http(&app, &cookie_a, &csrf_a, prod_id, addr_a, "idem-edge-a")
            .await;
    let order_a = Uuid::parse_str(confirm_a["order"]["order_id"].as_str().unwrap()).unwrap();
    assert_eq!(confirm_a["payment"]["intent_status"], "FAILED_INIT");
    assert_eq!(confirm_a["payment"]["retry_available"], true);

    // Mismatched amount (79.99 instead of 80.00) MUST NOT mark order PAID, MUST open AMOUNT_OR_CURRENCY_MISMATCH incident!
    Mock::given(method("GET"))
        .and(path("/v1/payments/888001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 888001,
            "status": "approved",
            "status_detail": "accredited",
            "currency_id": "BRL",
            "transaction_amount": 79.99,
            "external_reference": order_a.to_string()
        })))
        .mount(&mock_server)
        .await;

    let sig_bad_amt = sign_mp_webhook("888001", "req-amt-1", "1742505700000", WEBHOOK_SECRET);
    let resp_bad_amt = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=888001&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-amt-1")
                .header("x-signature", &sig_bad_amt)
                .body(Body::from(
                    json!({ "type": "payment", "data": { "id": "888001" } }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_bad_amt.status(), StatusCode::OK);

    let status_a_after_mismatch: String =
        sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
            .bind(order_a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status_a_after_mismatch, "PENDING_PAYMENT");

    let mismatch_inc: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM order_incidents
         WHERE order_id = $1 AND incident_type = 'AMOUNT_OR_CURRENCY_MISMATCH' AND status = 'OPEN'",
    )
    .bind(order_a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mismatch_inc, 1);

    let retry_request = || {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/me/orders/{order_a}/retry-payment"))
            .header(header::COOKIE, &cookie_a)
            .header(header::ORIGIN, "http://localhost:4200")
            .header("x-csrf-token", &csrf_a)
            .body(Body::empty())
            .unwrap()
    };
    Mock::given(method("GET"))
        .and(path("/v1/payments/search"))
        .and(query_param("external_reference", order_a.to_string()))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;
    assert_eq!(
        app.clone().oneshot(retry_request()).await.unwrap().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    let requests = mock_server.received_requests().await.unwrap();
    let mut preferences = requests
        .iter()
        .filter(|req| req.url.path() == "/checkout/preferences");
    let payload = preferences.next().unwrap().body_json::<Value>().unwrap();
    assert!(preferences.next().is_none());
    assert!(payload.get("notification_url").is_none());
    assert_eq!(
        payload["back_urls"]["success"],
        format!("http://localhost:4200/checkout/retorno?order_id={order_a}&status=success")
    );

    Mock::given(method("GET"))
        .and(path("/v1/payments/search"))
        .and(query_param("external_reference", order_a.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 888001,
                "status": "approved",
                "currency_id": "BRL",
                "transaction_amount": 79.99,
                "external_reference": order_a.to_string()
            }]
        })))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;
    assert_eq!(
        app.clone().oneshot(retry_request()).await.unwrap().status(),
        StatusCode::CONFLICT
    );

    // Now customer clicks retry-payment, and search by external_reference reveals an approved 80.00 payment -> confirms PAID without charging again!
    Mock::given(method("GET"))
        .and(path("/v1/payments/search"))
        .and(query_param("external_reference", order_a.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 888002,
                "status": "approved",
                "status_detail": "accredited",
                "currency_id": "BRL",
                "transaction_amount": 80.00,
                "external_reference": order_a.to_string()
            }]
        })))
        .mount(&mock_server)
        .await;

    let retry_resp = app.clone().oneshot(retry_request()).await.unwrap();
    assert_eq!(retry_resp.status(), StatusCode::OK);
    let retry_json: Value =
        serde_json::from_slice(&retry_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(retry_json["intent_status"], "APPROVED");

    let status_a_final: String =
        sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
            .bind(order_a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status_a_final, "PAID");

    // --- Scenario B: An empty search preserves the reservation and the inbox recovers an approved payment. ---
    let (cookie_b, csrf_b, _) = login_customer(&app, "mp-edge-b").await;
    let addr_b = create_customer_address(&app, &cookie_b, &csrf_b).await;
    let confirm_b =
        run_checkout_confirm_via_http(&app, &cookie_b, &csrf_b, prod_id, addr_b, "idem-edge-b")
            .await;
    let order_b = Uuid::parse_str(confirm_b["order"]["order_id"].as_str().unwrap()).unwrap();
    assert_eq!(confirm_b["payment"]["intent_status"], "READY");

    // Search returns no matching payments. This does not establish that the session ended.
    Mock::given(method("GET"))
        .and(path("/v1/payments/search"))
        .and(query_param("external_reference", order_b.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [] })))
        .mount(&mock_server)
        .await;

    // Run real ReservationReconciliationWorker with PaymentReservationReconciler at +35m
    let reconciler = PaymentReservationReconciler::new(payment_service.clone());
    let worker = ReservationReconciliationWorker::new(
        ReservationService::new(PgReservationRepository::new(pool.clone())),
        reconciler,
    );
    let tick = worker
        .run_tick(Utc::now() + Duration::minutes(35))
        .await
        .unwrap();
    assert_eq!(tick.promoted_to_reconciling, 1);

    let status_b: String = sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
        .bind(order_b)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status_b, "PENDING_PAYMENT");

    let res_b_status: String =
        sqlx::query_scalar("SELECT status::text FROM stock_reservations WHERE order_id = $1")
            .bind(order_b)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(res_b_status, "RECONCILING");

    // Now an approval webhook arrives while MP GET temporarily returns 503 -> inbox stays durable (FAILED), then worker restart drains it!
    Mock::given(method("GET"))
        .and(path("/v1/payments/999001"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/payments/999001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 999001,
            "status": "approved",
            "status_detail": "accredited",
            "currency_id": "BRL",
            "transaction_amount": 80.00,
            "external_reference": order_b.to_string()
        })))
        .mount(&mock_server)
        .await;

    let sig_late = sign_mp_webhook("999001", "req-late-1", "1742505800000", WEBHOOK_SECRET);
    let late_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?data.id=999001&type=payment")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-late-1")
                .header("x-signature", &sig_late)
                .body(Body::from(
                    json!({ "type": "payment", "data": { "id": "999001" } }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    // Webhook MUST still return 200 OK because it was durably persisted in payment_inbox!
    assert_eq!(late_resp.status(), StatusCode::OK);

    let drained = payment_service
        .drain_pending_inbox(Utc::now() + Duration::minutes(15), 20)
        .await
        .unwrap();
    assert_eq!(drained, 1);
    let status_b_final: String =
        sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
            .bind(order_b)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status_b_final, "PAID");

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let final_bal = inv_svc.get_single_balance(prod_id).await.unwrap().unwrap();
    assert_eq!(
        (
            final_bal.physical,
            final_bal.reserved,
            final_bal.sold,
            final_bal.available()
        ),
        (5, 0, 2, 3)
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn closed_orders_session_releases_stock_and_late_approval_is_recorded_once(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/orders"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "ORD-MP-EXPIRES",
            "status": "created",
            "checkout_url": "https://sandbox.mercadopago.com.br/checkout/v1/redirect?pref_id=ORD-MP-EXPIRES"
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    let adapter = MercadoPagoPaymentAdapter::new(
        mock_server.uri(),
        "TEST-MP-ACCESS-TOKEN",
        MercadoPagoMode::Orders,
        true,
    )
    .unwrap();
    let payment_service = PaymentService::new(
        PgPaymentRepository::new(pool.clone()),
        SharedPaymentProvider::new(adapter),
        "http://localhost:4200",
        Some(WEBHOOK_SECRET.into()),
    );
    let app = build_router_with_all(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(StubShipping),
        None,
        payment_service.clone(),
    );

    let product_id = seed_store_fixtures(&pool, "MP-EXPIRES", "60.00", 2).await;
    let (cookie, csrf, _) = login_customer(&app, "mp-expiration").await;
    let address_id = create_customer_address(&app, &cookie, &csrf).await;
    let checkout = run_checkout_confirm_via_http(
        &app,
        &cookie,
        &csrf,
        product_id,
        address_id,
        "expires-order-1",
    )
    .await;
    assert_eq!(checkout["payment"]["intent_status"], "READY");
    let order_id = Uuid::parse_str(checkout["order"]["order_id"].as_str().unwrap()).unwrap();

    let reconciler = PaymentReservationReconciler::new(payment_service);
    let worker = ReservationReconciliationWorker::new(
        ReservationService::new(PgReservationRepository::new(pool.clone())),
        reconciler,
    );
    let now = Utc::now();
    let cases = [
        (
            35,
            "created",
            json!([{ "id": "PAY-REJECTED", "status": "rejected" }]),
            "RECONCILING",
        ),
        (
            65,
            "expired",
            json!([
                { "id": "PAY-REJECTED", "status": "rejected" },
                { "id": "PAY-PENDING", "status": "pending" }
            ]),
            "RECONCILING",
        ),
        (
            95,
            "expired",
            json!([
                { "id": "PAY-REJECTED", "status": "rejected" },
                { "id": "PAY-UNMAPPED", "status": "unexpected" }
            ]),
            "RECONCILING",
        ),
        (
            130,
            "expired",
            json!([{ "id": "PAY-REJECTED", "status": "rejected" }]),
            "EXPIRED",
        ),
    ];
    let inventory = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    for (minutes, provider_status, payments, expected_reservation_status) in cases {
        let _mock = Mock::given(method("GET"))
            .and(path("/v1/orders/ORD-MP-EXPIRES"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "ORD-MP-EXPIRES",
                "status": provider_status,
                "external_reference": order_id.to_string(),
                "transactions": { "payments": payments }
            })))
            .expect(1)
            .mount_as_scoped(&mock_server)
            .await;
        worker
            .run_tick(now + Duration::minutes(minutes))
            .await
            .unwrap();
        let reservation_status: String =
            sqlx::query_scalar("SELECT status::text FROM stock_reservations WHERE order_id = $1")
                .bind(order_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(reservation_status, expected_reservation_status);
        let balance = inventory
            .get_single_balance(product_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            balance.reserved,
            i32::from(reservation_status == "RECONCILING")
        );
    }

    Mock::given(method("GET"))
        .and(path("/v1/payments/999901"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 999901,
            "status": "approved",
            "currency_id": "BRL",
            "transaction_amount": 80.00,
            "external_reference": order_id.to_string()
        })))
        .expect(2)
        .mount(&mock_server)
        .await;

    // Distinct notification IDs exercise business deduplication after the stock was released.
    for request_id in ["late-after-release", "late-after-release-redelivery"] {
        let signature = sign_mp_webhook("999901", request_id, "1742505800000", WEBHOOK_SECRET);
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/webhooks/mercado-pago?data.id=999901&type=payment")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-request-id", request_id)
                    .header("x-signature", signature)
                    .body(Body::from(
                        json!({ "type": "payment", "data": { "id": "999901" } }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    let (order_status, reservation_status): (String, String) = sqlx::query_as(
        "SELECT o.status::text, sr.status::text FROM orders o
         JOIN stock_reservations sr ON sr.order_id = o.id WHERE o.id = $1",
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(order_status, "CANCELLED");
    assert_eq!(reservation_status, "EXPIRED");
    let incidents: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM order_incidents
         WHERE order_id = $1 AND incident_type = 'LATE_PAYMENT_AFTER_EXPIRATION' AND status = 'OPEN'",
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(incidents, 1);

    let balance = inventory
        .get_single_balance(product_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (balance.physical, balance.reserved, balance.sold),
        (2, 0, 0)
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn orders_api_schema_cancel_and_collector_id_validation_wiremock(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mock_server = MockServer::start().await;

    // 1. Assert Orders API request uses official schema (manual mode, PT30M, config.payment_method, no auto_return on http://localhost)
    Mock::given(method("POST"))
        .and(path("/v1/orders"))
        .and(wiremock::matchers::body_partial_json(json!({
            "type": "online",
            "processing_mode": "manual",
            "config": {
                "payment_method": {
                    "max_installments": 3,
                    "not_allowed_types": ["ticket"]
                }
            }
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "ORD-COLLECTOR-1",
            "status": "created",
            "user_id": "3972722994",
            "checkout_url": "https://www.mercadopago.com.br/checkout/v1/redirect?order_id=ORD-COLLECTOR-1"
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    let adapter = MercadoPagoPaymentAdapter::new(
        mock_server.uri(),
        "TEST-TOKEN-COLLECTOR",
        MercadoPagoMode::Orders,
        true,
    )
    .unwrap();
    let payment_service = PaymentService::new(
        PgPaymentRepository::new(pool.clone())
            .with_expected_collector_id(Some("3972722994".to_string())),
        SharedPaymentProvider::new(adapter.clone()),
        "http://localhost:4200",
        Some(WEBHOOK_SECRET.to_string()),
    );
    let app = build_router_with_all(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(StubShipping),
        None,
        payment_service,
    );

    let prod_id = seed_store_fixtures(&pool, "MP-COL-01", "60.00", 2).await;
    let (cookie, csrf, _) = login_customer(&app, "google-sub-collector").await;
    let addr_id = create_customer_address(&app, &cookie, &csrf).await;
    let confirm =
        run_checkout_confirm_via_http(&app, &cookie, &csrf, prod_id, addr_id, "idem-collector-1")
            .await;
    let order_id = Uuid::parse_str(confirm["order"]["order_id"].as_str().unwrap()).unwrap();

    // 2. Webhook approval returning WRONG user_id/collector_id MUST be rejected (COM-06)
    Mock::given(method("GET"))
        .and(path("/v1/orders/ORD-COLLECTOR-WRONG"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "ORD-COLLECTOR-WRONG",
            "status": "processed",
            "user_id": "9999999999",
            "external_reference": order_id.to_string(),
            "currency": "BRL",
            "total_amount": "80.00"
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    let wrong_sig = sign_mp_webhook(
        "ORD-COLLECTOR-WRONG",
        "req-col-wrong",
        "1742505900",
        WEBHOOK_SECRET,
    );
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/webhooks/mercado-pago?type=order&data.id=ORD-COLLECTOR-WRONG")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-request-id", "req-col-wrong")
                .header("x-signature", wrong_sig)
                .body(Body::from(
                    json!({ "type": "order", "data": { "id": "ORD-COLLECTOR-WRONG" } }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let status_after_wrong: String =
        sqlx::query_scalar("SELECT status::text FROM orders WHERE id = $1")
            .bind(order_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status_after_wrong, "PENDING_PAYMENT");

    let mismatch_incidents: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM order_incidents
         WHERE order_id = $1 AND incident_type = 'AMOUNT_OR_CURRENCY_MISMATCH'",
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mismatch_incidents, 1);

    // 3. Cancel unpaid order via POST /v1/orders/ORD-COLLECTOR-1/cancel -> ClosedCheckout
    Mock::given(method("POST"))
        .and(path("/v1/orders/ORD-COLLECTOR-1/cancel"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "ORD-COLLECTOR-1",
            "status": "canceled",
            "status_detail": "canceled",
            "external_reference": order_id.to_string()
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    let cancel_verdict = adapter
        .cancel_checkout_session("ORD-COLLECTOR-1", "cancel-key-1")
        .await
        .unwrap();
    assert!(matches!(
        cancel_verdict,
        ibaretama::payments::domain::OfficialPaymentVerdict::ClosedCheckout {
            ref provider_order_id,
            ..
        } if provider_order_id == "ORD-COLLECTOR-1"
    ));

    mock_server.verify().await;
}

#[tokio::test]
#[ignore = "requires live MERCADOPAGO_ACCESS_TOKEN in environment (Sandbox POC Orders vs Preferences)"]
async fn live_mercadopago_sandbox_orders_vs_preferences_poc() {
    let _ = dotenvy::dotenv();
    let token = std::env::var("MERCADOPAGO_ACCESS_TOKEN")
        .expect("set MERCADOPAGO_ACCESS_TOKEN to run live Mercado Pago Sandbox POC");

    let req = CreateCheckoutSessionRequest {
        order_id: Uuid::new_v4(),
        public_number: "IBA-00000099".into(),
        idempotency_key: format!("poc-{}", Uuid::new_v4()),
        payer_email: Some("test_user_poc@testuser.com".into()),
        items: vec![CheckoutSessionLineItem {
            sku: "POC-ECHE-01".into(),
            title: "Echeveria POC Raiz Nua".into(),
            quantity: 1,
            unit_price: Decimal::new(4990, 2),
        }],
        shipping_amount: Decimal::new(2000, 2),
        total_amount: Decimal::new(6990, 2),
        expires_at: Utc::now() + Duration::minutes(30),
        return_base_url: "https://ibaretama.example".into(),
    };

    let pref_adapter = MercadoPagoPaymentAdapter::new(
        "https://api.mercadopago.com",
        &token,
        MercadoPagoMode::Preferences,
        true,
    )
    .unwrap();
    let pref = pref_adapter
        .create_checkout_session(&req)
        .await
        .expect("Preferences API sandbox session");
    println!(
        "Preferences OK: ref={} url={}",
        pref.provider_reference, pref.checkout_url
    );

    let orders_adapter = MercadoPagoPaymentAdapter::new(
        "https://api.mercadopago.com",
        &token,
        MercadoPagoMode::Orders,
        true,
    )
    .unwrap();
    let ord = orders_adapter
        .create_checkout_session(&req)
        .await
        .expect("Orders API sandbox session");
    println!(
        "Orders OK: ref={} url={}",
        ord.provider_reference, ord.checkout_url
    );

    let queried = orders_adapter
        .query_by_resource("order", &ord.provider_reference)
        .await
        .expect("Orders API query_by_resource");
    println!("Orders GET verdict: {queried:?}");

    let canceled = orders_adapter
        .cancel_checkout_session(
            &ord.provider_reference,
            &format!("poc-cancel-{}", Uuid::new_v4()),
        )
        .await
        .expect("Orders API cancel_checkout_session");
    println!("Orders CANCEL verdict: {canceled:?}");
    assert!(matches!(
        canceled,
        ibaretama::payments::domain::OfficialPaymentVerdict::ClosedCheckout { .. }
    ));
}
