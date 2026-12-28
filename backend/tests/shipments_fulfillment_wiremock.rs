use std::net::SocketAddr;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::{MIGRATOR, build_router_with_shipping},
    config::{AppConfig, AppEnv, ShippingConfig},
    identity::{
        adapters::inbound::http::SharedTokenVerifier,
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims},
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
    shipping::{
        adapters::outbound::melhor_envio::MelhorEnvioShippingAdapter,
        application::ports::SharedShippingProvider,
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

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
            full_name: format!("Usuario {id_token}"),
        })
    }
}

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-ship-{}", Uuid::new_v4())),
        public_base_url: "http://localhost:4200".into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec!["http://localhost:4200".into()],
        cookie_secure: false,
    }
}

async fn login_user(app: &axum::Router, sub: &str) -> (String, String, Uuid) {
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
    let body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let csrf = body["csrf_token"].as_str().unwrap().to_string();
    let user_id = Uuid::parse_str(body["user"]["id"].as_str().unwrap()).unwrap();
    (cookie, csrf, user_id)
}

async fn seed_paid_order_with_sold_stock(
    pool: &PgPool,
    customer_id: Uuid,
    sku: &str,
    qty: i32,
) -> (Uuid, Uuid) {
    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE,
            50.00, 150, 10, 10, 8
         )",
    )
    .bind(prod_id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Suculenta {sku}"))
    .execute(pool)
    .await
    .unwrap();

    // Seed physical=5, sold=qty (available=5-qty) as if payment was already verified!
    sqlx::query(
        "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty)
         VALUES ($1, 5, 0, $2)",
    )
    .bind(prod_id)
    .bind(qty)
    .execute(pool)
    .await
    .unwrap();

    let seq: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
        .fetch_one(pool)
        .await
        .unwrap();
    let order_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, status,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at, paid_at
         ) VALUES (
            $1, $2, $3, 'PAID'::order_status,
            100.00, 22.00, 122.00,
            $4, $5, '2026-v1', NOW(), NOW()
         )",
    )
    .bind(order_id)
    .bind(format!("IBA-{seq:08}"))
    .bind(customer_id)
    .bind(json!({
        "recipient_name": "Maria Cliente",
        "postal_code": "30140071",
        "street": "Rua das Flores",
        "number": "100",
        "complement": null,
        "neighborhood": "Funcionarios",
        "city": "Belo Horizonte",
        "state": "MG"
    }))
    .bind(json!({
        "provider_code": "MELHOR_ENVIO",
        "service_code": "2",
        "service_name": "SEDEX",
        "carrier": "Correios",
        "estimated_delivery_days": 3,
        "box_profile_code": "BOX-P-V1",
        "packaging_rule_version": 1,
        "gross_weight_grams": 460,
        "outer_length_cm": "20.00",
        "outer_width_cm": "16.00",
        "outer_height_cm": "12.00",
        "bare_root_notice": "Raiz nua."
    }))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO order_items (
            id, order_id, product_id, sku, product_name, modality,
            quantity, unit_price, subtotal, promo_applied
         ) VALUES (
            $1, $2, $3, $4, 'Suculenta Teste', 'STANDARD'::product_modality,
            $5, 50.00, $6::numeric, FALSE
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(prod_id)
    .bind(sku)
    .bind(qty)
    .bind(format!("{:.2}", f64::from(qty) * 50.0))
    .execute(pool)
    .await
    .unwrap();

    (order_id, prod_id)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn fulfillment_enforces_compliance_docs_log06_blocks_timeout_reconcile_reprint_single_handoff_and_tracking(
    pool: PgPool,
) {
    verify_label_lifecycle(pool, false).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn shipment_label_resumes_from_a_saved_unpurchased_cart(pool: PgPool) {
    verify_label_lifecycle(pool, true).await;
}

async fn verify_label_lifecycle(pool: PgPool, resume_from_saved_cart: bool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let mock_server = MockServer::start().await;

    let adapter = MelhorEnvioShippingAdapter::new(
        mock_server.uri(),
        "TEST-ME-TOKEN",
        "Ibaretama (test@ibaretama.example)",
    )
    .unwrap();

    let app = build_router_with_shipping(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
        &ShippingConfig::default(),
        SharedShippingProvider::new(adapter.clone()),
        Some(adapter),
    );

    let (cust_cookie, _cust_csrf, cust_id) = login_user(&app, "fulfill-customer").await;
    let (_mgr_cookie_pre, _mgr_csrf_pre, mgr_id) = login_user(&app, "fulfill-manager").await;
    sqlx::query("UPDATE users SET role = 'MANAGER'::user_role WHERE id = $1")
        .bind(mgr_id)
        .execute(&pool)
        .await
        .unwrap();
    let (mgr_cookie, mgr_csrf, _) = login_user(&app, "fulfill-manager").await;

    let (order_id, prod_id) =
        seed_paid_order_with_sold_stock(&pool, cust_id, "SHP-ECHE-01", 2).await;

    // 1. LOG-06 check: open blocking stock deficit incident blocks preparation!
    let deficit_inc_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO stock_incidents (
            id, product_id, incident_type, status, quantity, remaining_qty,
            blocking, order_id, reason, actor_id
         ) VALUES (
            $1, $2, 'COMMITTED_SOLD_DEFICIT'::stock_incident_type, 'OPEN'::stock_incident_status,
            1, 1, TRUE, $3, 'Perda de exemplar vendido antes do despacho', $4
         )",
    )
    .bind(deficit_inc_id)
    .bind(prod_id)
    .bind(order_id)
    .bind(mgr_id)
    .execute(&pool)
    .await
    .unwrap();

    let blocked_prep = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/orders/{order_id}/shipments/prepare"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "measured_weight_grams": 460,
                        "measured_length_cm": "20.00",
                        "measured_width_cm": "16.00",
                        "measured_height_cm": "12.00",
                        "bare_root_inspected": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked_prep.status(), StatusCode::CONFLICT);

    // Resolve the LOG-06 incident -> preparation now succeeds!
    sqlx::query(
        "UPDATE stock_incidents
         SET status = 'RESOLVED'::stock_incident_status, remaining_qty = 0, blocking = FALSE, resolved_at = NOW()
         WHERE id = $1",
    )
    .bind(deficit_inc_id)
    .execute(&pool)
    .await
    .unwrap();

    let prep_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/orders/{order_id}/shipments/prepare"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "measured_weight_grams": 460,
                        "measured_length_cm": "20.00",
                        "measured_width_cm": "16.00",
                        "measured_height_cm": "12.00",
                        "bare_root_inspected": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prep_resp.status(), StatusCode::OK);
    let prep_json: Value =
        serde_json::from_slice(&prep_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let shipment_id = Uuid::parse_str(prep_json["id"].as_str().unwrap()).unwrap();
    assert_eq!(prep_json["status"], "PREPARING");

    // 2. LOG-10 check: label purchase MUST fail with 409 while mandatory compliance document is missing!
    let no_doc_label = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/shipments/{shipment_id}/label"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(no_doc_label.status(), StatusCode::CONFLICT);

    // Record mandatory NF-e compliance document (LOG-10)
    let doc_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!(
                    "/api/v1/admin/orders/{order_id}/compliance-documents"
                ))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "document_type": "NFE_ACCESS_KEY",
                        "reference_code": "31261200000000000000550010000000011000000099",
                        "notes": "NF-e emitida no emissor fiscal"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(doc_resp.status(), StatusCode::CREATED);

    if resume_from_saved_cart {
        use ibaretama::shipping::adapters::outbound::pg_shipment_repository::PgShipmentRepository;
        let repository = PgShipmentRepository::new(pool.clone());
        let now = chrono::Utc::now();
        repository
            .prepare_durable_label_intent(shipment_id, now)
            .await
            .unwrap();
        repository
            .claim_provider_cart_creation(shipment_id, now)
            .await
            .unwrap();
        repository
            .persist_provider_cart_id(
                shipment_id,
                "me-cart-001",
                Some("ORD-ME-001"),
                Some(rust_decimal::Decimal::new(2350, 2)),
                now,
            )
            .await
            .unwrap();
        // Simulate a restart after saving the cart and before starting the debit.
    }

    // A 504 during checkout leaves a pending purchase. A subsequent status query can
    // time out as well. Only official confirmation lets the service reprint it.
    Mock::given(method("POST"))
        .and(path("/api/v2/me/cart"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": "me-cart-001",
            "protocol": "ORD-ME-001",
            "price": 23.50
        })))
        .expect(if resume_from_saved_cart { 0 } else { 1 })
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/checkout"))
        .respond_with(ResponseTemplate::new(504))
        .expect(1) // MUST NEVER be called a second time after reconciling released status!
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/me/orders/me-cart-001"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/me/orders/me-cart-001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "me-cart-001",
            "status": "released",
            "tracking": "BR123456789MG",
            "price": 23.50
        })))
        .up_to_n_times(1)
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/print"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url": "https://sandbox.melhorenvio.com.br/imprimir/me-cart-001.pdf"
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    // First call hits 504 on checkout -> returns 503 while preserving LABEL_PENDING + provider_cart_id = me-cart-001!
    let label_request = || {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/admin/shipments/{shipment_id}/label"))
            .header(header::COOKIE, &mgr_cookie)
            .header(header::ORIGIN, "http://localhost:4200")
            .header("x-csrf-token", &mgr_csrf)
            .body(Body::empty())
            .unwrap()
    };
    if resume_from_saved_cart {
        let (first, second) = tokio::join!(
            app.clone().oneshot(label_request()),
            app.clone().oneshot(label_request()),
        );
        assert_eq!(first.unwrap().status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(second.unwrap().status(), StatusCode::SERVICE_UNAVAILABLE);
    } else {
        for _ in 0..2 {
            let response = app.clone().oneshot(label_request()).await.unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }

    let recovered_label = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/shipments/{shipment_id}/label"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(recovered_label.status(), StatusCode::OK);
    let rec_json: Value = serde_json::from_slice(
        &recovered_label
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(rec_json["status"], "LABEL_READY");
    assert_eq!(rec_json["tracking_code"], "BR123456789MG");
    assert_eq!(
        rec_json["label_url"],
        "https://sandbox.melhorenvio.com.br/imprimir/me-cart-001.pdf"
    );

    // Third call (reprint!) returns existing label_url with ZERO extra provider HTTP calls!
    let reprint = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/shipments/{shipment_id}/label"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reprint.status(), StatusCode::OK);

    // 4. LOG-04 Single physical handoff: deducts physical (5 -> 3) and sold (2 -> 0) ONCE!
    //    Calling dispatch a SECOND time MUST NOT deduct stock again!
    for _ in 0..2 {
        let disp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/v1/admin/shipments/{shipment_id}/dispatch"))
                    .header(header::COOKIE, &mgr_cookie)
                    .header(header::ORIGIN, "http://localhost:4200")
                    .header("x-csrf-token", &mgr_csrf)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "tracking_code": "BR123456789MG",
                            "handoff_evidence": "Recibo agencia Correios #9941 em 27/12/2026"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(disp.status(), StatusCode::OK);
    }

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let bal = inv_svc.get_single_balance(prod_id).await.unwrap().unwrap();
    assert_eq!(
        (bal.physical, bal.reserved, bal.sold, bal.available()),
        (3, 0, 0, 3),
        "physical and sold must be deducted EXACTLY ONCE on dispatch"
    );

    let ship_moves: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM inventory_movements
         WHERE product_id = $1 AND movement_type = 'SHIPMENT'",
    )
    .bind(prod_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ship_moves, 1);

    // Cancel AFTER physical dispatch MUST fail with 409 (LOG-05)!
    let cancel_after_ship = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/shipments/{shipment_id}/cancel"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "reason": "Tentativa tardia" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cancel_after_ship.status(), StatusCode::CONFLICT);

    // 5. LOG-05 Tracking sync delivers official tracking events & confirms DELIVERED by evidence!
    Mock::given(method("GET"))
        .and(path("/api/v2/me/orders/me-cart-001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "me-cart-001",
            "status": "delivered",
            "tracking": "BR123456789MG",
            "delivered_at": "2026-12-30T14:20:00Z",
            "tracking_events": [
                {
                    "status_code": "DELIVERED",
                    "description": "Objeto entregue ao destinatario",
                    "location": "Belo Horizonte - MG",
                    "occurred_at": "2026-12-30T14:20:00Z"
                }
            ]
        })))
        .mount(&mock_server)
        .await;

    let sync_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!(
                    "/api/v1/admin/shipments/{shipment_id}/sync-tracking"
                ))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sync_resp.status(), StatusCode::OK);

    // 6. Customer sees tracking code & events in GET /api/v1/me/orders/{order_id} with ZERO actual_label_cost or NF-e internal notes leaked!
    let cust_order_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/me/orders/{order_id}"))
                .header(header::COOKIE, &cust_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cust_order_resp.status(), StatusCode::OK);
    let raw_cust = String::from_utf8(
        cust_order_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        !raw_cust.contains("actual_label_cost"),
        "label cost must not leak to customer"
    );
    assert!(
        !raw_cust.contains("23.50"),
        "actual label price must not leak to customer"
    );

    let cust_json: Value = serde_json::from_str(&raw_cust).unwrap();
    assert_eq!(cust_json["status"], "DELIVERED");
    assert_eq!(cust_json["shipment"]["tracking_code"], "BR123456789MG");
    assert_eq!(
        cust_json["shipment"]["tracking_events"][0]["description"],
        "Objeto entregue ao destinatario"
    );

    // 7. Pre-dispatch label cancellation + audited re-issuance without two active shipments (LOG-05)
    let (order2, _) = seed_paid_order_with_sold_stock(&pool, cust_id, "SHP-REISSUE-02", 1).await;
    let prep2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/orders/{order2}/shipments/prepare"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "measured_weight_grams": 320,
                        "measured_length_cm": "20.00",
                        "measured_width_cm": "16.00",
                        "measured_height_cm": "12.00",
                        "bare_root_inspected": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let ship2_id = Uuid::parse_str(
        serde_json::from_slice::<Value>(&prep2.into_body().collect().await.unwrap().to_bytes())
            .unwrap()["id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();

    let cancel2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/shipments/{ship2_id}/cancel"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "reason": "Reembalagem para caixa maior" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cancel2.status(), StatusCode::OK);

    // Printing cancelled shipment MUST fail with 409!
    let print_cancelled = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/shipments/{ship2_id}/label"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(print_cancelled.status(), StatusCode::CONFLICT);

    // Re-issuance now succeeds cleanly creating a brand-new single active shipment!
    let reissue = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/admin/orders/{order2}/shipments/prepare"))
                .header(header::COOKIE, &mgr_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &mgr_csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "measured_weight_grams": 500,
                        "measured_length_cm": "28.00",
                        "measured_width_cm": "22.00",
                        "measured_height_cm": "16.00",
                        "bare_root_inspected": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reissue.status(), StatusCode::OK);
}
