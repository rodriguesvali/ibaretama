use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::build_router_with_verifier,
    checkout::adapters::inbound::http::{CART_COOKIE_NAME, CartResponseDto},
    config::{AppConfig, AppEnv},
    identity::{
        adapters::inbound::{
            csrf::CSRF_HEADER_NAME,
            http::{MeResponse, SharedTokenVerifier},
            session::SESSION_COOKIE_NAME,
        },
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, VerifiedGoogleClaims},
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;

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
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 3000),
        database_url: "postgres://unused".into(),
        allowed_origins: vec!["http://localhost:4200".into()],
        cookie_secure: false,
        google_client_id: Some("test-client-id.apps.googleusercontent.com".into()),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-cart-{}", Uuid::new_v4())),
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

fn extract_set_cookie_raw(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    for val in headers.get_all(header::SET_COOKIE) {
        if let Ok(s) = val.to_str()
            && s.starts_with(&format!("{name}="))
        {
            return Some(s.to_string());
        }
    }
    None
}

async fn seed_product(pool: &PgPool, sku: &str, modality: &str, price: Decimal) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated, price_regular)
         VALUES ($1, $2, $3, $4, $5::product_modality, 'ACTIVE'::product_status, TRUE, $6)",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .bind(modality)
    .bind(price)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn anonymous_cart_cookie_merges_on_google_login_and_logout_never_exposes_customer_cart(
    pool: PgPool,
) {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.unwrap();

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let staff_id = Uuid::new_v4();
    let prod_id = seed_product(&pool, "HTTP-CART-01", "STANDARD", Decimal::new(4990, 2)).await;
    inv_svc
        .register_initial_entry(prod_id, 10, staff_id, "Inicial", None)
        .await
        .unwrap();

    let app = build_router_with_verifier(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(MockVerifier),
    );

    // 1. Public GET /api/v1/cart returns empty cart without prematurely setting cookie
    let empty_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/cart")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_resp.status(), StatusCode::OK);
    assert_eq!(
        empty_resp
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert!(extract_set_cookie_raw(empty_resp.headers(), CART_COOKIE_NAME).is_none());

    // 2. Anonymous POST /api/v1/cart/items creates cart on demand and sets HttpOnly SameSite=Lax cookie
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
    let raw_set_cookie = extract_set_cookie_raw(add_resp.headers(), CART_COOKIE_NAME).unwrap();
    assert!(raw_set_cookie.contains("HttpOnly"));
    assert!(raw_set_cookie.contains("SameSite=Lax"));
    let cart_cookie = extract_cookie_pair(add_resp.headers(), CART_COOKIE_NAME).unwrap();
    let raw_token = cart_cookie.split_once('=').unwrap().1;

    let added_body = add_resp.into_body().collect().await.unwrap().to_bytes();
    let added_cart: CartResponseDto = serde_json::from_slice(&added_body).unwrap();
    assert_eq!(added_cart.total_units, 2);
    assert_eq!(added_cart.subtotal, "99.80");

    // Verify ONLY the SHA-256 hash is stored in PostgreSQL, NEVER the raw cookie token (COM-02)!
    let stored_hash: Option<String> =
        sqlx::query_scalar("SELECT anonymous_token_hash FROM carts WHERE id = $1")
            .bind(added_cart.cart_id.unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_ne!(stored_hash.as_deref(), Some(raw_token));
    assert_eq!(stored_hash.as_deref().map(str::len), Some(64));

    // 3. Google login with ibaretama_cart cookie links anonymous cart and clears anonymous cookie!
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cart_cookie)
                .body(Body::from(json!({ "id_token": "alice" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let session_cookie = extract_cookie_pair(login_resp.headers(), SESSION_COOKIE_NAME).unwrap();
    let cleared_cart_cookie =
        extract_set_cookie_raw(login_resp.headers(), CART_COOKIE_NAME).unwrap();
    assert!(cleared_cart_cookie.contains("Max-Age=0"));

    let login_body = login_resp.into_body().collect().await.unwrap().to_bytes();
    let me: MeResponse = serde_json::from_slice(&login_body).unwrap();

    // 4. Authenticated GET /api/v1/cart returns the merged customer cart
    let auth_cart_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/cart")
                .header(header::COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(auth_cart_resp.status(), StatusCode::OK);
    let auth_cart: CartResponseDto = serde_json::from_slice(
        &auth_cart_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(auth_cart.total_units, 2);

    // 5. Authenticated mutation without CSRF token is rejected (403)
    let no_csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/cart/items/{prod_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &session_cookie)
                .body(Body::from(json!({ "quantity": 3 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), StatusCode::FORBIDDEN);

    // 6. Price change triggers PriceChanged divergence until explicit POST /accept-divergences!
    sqlx::query("UPDATE products SET price_regular = 55.00 WHERE id = $1")
        .bind(prod_id)
        .execute(&pool)
        .await
        .unwrap();

    let div_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/cart")
                .header(header::COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let div_cart: CartResponseDto =
        serde_json::from_slice(&div_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(div_cart.requires_acceptance);
    assert_eq!(div_cart.subtotal, "110.00");

    let accept_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/cart/accept-divergences")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &session_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header(CSRF_HEADER_NAME, &me.csrf_token)
                .body(Body::from(
                    json!({ "expected_version": div_cart.version }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(accept_resp.status(), StatusCode::OK);
    let accepted: CartResponseDto =
        serde_json::from_slice(&accept_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert!(!accepted.requires_acceptance);
    assert!(accepted.divergences.is_empty());

    // 7. Logout revokes session and neither anonymous cookie nor empty request exposes customer cart!
    let logout_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/logout")
                .header(header::COOKIE, &session_cookie)
                .header(header::ORIGIN, "http://localhost:4200")
                .header(CSRF_HEADER_NAME, &me.csrf_token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::NO_CONTENT);

    let after_logout_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/cart")
                .header(header::COOKIE, &cart_cookie) // old anonymous token must NOT match linked cart!
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let after_logout: CartResponseDto = serde_json::from_slice(
        &after_logout_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert!(after_logout.cart_id.is_none());
    assert_eq!(after_logout.total_units, 0);
}
