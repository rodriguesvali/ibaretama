use std::net::SocketAddr;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::{MIGRATOR, build_router_with_verifier},
    config::{AppConfig, AppEnv},
    identity::{
        adapters::inbound::http::SharedTokenVerifier,
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;

#[derive(Clone)]
struct StubGoogleVerifier;

impl IdentityTokenVerifier for StubGoogleVerifier {
    async fn verify_id_token(
        &self,
        id_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        let email = format!("{id_token}@example.com");
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", id_token)?,
            email: Some(email),
            email_verified: true,
            full_name: format!("Cliente {id_token}"),
        })
    }
}

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-ord-{}", Uuid::new_v4())),
        public_base_url: "http://localhost:4200".into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec!["http://localhost:4200".into()],
        cookie_secure: false,
    }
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

#[sqlx::test(migrator = "MIGRATOR")]
async fn orders_rest_enforces_immutable_snapshots_strict_ownership_and_recover_cart(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let app = build_router_with_verifier(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
    );

    let (cookie_a, csrf_a, cust_a) = login_customer(&app, "orders-cust-a").await;
    let (cookie_b, _csrf_b, _cust_b) = login_customer(&app, "orders-cust-b").await;

    // Seed product with internal cost_price (must NEVER leak in customer order API!)
    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, cost_price, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, 'ORD-ECHE-01', 'ord-eche-01', 'Echeveria Original', 'STANDARD'::product_modality,
            'ACTIVE'::product_status, TRUE, 45.00, 12.50, 180, 10, 10, 8
         )",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty)
         VALUES ($1, 5, 0, 0)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();

    let order_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, status,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at,
            cancelled_at, cancellation_reason
         ) VALUES (
            $1, 'IBA-00000101', $2, 'CANCELLED'::order_status,
            90.00, 22.00, 112.00,
            $3, $4, 'v1', NOW(), NOW(), 'Reserva expirada sem pagamento'
         )",
    )
    .bind(order_id)
    .bind(cust_a)
    .bind(json!({
        "recipient_name": "Maria Original",
        "postal_code": "30140071",
        "street": "Rua das Suculentas",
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
        "gross_weight_grams": 560,
        "outer_length_cm": "20.00",
        "outer_width_cm": "16.00",
        "outer_height_cm": "12.00",
        "bare_root_notice": "Enviadas exclusivamente em raiz nua."
    }))
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO order_items (
            id, order_id, product_id, sku, product_name, modality,
            quantity, unit_price, subtotal, promo_applied
         ) VALUES (
            $1, $2, $3, 'ORD-ECHE-01', 'Echeveria Original', 'STANDARD'::product_modality,
            2, 45.00, 90.00, FALSE
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();

    // Mutate catalog product name & price AFTER order creation -> order snapshot MUST stay unchanged (COM-04)!
    sqlx::query(
        "UPDATE products SET commercial_name = 'Nome Alterado Depois', price_regular = 99.00 WHERE id = $1",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .unwrap();

    // 1. Customer B trying to read Customer A's order gets 404 (no leakage)
    let forbidden_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/me/orders/{order_id}"))
                .header(header::COOKIE, &cookie_b)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forbidden_resp.status(), StatusCode::NOT_FOUND);

    // 2. Customer A lists and reads own order -> immutable snapshot preserved & zero cost_price
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/me/orders")
                .header(header::COOKIE, &cookie_a)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_json: Value =
        serde_json::from_slice(&list_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(list_json["items"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["items"][0]["public_number"], "IBA-00000101");
    assert_eq!(list_json["items"][0]["total_amount"], "112.00");

    let detail_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/me/orders/{order_id}"))
                .header(header::COOKIE, &cookie_a)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail_resp.status(), StatusCode::OK);
    assert_eq!(
        detail_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    let raw_detail = String::from_utf8(
        detail_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        !raw_detail.contains("cost_price"),
        "internal cost must never leak"
    );
    assert!(
        !raw_detail.contains("12.50"),
        "internal cost value must never leak"
    );

    let detail_json: Value = serde_json::from_str(&raw_detail).unwrap();
    assert_eq!(
        detail_json["items"][0]["product_name"],
        "Echeveria Original"
    );
    assert_eq!(detail_json["items"][0]["unit_price"], "45.00");
    assert_eq!(
        detail_json["address_snapshot"]["recipient_name"],
        "Maria Original"
    );

    // 3. Recover cancelled order into active cart (picks up CURRENT catalog price 99.00, does NOT reopen order!)
    let recover_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/me/orders/{order_id}/recover-cart"))
                .header(header::COOKIE, &cookie_a)
                .header(header::ORIGIN, "http://localhost:4200")
                .header("x-csrf-token", &csrf_a)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(recover_resp.status(), StatusCode::OK);
    let rec_json: Value =
        serde_json::from_slice(&recover_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(rec_json["added_items_count"], 1);
    assert!(rec_json["skipped_items"].as_array().unwrap().is_empty());

    let cart_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/cart")
                .header(header::COOKIE, &cookie_a)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cart_resp.status(), StatusCode::OK);
    let cart_json: Value =
        serde_json::from_slice(&cart_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(cart_json["items"][0]["quantity"], 2);
    assert_eq!(cart_json["items"][0]["current_unit_price"], "99.00");
}
