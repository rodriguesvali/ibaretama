use std::net::SocketAddr;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::{
        MIGRATOR, build_router_with_verifier,
        config::{AppConfig, AppEnv},
    },
    checkout::{
        adapters::outbound::pg_cart_repository::PgCartRepository,
        application::ports::CartRepository,
    },
    identity::{
        adapters::{
            inbound::http::SharedTokenVerifier, outbound::pg_repository::PgIdentityRepository,
        },
        application::ports::{IdentityRepository, IdentityTokenVerifier},
        domain::{ExternalIdentity, IdentityError, Role, UserId, VerifiedGoogleClaims},
    },
    orders::{adapters::inbound::http::OrderItemDto, domain::OrderItemSnapshot},
    payments::{
        adapters::outbound::{
            mercadopago::MercadoPagoPaymentAdapter,
            pg_refund_repository::{CancelOrderPreDispatchInput, PgRefundRepository},
        },
        application::ports::{CreateProviderRefundRequest, PaymentProvider, ProviderRefundVerdict},
        domain::MercadoPagoMode,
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
    matchers::{method, path},
};

struct StubVerifier;
impl IdentityTokenVerifier for StubVerifier {
    async fn verify_id_token(
        &self,
        id_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", id_token)?,
            email: Some(format!("{id_token}@ibaretama.local")),
            email_verified: true,
            full_name: format!("User {id_token}"),
        })
    }
}

fn dev_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-oa-{}", Uuid::new_v4())),
        public_base_url: "http://localhost:4200".into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec!["http://localhost:4200".into()],
        cookie_secure: false,
    }
}

async fn seed_paid_order(
    pool: &PgPool,
    customer_id: Uuid,
    product_id: Uuid,
    sku: &str,
    public_seq: u32,
) -> Uuid {
    let order_id = Uuid::new_v4();
    let res_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, status, currency,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at, paid_at
         ) VALUES (
            $1, $2, $3, 'PAID'::order_status, 'BRL',
            50.00, 15.00, 65.00,
            $4, $5, 'v1', NOW(), NOW()
         )",
    )
    .bind(order_id)
    .bind(format!("IBA-{public_seq:08}"))
    .bind(customer_id)
    .bind(json!({"recipient_name":"Cliente","postal_code":"30140071","street":"Rua A","number":"1","neighborhood":"Centro","city":"BH","state":"MG"}))
    .bind(json!({"service_code":"me:1","service_name":"SEDEX","carrier":"Correios","estimated_delivery_days":3}))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO order_items (id, order_id, product_id, sku, product_name, modality, quantity, unit_price, subtotal)
         VALUES ($1, $2, $3, $4, 'Suculenta', 'STANDARD', 1, 50.00, 50.00)",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(product_id)
    .bind(sku)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at, finalized_at)
         VALUES ($1, $2, $3, $4, 'hash', 'CONSUMED'::reservation_status, NOW() + INTERVAL '30 minutes', NOW())",
    )
    .bind(res_id)
    .bind(customer_id)
    .bind(order_id)
    .bind(format!("res-{res_id}"))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO payment_intents (id, order_id, customer_id, status, provider_mode, currency, expected_amount)
         VALUES ($1, $2, $3, 'APPROVED', 'orders', 'BRL', 65.00)",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(customer_id)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO payment_effects (id, order_id, provider_code, provider_payment_id, effect_type, currency, amount, provider_status)
         VALUES ($1, $2, 'mercado_pago', $3, 'APPLIED_TO_ORDER', 'BRL', 65.00, 'approved')",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(format!("pay-{order_id}"))
    .execute(pool)
    .await
    .unwrap();

    order_id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn c5_cancel_order_only_clears_deficit_incidents_belonging_to_that_order(pool: PgPool) {
    let cust_a = Uuid::new_v4();
    let cust_b = Uuid::new_v4();
    let actor = Uuid::new_v4();
    for (id, role) in [(cust_a, "CUSTOMER"), (cust_b, "CUSTOMER"), (actor, "ADMIN")] {
        sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, $2::user_role, TRUE)")
            .bind(id)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
    }

    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated)
         VALUES ($1, 'DEF-C5-1', 'def-c5-1', 'Echeveria C5', 'STANDARD', 'ACTIVE', TRUE)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();

    // Physical 1 (belongs to Order B), sold 1 (Order B), sold_deficit 1 (Order A)
    sqlx::query(
        "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty)
         VALUES ($1, 1, 0, 1, 0, 1)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();

    let order_a = seed_paid_order(&pool, cust_a, prod_id, "DEF-C5-1", 90001).await;
    let order_b = seed_paid_order(&pool, cust_b, prod_id, "DEF-C5-1", 90002).await;

    let inc_a = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO stock_incidents (id, product_id, incident_type, status, quantity, remaining_qty, blocking, order_id, reason, actor_id)
         VALUES ($1, $2, 'COMMITTED_SOLD_DEFICIT', 'OPEN', 1, 1, TRUE, $3, 'Perda pedido A', $4)",
    )
    .bind(inc_a)
    .bind(prod_id)
    .bind(order_a)
    .bind(actor)
    .execute(&pool)
    .await
    .unwrap();

    let refund_repo = PgRefundRepository::new(pool.clone());
    // Cancel unrelated Order B -> Order B's sold unit returns to available; Order A's deficit incident MUST remain OPEN!
    refund_repo
        .cancel_paid_order_pre_dispatch(CancelOrderPreDispatchInput {
            order_id: order_b,
            actor_id: actor,
            reason: "Cliente B desistiu".into(),
            open_refund_request: false,
            stock_destinations: vec![],
            request_id: None,
            now: Utc::now(),
        })
        .await
        .unwrap();

    let (sold_after_b, sold_def_after_b): (i32, i32) =
        sqlx::query_as("SELECT sold_qty, sold_deficit_qty FROM inventories WHERE product_id = $1")
            .bind(prod_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let inc_a_status_after_b: String =
        sqlx::query_scalar("SELECT status::text FROM stock_incidents WHERE id = $1")
            .bind(inc_a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sold_after_b, 0);
    assert_eq!(sold_def_after_b, 1);
    assert_eq!(inc_a_status_after_b, "OPEN");

    // Now cancel Order A -> Order A's deficit clears AND incident A becomes RESOLVED!
    refund_repo
        .cancel_paid_order_pre_dispatch(CancelOrderPreDispatchInput {
            order_id: order_a,
            actor_id: actor,
            reason: "Cancelado por avaria".into(),
            open_refund_request: false,
            stock_destinations: vec![],
            request_id: None,
            now: Utc::now(),
        })
        .await
        .unwrap();

    let (phys_final, sold_final, sold_def_final): (i32, i32, i32) = sqlx::query_as(
        "SELECT physical_qty, sold_qty, sold_deficit_qty FROM inventories WHERE product_id = $1",
    )
    .bind(prod_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (inc_a_status_final, inc_a_rem): (String, i32) =
        sqlx::query_as("SELECT status::text, remaining_qty FROM stock_incidents WHERE id = $1")
            .bind(inc_a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(phys_final, 1);
    assert_eq!(sold_final, 0);
    assert_eq!(sold_def_final, 0);
    assert_eq!(inc_a_status_final, "RESOLVED");
    assert_eq!(inc_a_rem, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn c6_concurrent_admin_demotions_never_remove_last_active_admin(pool: PgPool) {
    let admin_a = Uuid::new_v4();
    let admin_b = Uuid::new_v4();
    for id in [admin_a, admin_b] {
        sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'ADMIN', TRUE)")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }

    let repo_a = PgIdentityRepository::new(pool.clone());
    let repo_b = PgIdentityRepository::new(pool.clone());

    let (res_a, res_b) = tokio::join!(
        repo_a.update_user_role(UserId(admin_a), UserId(admin_b), Role::Manager, None),
        repo_b.update_user_role(UserId(admin_b), UserId(admin_a), Role::Manager, None),
    );

    assert!(
        res_a.is_ok() ^ res_b.is_ok(),
        "exactly one concurrent demotion must succeed: a={res_a:?}, b={res_b:?}"
    );
    let remaining_admins: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE role = 'ADMIN'::user_role AND is_active = TRUE",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_admins, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn c7_expired_cart_with_checkout_quote_purges_cleanly(pool: PgPool) {
    let cust = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER', TRUE)")
        .bind(cust)
        .execute(&pool)
        .await
        .unwrap();
    let profile_id = Uuid::new_v4();
    sqlx::query("INSERT INTO customer_profiles (id, user_id, full_name) VALUES ($1, $2, 'C')")
        .bind(profile_id)
        .bind(cust)
        .execute(&pool)
        .await
        .unwrap();
    let addr_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO addresses (id, customer_profile_id, recipient_name, postal_code, street, number, neighborhood, city, state, is_default)
         VALUES ($1, $2, 'C', '30140071', 'Rua A', '1', 'Centro', 'BH', 'MG', TRUE)",
    )
    .bind(addr_id)
    .bind(profile_id)
    .execute(&pool)
    .await
    .unwrap();

    let box_id: Uuid = sqlx::query_scalar("SELECT id FROM box_profiles LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();

    let old_cart = Uuid::new_v4();
    let old_ts = Utc::now() - Duration::days(65);
    sqlx::query(
        "INSERT INTO carts (id, customer_id, status, expire_reason, version, expires_at, created_at, updated_at)
         VALUES ($1, $2, 'EXPIRED', 'INACTIVITY', 2, $3, $3, $3)",
    )
    .bind(old_cart)
    .bind(cust)
    .bind(old_ts)
    .execute(&pool)
    .await
    .unwrap();

    let sq_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO shipping_quotes (id, cart_id, customer_id, origin_postal_code, destination_postal_code, box_profile_id, packaging_rule_version, package_snapshot, options, provider_code, expires_at, created_at)
         VALUES ($1, $2, $3, '30140071', '30140071', $4, 1, '{}'::jsonb, '[]'::jsonb, 'melhor_envio', $5, $5)",
    )
    .bind(sq_id)
    .bind(old_cart)
    .bind(cust)
    .bind(box_id)
    .bind(old_ts)
    .execute(&pool)
    .await
    .unwrap();

    let cq_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO checkout_quotes (id, cart_id, cart_version, customer_id, address_id, shipping_quote_id, selected_service_code, selected_service_name, selected_carrier, estimated_delivery_days, currency, items_subtotal, shipping_amount, total_amount, quote_hash, commercial_snapshot, expires_at, created_at)
         VALUES ($1, $2, 1, $3, $4, $5, 'me:1', 'SEDEX', 'Correios', 3, 'BRL', 50.00, 15.00, 65.00, repeat('a', 64), '{}'::jsonb, $6, $6)",
    )
    .bind(cq_id)
    .bind(old_cart)
    .bind(cust)
    .bind(addr_id)
    .bind(sq_id)
    .bind(old_ts)
    .execute(&pool)
    .await
    .unwrap();

    let cart_repo = PgCartRepository::new(pool.clone());
    let outcome = cart_repo
        .expire_and_purge_inactive_carts(Utc::now())
        .await
        .unwrap();
    assert_eq!(outcome.purged_expired_count, 1);

    let cq_cart_id: Option<Uuid> =
        sqlx::query_scalar("SELECT cart_id FROM checkout_quotes WHERE id = $1")
            .bind(cq_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(cq_cart_id, None);
}

#[tokio::test]
async fn c9_mercadopago_refund_missing_status_fails_closed_as_uncertain() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/payments/12345/refunds"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 999888,
            "amount": 50.00
        })))
        .mount(&mock)
        .await;

    let adapter =
        MercadoPagoPaymentAdapter::new(mock.uri(), "tok", MercadoPagoMode::Orders, true).unwrap();
    let verdict = adapter
        .create_refund(&CreateProviderRefundRequest {
            provider_payment_id: "12345".into(),
            provider_order_id: None,
            idempotency_key: "key-1".into(),
            amount: Some(Decimal::new(5000, 2)),
        })
        .await
        .unwrap();
    assert!(matches!(verdict, ProviderRefundVerdict::Uncertain { .. }));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn c10_consistency_check_matches_shipment_movement_by_correlation_id(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let app = build_router_with_verifier(
        pool.clone(),
        &dev_config(),
        SharedTokenVerifier::new(StubVerifier),
    );

    let login = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(json!({ "id_token": "admin-c10" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = login
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find_map(|v| {
            let s = v.to_str().ok()?;
            s.starts_with("ibaretama_sid=")
                .then(|| s.split(';').next().unwrap().to_string())
        })
        .unwrap();
    let body: Value =
        serde_json::from_slice(&login.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let admin_id = Uuid::parse_str(body["user"]["id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE users SET role = 'ADMIN' WHERE id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await
        .unwrap();

    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated)
         VALUES ($1, 'SHIP-C10-1', 'ship-c10-1', 'Planta C10', 'STANDARD', 'ACTIVE', TRUE)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();
    let order_id = seed_paid_order(&pool, admin_id, prod_id, "SHIP-C10-1", 90010).await;
    sqlx::query("UPDATE orders SET status = 'SHIPPED' WHERE id = $1")
        .bind(order_id)
        .execute(&pool)
        .await
        .unwrap();

    let ship_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO shipments (
            id, order_id, status, idempotency_key,
            service_code, service_name, carrier, quoted_shipping_amount,
            handoff_evidence, shipped_at, shipped_by
         ) VALUES (
            $1, $2, 'SHIPPED', $3, 'me:1', 'SEDEX', 'Correios', 15.00,
            'Comprovante despacho C10', NOW(), $4
         )",
    )
    .bind(ship_id)
    .bind(order_id)
    .bind(format!("ship-{ship_id}"))
    .bind(admin_id)
    .execute(&pool)
    .await
    .unwrap();

    // Matches confirm_physical_handoff: reference_id = shipment_id, correlation_id = order_id.
    sqlx::query(
        "INSERT INTO inventory_movements (
            id, product_id, movement_type, quantity,
            physical_before, reserved_before, sold_before,
            physical_after, reserved_after, sold_after,
            actor_type, actor_id, reason, reference_id, correlation_id
         ) VALUES (
            $1, $2, 'SHIPMENT', 1, 1, 0, 1, 0, 0, 0,
            'USER', $3, 'Despacho C10', $4, $5
         )",
    )
    .bind(Uuid::new_v4())
    .bind(prod_id)
    .bind(admin_id)
    .bind(ship_id)
    .bind(order_id)
    .execute(&pool)
    .await
    .unwrap();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/operations/consistency-check")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let check: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(check["shipped_orders_without_shipment_movement_count"], 0);
    assert_eq!(check["healthy"], true);
}

#[test]
fn c12_order_item_dto_uses_canonical_media_images_300_webp_route() {
    let key = Uuid::new_v4();
    let dto = OrderItemDto::from(OrderItemSnapshot {
        id: Uuid::new_v4(),
        product_id: Uuid::new_v4(),
        sku: "SKU-1".into(),
        product_name: "Suculenta".into(),
        modality: "STANDARD".into(),
        quantity: 1,
        unit_price: Decimal::new(2500, 2),
        subtotal: Decimal::new(2500, 2),
        promo_applied: false,
        primary_image_storage_key: Some(key.to_string()),
        origin_stand_id: None,
        kit_composition_hash: None,
        kit_components: vec![],
    });
    assert_eq!(
        dto.primary_image_url.as_deref(),
        Some(format!("/media/images/{key}/300.webp").as_str())
    );
}
