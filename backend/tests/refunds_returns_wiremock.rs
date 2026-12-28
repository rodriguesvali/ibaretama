use std::net::SocketAddr;

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::Utc;
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::{
        MIGRATOR, build_payment_service, build_router_with_all,
        config::{AppConfig, AppEnv, MercadoPagoConfig, PaymentConfig, ShippingConfig},
    },
    identity::{
        adapters::inbound::http::SharedTokenVerifier,
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims},
    },
    payments::{
        adapters::outbound::mercadopago::MercadoPagoPaymentAdapter,
        application::ports::SharedPaymentProvider, domain::MercadoPagoMode,
    },
    shipping::{
        adapters::outbound::melhor_envio::UnconfiguredShippingProvider,
        application::ports::SharedShippingProvider,
    },
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as header_matcher, method, path},
};

const ORIGIN: &str = "http://localhost:4200";

struct StubGoogleVerifier;

impl IdentityTokenVerifier for StubGoogleVerifier {
    async fn verify_id_token(
        &self,
        id_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", id_token)?,
            email: Some(format!("{id_token}@ibaretama.local")),
            email_verified: true,
            full_name: format!("Usuario {id_token}"),
        })
    }
}

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-ref-{}", Uuid::new_v4())),
        public_base_url: ORIGIN.into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec![ORIGIN.into()],
        cookie_secure: false,
    }
}

async fn login(app: &Router, sub: &str) -> (String, String, Uuid) {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/google")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, ORIGIN)
        .body(Body::from(json!({ "id_token": sub }).to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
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
    let body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let csrf = body["csrf_token"].as_str().unwrap().to_string();
    let user_id = Uuid::parse_str(body["user"]["id"].as_str().unwrap()).unwrap();
    (cookie, csrf, user_id)
}

async fn authed_json(
    app: &Router,
    method: Method,
    uri: &str,
    cookie: &str,
    csrf: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, ORIGIN)
        .header("x-csrf-token", csrf);
    let body = if let Some(p) = payload {
        b = b.header(header::CONTENT_TYPE, "application/json");
        Body::from(p.to_string())
    } else {
        Body::empty()
    };
    let resp = app.clone().oneshot(b.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, json)
}

async fn seed_product(pool: &PgPool, sku: &str, modality: &str, physical: i32, sold: i32) -> Uuid {
    let prod_id = Uuid::new_v4();
    let slug = format!("prod-{}-{}", sku.to_lowercase(), prod_id.simple());
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, $5::product_modality, 'ACTIVE'::product_status, TRUE,
            100.00, 150, 10, 10, 8
         )",
    )
    .bind(prod_id)
    .bind(sku)
    .bind(slug)
    .bind(format!("Suculenta {sku}"))
    .bind(modality)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty)
         VALUES ($1, $2, 0, $3, 0, 0)",
    )
    .bind(prod_id)
    .bind(physical)
    .bind(sold)
    .execute(pool)
    .await
    .unwrap();
    prod_id
}

#[allow(clippy::too_many_arguments)]
async fn seed_paid_order(
    pool: &PgPool,
    customer_id: Uuid,
    product_id: Uuid,
    sku: &str,
    modality: &str,
    qty: i32,
    total_amount: Decimal,
    order_status: &str,
    provider_payment_id: &str,
) -> Uuid {
    let order_id = Uuid::new_v4();
    let seq: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
        .fetch_one(pool)
        .await
        .unwrap();
    let public_number = format!("IBA-{seq:08}");

    let shipping_amount = Decimal::new(2000, 2);
    let items_subtotal = total_amount - shipping_amount;
    let unit_price = (items_subtotal / Decimal::from(qty)).round_dp(2);

    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, status, currency,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at, paid_at
         ) VALUES (
            $1, $2, $3, $4::order_status, 'BRL',
            $5, $6, $7,
            $8, $9, 'v1', NOW(), NOW()
         )",
    )
    .bind(order_id)
    .bind(&public_number)
    .bind(customer_id)
    .bind(order_status)
    .bind(items_subtotal)
    .bind(shipping_amount)
    .bind(total_amount)
    .bind(json!({
        "recipient_name": "Cliente Teste",
        "postal_code": "60115000",
        "street": "Av Beira Mar",
        "number": "100",
        "complement": null,
        "neighborhood": "Meireles",
        "city": "Fortaleza",
        "state": "CE"
    }))
    .bind(json!({
        "provider_code": "MELHOR_ENVIO",
        "service_code": "2",
        "service_name": "SEDEX",
        "carrier": "Correios",
        "estimated_delivery_days": 4,
        "box_profile_code": "BOX_P",
        "packaging_rule_version": 1,
        "gross_weight_grams": 300,
        "outer_length_cm": "18.00",
        "outer_width_cm": "14.00",
        "outer_height_cm": "10.00",
        "bare_root_notice": "Envio em raiz nua"
    }))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO order_items (
            id, order_id, product_id, sku, product_name, modality, quantity, unit_price, subtotal
         ) VALUES ($1, $2, $3, $4, $5, $6::product_modality, $7, $8, $9)",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(product_id)
    .bind(sku)
    .bind(format!("Suculenta {sku}"))
    .bind(modality)
    .bind(qty)
    .bind(unit_price)
    .bind(items_subtotal)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO payment_effects (
            id, order_id, provider_code, provider_payment_id, effect_type,
            currency, amount, provider_status
         ) VALUES ($1, $2, 'MERCADO_PAGO', $3, 'APPLIED_TO_ORDER', 'BRL', $4, 'approved')",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(provider_payment_id)
    .bind(total_amount)
    .execute(pool)
    .await
    .unwrap();

    order_id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn com09_cancellations_admin_only_refunds_reconciliation_returns_and_concurrency(
    pool: PgPool,
) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mp_mock = MockServer::start().await;

    let config = test_config();
    let mp_adapter = MercadoPagoPaymentAdapter::new(
        mp_mock.uri(),
        "TEST-MP-TOKEN-5B",
        MercadoPagoMode::Orders,
        true,
    )
    .unwrap();
    let payment_config = PaymentConfig {
        mercado_pago: MercadoPagoConfig {
            base_url: mp_mock.uri(),
            access_token: Some("TEST-MP-TOKEN-5B".into()),
            webhook_secret: Some("secret-5b".into()),
            collector_id: None,
            mode: MercadoPagoMode::Orders,
            use_sandbox_init_point: true,
            notification_url: None,
        },
    };
    let payment_service = build_payment_service(
        pool.clone(),
        &config,
        &payment_config,
        SharedPaymentProvider::new(mp_adapter),
    );
    let app = build_router_with_all(
        pool.clone(),
        &config,
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(UnconfiguredShippingProvider),
        None,
        payment_service,
    );

    let (admin_cookie, admin_csrf, admin_id) = login(&app, "sub-admin-5b").await;
    let (manager_cookie, manager_csrf, manager_id) = login(&app, "sub-manager-5b").await;
    let (cust_cookie, cust_csrf, customer_id) = login(&app, "sub-customer-5b").await;

    sqlx::query("UPDATE users SET role = 'ADMIN' WHERE id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET role = 'MANAGER' WHERE id = $1")
        .bind(manager_id)
        .execute(&pool)
        .await
        .unwrap();

    // =========================================================================
    // 1. Pre-dispatch cancellation, stock destination (1 apt + 1 loss), ADMIN-only RBAC,
    //    partial refund ceiling, and UNKNOWN timeout reconciliation without duplicate POST
    // =========================================================================
    let std_prod = seed_product(&pool, "STD-5B-1", "STANDARD", 2, 2).await;
    let order1 = seed_paid_order(
        &pool,
        customer_id,
        std_prod,
        "STD-5B-1",
        "STANDARD",
        2,
        Decimal::new(12000, 2), // R$ 120.00
        "PAID",
        "mp-pay-1001",
    )
    .await;

    // Customer requests cancellation -> opens blocking CANCELLATION_REQUESTED incident
    let (st, cancel_req_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/me/orders/{order1}/cancel-request"),
        &cust_cookie,
        &cust_csrf,
        Some(json!({ "reason": "Arrependimento antes do envio" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "customer cancel request: {cancel_req_body}"
    );
    assert_eq!(cancel_req_body["immediate_cancellation"], false);
    assert!(cancel_req_body["incident_id"].as_str().is_some());

    // Manager cancels order pre-dispatch with explicit stock destination: 1 apt, 1 loss
    let (st, cancel_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order1}/cancel"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "reason": "Cancelado a pedido do cliente antes do despacho",
            "open_refund_request": false,
            "stock_destinations": [
                { "product_id": std_prod, "apt_quantity": 1, "loss_quantity": 1 }
            ]
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "manager pre-dispatch cancel: {cancel_body}"
    );
    assert_eq!(cancel_body["order_status"], "CANCELLED");

    // Verify exact inventory balance: physical was 2, sold was 2 -> 1 apt returned to available, 1 loss removed from physical!
    let inv = sqlx::query(
        "SELECT physical_qty, reserved_qty, sold_qty FROM inventories WHERE product_id = $1",
    )
    .bind(std_prod)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(inv.get::<i32, _>("physical_qty"), 1);
    assert_eq!(inv.get::<i32, _>("sold_qty"), 0);

    // Manager creates a partial refund request of R$ 70.00
    let (st, ref1_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order1}/refunds"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "requested_amount": "70.00", "reason": "Estorno parcial 1" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "create partial refund: {ref1_body}"
    );
    let refund1_id = ref1_body["id"].as_str().unwrap().to_string();
    assert_eq!(ref1_body["status"], "REQUESTED");

    // Attempt to exceed captured ceiling (70.00 + 50.01 = 120.01 > 120.00) -> 409 Conflict!
    let (st, over_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order1}/refunds"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "requested_amount": "50.01", "reason": "Excede capturado" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "ceiling exceeded must 409: {over_body}"
    );

    // Strict RBAC (COM-09 / ADR-006): MANAGER attempting to authorize or execute refund MUST get 403 Forbidden!
    let (st, _) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund1_id}/authorize"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "authorization_note": "Tentativa manager" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "MANAGER must not authorize refund"
    );

    let (st, _) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund1_id}/execute"),
        &manager_cookie,
        &manager_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "MANAGER must not execute refund");

    // ADMIN authorizes refund1
    let (st, auth_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund1_id}/authorize"),
        &admin_cookie,
        &admin_csrf,
        Some(json!({ "authorization_note": "Autorizado pelo administrador" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "admin authorize refund: {auth_body}");
    assert_eq!(auth_body["status"], "AUTHORIZED");

    // Simulate transient 502 from Mercado Pago on first execution -> refund MUST enter UNKNOWN
    Mock::given(method("POST"))
        .and(path("/v1/payments/mp-pay-1001/refunds"))
        .and(header_matcher(
            "X-Idempotency-Key",
            format!("ibaretama:refund:{refund1_id}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&mp_mock)
        .await;

    let (st, unknown_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund1_id}/execute"),
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "transient error -> UNKNOWN: {unknown_body}"
    );
    assert_eq!(unknown_body["status"], "UNKNOWN");

    // Two suspended executions have expired. The older execution must lose its write authority
    // as soon as a newer execution claims the refund, even while the refund is still PROCESSING.
    let repository =
        ibaretama::payments::adapters::outbound::pg_refund_repository::PgRefundRepository::new(
            pool.clone(),
        );
    let refund_id = Uuid::parse_str(&refund1_id).unwrap();
    let now = Utc::now();
    let older = repository
        .claim_refund_for_execution(refund_id, now - chrono::Duration::minutes(12))
        .await
        .unwrap();
    let newer = repository
        .claim_refund_for_execution(refund_id, now - chrono::Duration::minutes(6))
        .await
        .unwrap();
    assert!(matches!(
        repository
            .mark_refund_failed(older.execution, "resultado antigo", now)
            .await,
        Err(ibaretama::payments::domain::PaymentError::Conflict(_))
    ));

    // Now simulate that Mercado Pago actually processed the refund despite the 502!
    // Reconciliation MUST query GET /v1/payments/mp-pay-1001/refunds FIRST and confirm WITHOUT calling POST again!
    Mock::given(method("GET"))
        .and(path("/v1/payments/mp-pay-1001/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 990011, "payment_id": "mp-pay-1001", "amount": 70.00, "status": "approved" }
        ])))
        .expect(1)
        .mount(&mp_mock)
        .await;

    let (st, reconciled_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund1_id}/execute"),
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "reconciled refund: {reconciled_body}");
    assert_eq!(reconciled_body["status"], "CONFIRMED");
    assert_eq!(reconciled_body["provider_refund_id"], "990011");
    assert!(matches!(
        repository
            .mark_refund_unknown(newer.execution, "timeout antigo", Utc::now())
            .await,
        Err(ibaretama::payments::domain::PaymentError::Conflict(_))
    ));
    let (persisted_status, persisted_provider_id): (String, Option<String>) = sqlx::query_as(
        "SELECT status::text, provider_refund_id FROM refund_requests WHERE id = $1",
    )
    .bind(refund_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(persisted_status, "CONFIRMED");
    assert_eq!(persisted_provider_id.as_deref(), Some("990011"));

    // =========================================================================
    // 2. Post-dispatch return inspection: UNIQUE same-specimen rule & LOSS never restores stock
    // =========================================================================
    let unique_prod = seed_product(&pool, "UNQ-5B-1", "UNIQUE", 0, 0).await;
    let order2 = seed_paid_order(
        &pool,
        customer_id,
        unique_prod,
        "UNQ-5B-1",
        "UNIQUE",
        1,
        Decimal::new(15000, 2),
        "SHIPPED",
        "mp-pay-2002",
    )
    .await;

    // Pre-dispatch cancel on SHIPPED order MUST be rejected (409)
    let (st, _) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order2}/cancel"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "reason": "Tentativa pos-despacho" })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Return inspection of UNIQUE as APT without confirming same specimen -> 409 Conflict!
    let (st, _) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order2}/returns"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "product_id": unique_prod,
            "quantity": 1,
            "disposition": "APT_FOR_RETURN",
            "is_same_unique_specimen": false,
            "condition_notes": "Nao confirmado"
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "UNIQUE requires is_same_unique_specimen=true"
    );

    // Confirm same UNIQUE specimen apt -> reintegrates physical=1, available=1
    let (st, ret_ok) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order2}/returns"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "product_id": unique_prod,
            "quantity": 1,
            "disposition": "APT_FOR_RETURN",
            "is_same_unique_specimen": true,
            "condition_notes": "Mesmo exemplar conferido por foto real, saudavel",
            "refund_amount": "150.00",
            "refund_reason": "Devolucao aceita"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "UNIQUE return ok: {ret_ok}");
    assert!(
        ret_ok["inspection"]["inventory_movement_id"]
            .as_str()
            .is_some()
    );
    assert_eq!(ret_ok["created_refund_request"]["status"], "REQUESTED");

    let unq_phys: i32 =
        sqlx::query_scalar("SELECT physical_qty FROM inventories WHERE product_id = $1")
            .bind(unique_prod)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unq_phys, 1);

    // Post-dispatch LOSS on another delivered order MUST NOT restore physical stock!
    let loss_prod = seed_product(&pool, "STD-5B-LOSS", "STANDARD", 0, 0).await;
    let order3 = seed_paid_order(
        &pool,
        customer_id,
        loss_prod,
        "STD-5B-LOSS",
        "STANDARD",
        1,
        Decimal::new(8000, 2),
        "DELIVERED",
        "mp-pay-3003",
    )
    .await;
    let (st, loss_ret) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order3}/returns"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "product_id": loss_prod,
            "quantity": 1,
            "disposition": "LOSS",
            "condition_notes": "Avaria severa no retorno"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "LOSS return: {loss_ret}");
    assert!(loss_ret["inspection"]["inventory_movement_id"].is_null());
    let loss_phys: i32 =
        sqlx::query_scalar("SELECT physical_qty FROM inventories WHERE product_id = $1")
            .bind(loss_prod)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(loss_phys, 0, "LOSS must never restore physical stock");

    // =========================================================================
    // 3. Payment dispute blocks duplicate reimbursement (COM-09)
    // =========================================================================
    let (st, disp_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order3}/disputes"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "provider_dispute_id": "MP-CBK-3003",
            "disputed_amount": "80.00",
            "reason": "Chargeback aberto pelo titular",
            "evidence_summary": "Comprovante de entrega anexado"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "dispute recorded: {disp_body}");

    let (st, _) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order3}/refunds"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "requested_amount": "10.00", "reason": "Tentativa durante chargeback" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "open dispute must block duplicate refund"
    );

    // =========================================================================
    // 4. Concurrency race: pre-dispatch CANCEL x physical DISPATCH on PREPARING order
    // =========================================================================
    let race_prod = seed_product(&pool, "STD-5B-RACE", "STANDARD", 1, 1).await;
    let race_order = seed_paid_order(
        &pool,
        customer_id,
        race_prod,
        "STD-5B-RACE",
        "STANDARD",
        1,
        Decimal::new(9000, 2),
        "PREPARING",
        "mp-pay-4004",
    )
    .await;

    let race_shipment_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO order_compliance_documents (
            id, order_id, document_type, reference_code, recorded_by
         ) VALUES ($1, $2, 'NFE_ACCESS_KEY', '35261200000000000100550010000000011000000019', $3)",
    )
    .bind(Uuid::new_v4())
    .bind(race_order)
    .bind(admin_id)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO shipments (
            id, order_id, status, provider_code, service_code, service_name, carrier,
            quoted_shipping_amount, bare_root_inspected, idempotency_key, tracking_code, label_url,
            measured_weight_grams, measured_length_cm, measured_width_cm, measured_height_cm
         ) VALUES (
            $1, $2, 'LABEL_READY', 'MELHOR_ENVIO', '2', 'SEDEX', 'Correios',
            20.00, TRUE, 'ship-race-key-001', 'BR-RACE-001', 'https://labels.test/race.pdf',
            300, 18.00, 14.00, 10.00
         )",
    )
    .bind(race_shipment_id)
    .bind(race_order)
    .execute(&pool)
    .await
    .unwrap();

    let cancel_uri = format!("/api/v1/admin/orders/{race_order}/cancel");
    let dispatch_uri = format!("/api/v1/admin/shipments/{race_shipment_id}/dispatch");
    let cancel_fut = authed_json(
        &app,
        Method::POST,
        &cancel_uri,
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "reason": "Corrida cancelamento vs despacho" })),
    );
    let dispatch_fut = authed_json(
        &app,
        Method::POST,
        &dispatch_uri,
        &admin_cookie,
        &admin_csrf,
        Some(json!({
            "tracking_code": "BR-RACE-001",
            "handoff_evidence": "Postagem simultanea balcao",
            "shipped_at": Utc::now().to_rfc3339()
        })),
    );

    let ((cancel_status, cancel_res), (dispatch_status, dispatch_res)) =
        tokio::join!(cancel_fut, dispatch_fut);

    let cancel_won = cancel_status == StatusCode::OK && dispatch_status == StatusCode::CONFLICT;
    let dispatch_won = dispatch_status == StatusCode::OK && cancel_status == StatusCode::CONFLICT;
    assert!(
        cancel_won ^ dispatch_won,
        "exactly one of cancel ({cancel_status}: {cancel_res}) or dispatch ({dispatch_status}: {dispatch_res}) must win!"
    );

    let race_inv =
        sqlx::query("SELECT physical_qty, sold_qty FROM inventories WHERE product_id = $1")
            .bind(race_prod)
            .fetch_one(&pool)
            .await
            .unwrap();
    if cancel_won {
        assert_eq!(race_inv.get::<i32, _>("physical_qty"), 1);
        assert_eq!(race_inv.get::<i32, _>("sold_qty"), 0);
    } else {
        assert_eq!(race_inv.get::<i32, _>("physical_qty"), 0);
        assert_eq!(race_inv.get::<i32, _>("sold_qty"), 0);
    }

    mp_mock.verify().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn orders_api_refund_and_reconciliation_wiremock(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mp_mock = MockServer::start().await;

    let config = test_config();
    let mp_adapter = MercadoPagoPaymentAdapter::new(
        mp_mock.uri(),
        "TEST-MP-TOKEN-ORD-REF",
        MercadoPagoMode::Orders,
        true,
    )
    .unwrap();
    let payment_config = PaymentConfig {
        mercado_pago: MercadoPagoConfig {
            base_url: mp_mock.uri(),
            access_token: Some("TEST-MP-TOKEN-ORD-REF".into()),
            webhook_secret: Some("secret-ord-ref".into()),
            collector_id: Some("3972722994".into()),
            mode: MercadoPagoMode::Orders,
            use_sandbox_init_point: true,
            notification_url: None,
        },
    };
    let payment_service = build_payment_service(
        pool.clone(),
        &config,
        &payment_config,
        SharedPaymentProvider::new(mp_adapter),
    );
    let app = build_router_with_all(
        pool.clone(),
        &config,
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(UnconfiguredShippingProvider),
        None,
        payment_service,
    );

    let (admin_cookie, admin_csrf, admin_id) = login(&app, "sub-admin-ord-ref").await;
    let (_, _, customer_id) = login(&app, "sub-cust-ord-ref").await;
    sqlx::query("UPDATE users SET role = 'ADMIN' WHERE id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await
        .unwrap();

    let prod_id = seed_product(&pool, "ORD-REF-01", "STANDARD", 2, 1).await;
    let order_id = seed_paid_order(
        &pool,
        customer_id,
        prod_id,
        "ORD-REF-01",
        "STANDARD",
        1,
        Decimal::new(12000, 2),
        "PAID",
        "PAY01ORD999",
    )
    .await;

    // Seed Orders API payment_intent + payment_attempt with ORD reference
    let intent_id = Uuid::new_v4();
    let attempt_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payment_intents (
            id, order_id, customer_id, provider_code, provider_mode, expected_amount, status
         ) VALUES ($1, $2, $3, 'MERCADO_PAGO', 'orders', 120.00, 'APPROVED')",
    )
    .bind(intent_id)
    .bind(order_id)
    .bind(customer_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO payment_attempts (
            id, payment_intent_id, order_id, attempt_number, idempotency_key,
            provider_code, provider_mode, provider_reference, status
         ) VALUES (
            $1, $2, $3, 1, 'att-ord-ref-1', 'MERCADO_PAGO', 'orders', 'ORD01TESTREFUND', 'APPROVED'
         )",
    )
    .bind(attempt_id)
    .bind(intent_id)
    .bind(order_id)
    .execute(&pool)
    .await
    .unwrap();

    let (st, created_ref) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/orders/{order_id}/refunds"),
        &admin_cookie,
        &admin_csrf,
        Some(json!({
            "requested_amount": "50.00",
            "reason": "Estorno parcial via Orders API"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let refund_id = created_ref["id"].as_str().unwrap().to_string();

    let (st, _) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund_id}/authorize"),
        &admin_cookie,
        &admin_csrf,
        Some(json!({ "authorization_note": "Aprovado ADMIN" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 1. Transient 503 on POST /v1/orders/ORD01TESTREFUND/refund -> UNKNOWN
    Mock::given(method("POST"))
        .and(path("/v1/orders/ORD01TESTREFUND/refund"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .mount(&mp_mock)
        .await;

    let (st, unknown_res) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund_id}/execute"),
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(unknown_res["status"], "UNKNOWN");

    // 2. Retry reconciles via GET /v1/orders/ORD01TESTREFUND and confirms WITHOUT posting again
    Mock::given(method("GET"))
        .and(path("/v1/orders/ORD01TESTREFUND"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "ORD01TESTREFUND",
            "status": "processed",
            "transactions": {
                "refunds": [
                    { "id": "REF01ORD50", "amount": "50.00", "status": "refunded" }
                ]
            }
        })))
        .expect(1)
        .mount(&mp_mock)
        .await;

    let (st, confirmed_res) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/refunds/{refund_id}/execute"),
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(confirmed_res["status"], "CONFIRMED");
    assert_eq!(confirmed_res["provider_refund_id"], "REF01ORD50");

    mp_mock.verify().await;
}
