use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::build_router_with_verifier,
    config::{AppConfig, AppEnv},
    identity::{
        adapters::inbound::{
            csrf::CSRF_HEADER_NAME,
            http::{MeResponse, SharedTokenVerifier},
        },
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
struct TestVerifier;

impl IdentityTokenVerifier for TestVerifier {
    async fn verify_id_token(
        &self,
        raw_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", raw_token)?,
            email: Some(format!("{raw_token}@example.com")),
            email_verified: true,
            full_name: format!("User {raw_token}"),
        })
    }
}

async fn setup_app(pool: &PgPool) -> Router {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.unwrap();

    let config = AppConfig {
        app_env: AppEnv::Test,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        database_url: "postgres://unused@localhost:5432/unused".to_string(),
        cookie_secure: true,
        google_client_id: Some("test-gis-client.apps.googleusercontent.com".to_string()),
        allowed_origins: vec!["http://localhost:4200".to_string()],
        image_storage_path: std::env::temp_dir().join("ibaretama-test-images"),
        public_base_url: "http://localhost:4200".to_string(),
    };

    build_router_with_verifier(
        pool.clone(),
        &config,
        SharedTokenVerifier::new(TestVerifier),
    )
}

async fn login_with_role(
    app: &Router,
    pool: &PgPool,
    sub: &str,
    role: &str,
) -> (String, MeResponse) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": sub })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let me: MeResponse =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();

    if role != "CUSTOMER" {
        sqlx::query("UPDATE users SET role = $1::user_role WHERE id = $2")
            .bind(role)
            .bind(me.user.id)
            .execute(pool)
            .await
            .unwrap();
    }

    (cookie, me)
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn admin_catalog_enforces_rbac_and_withholds_cost_price_from_manager(pool: PgPool) {
    let app = setup_app(&pool).await;
    let (adm_cookie, adm_me) = login_with_role(&app, &pool, "adm-cat", "ADMIN").await;
    let (mgr_cookie, mgr_me) = login_with_role(&app, &pool, "mgr-cat", "MANAGER").await;
    let (cus_cookie, _) = login_with_role(&app, &pool, "cus-cat", "CUSTOMER").await;

    // 0. Anonymous denied with 401 Unauthorized
    let anon_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/products")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(anon_res.status(), StatusCode::UNAUTHORIZED);

    // 1. CUSTOMER denied on /admin/products
    let cus_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/products")
                .header(header::COOKIE, &cus_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cus_res.status(), StatusCode::FORBIDDEN);

    // 2. MANAGER creates taxonomy (family -> genus -> species)
    let fam_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/taxonomy/families")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({ "name": "Crassulaceae" })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fam_res.status(), StatusCode::OK);
    let fam: Value =
        serde_json::from_slice(&fam_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let fam_id = fam["id"].as_str().unwrap();

    let gen_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/taxonomy/genera")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({ "family_id": fam_id, "name": "Echeveria" }))
                        .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let genus: Value =
        serde_json::from_slice(&gen_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let genus_id = genus["id"].as_str().unwrap();

    // 2b. MANAGER attempting to create product with cost_price gets 403 Forbidden
    let mgr_bad_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/products")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "sku": "MGR-COST-01",
                        "slug": "mgr-cost-01",
                        "commercial_name": "Tentativa Custo Manager",
                        "modality": "STANDARD",
                        "cost_price": "10.00"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mgr_bad_create.status(), StatusCode::FORBIDDEN);

    // 3. ADMIN creates UNIQUE product with cost_price = "18.50"
    let create_payload = json!({
        "sku": "UNQ-LOLA-01",
        "slug": "echeveria-lola-01",
        "commercial_name": "Echeveria Lola Exemplar Unico",
        "description": "Enviada em raiz nua",
        "modality": "UNIQUE",
        "family_id": fam_id,
        "genus_id": genus_id,
        "cultivar": "Lola",
        "price_regular": "89.9",
        "cost_price": "18.50",
        "weight_grams": 160,
        "length_cm": "12",
        "width_cm": "12",
        "height_cm": "10"
    });

    let adm_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/products")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &adm_cookie)
                .header(CSRF_HEADER_NAME, &adm_me.csrf_token)
                .body(Body::from(serde_json::to_vec(&create_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(adm_create.status(), StatusCode::CREATED);
    let adm_prod: Value =
        serde_json::from_slice(&adm_create.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let prod_id = adm_prod["id"].as_str().unwrap();
    assert_eq!(adm_prod["price_regular"], "89.90");
    assert_eq!(adm_prod["cost_price"], "18.50");
    assert!(
        adm_prod["stock_balance"].is_null(),
        "new product before INITIAL_ENTRY must have null stock_balance: {adm_prod}"
    );

    // 4. MANAGER reads the same product -> cost_price MUST BE ABSENT (ADR-006 / LOG-09)
    let mgr_get = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/admin/products/{prod_id}"))
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mgr_get.status(), StatusCode::OK);
    let mgr_prod: Value =
        serde_json::from_slice(&mgr_get.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        mgr_prod.get("cost_price").is_none(),
        "MANAGER must never see cost_price: {mgr_prod}"
    );
    assert!(
        mgr_prod["stock_balance"].is_null(),
        "product before INITIAL_ENTRY must have null stock_balance: {mgr_prod}"
    );

    // 5. MANAGER attempting to PATCH cost_price gets 403 Forbidden
    let mgr_bad_patch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/v1/admin/products/{prod_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(serde_json::to_vec(&create_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mgr_bad_patch.status(), StatusCode::FORBIDDEN);

    // 6. MANAGER registers INITIAL_ENTRY of 1 unit and activates product (after seeding photo)
    sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, width_px, height_px)
         VALUES ($1, $2, $3, 0, TRUE, 'REAL'::image_representation_kind, 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(Uuid::parse_str(prod_id).unwrap())
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    let inv_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/inventory/initial-entry")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "product_id": prod_id,
                        "quantity": 1,
                        "reason": "Entrada inicial exemplar unico"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(inv_res.status(), StatusCode::CREATED);

    let act_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/admin/products/{prod_id}/activate"))
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(act_res.status(), StatusCode::OK);
    let act_json: Value =
        serde_json::from_slice(&act_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(act_json["status"], "ACTIVE");
    assert_eq!(act_json["available_qty"], 1);
    assert_eq!(act_json["stock_balance"]["physical"], 1);
    assert_eq!(act_json["stock_balance"]["reserved"], 0);
    assert_eq!(act_json["stock_balance"]["sold"], 0);
    assert!(act_json.get("cost_price").is_none());
}
