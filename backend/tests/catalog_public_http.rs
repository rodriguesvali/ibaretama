use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use chrono::{Duration, Utc};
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

async fn login_admin(app: &Router, pool: &PgPool) -> (String, MeResponse) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": "pub-adm" })).unwrap(),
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

    sqlx::query("UPDATE users SET role = 'ADMIN'::user_role WHERE id = $1")
        .bind(me.user.id)
        .execute(pool)
        .await
        .unwrap();

    (cookie, me)
}

async fn seed_photo(pool: &PgPool, product_id: Uuid, kind: &str) {
    sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, alt_text, width_px, height_px)
         VALUES ($1, $2, $3, 0, TRUE, $4::image_representation_kind, 'Foto da suculenta', 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(Uuid::new_v4())
    .bind(kind)
    .execute(pool)
    .await
    .unwrap();
}

async fn admin_post(
    app: &Router,
    cookie: &str,
    csrf: &str,
    uri: &str,
    payload: Value,
) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, cookie)
                .header(CSRF_HEADER_NAME, csrf)
                .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn public_get(app: &Router, uri: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn public_catalog_exposes_only_active_products_without_private_fields(pool: PgPool) {
    let app = setup_app(&pool).await;
    let (adm_cookie, adm_me) = login_admin(&app, &pool).await;

    // Seed taxonomy
    let (_, fam) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/taxonomy/families",
        json!({ "name": "Crassulaceae" }),
    )
    .await;
    let fam_id = fam["id"].as_str().unwrap();

    let (_, genus) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/taxonomy/genera",
        json!({ "family_id": fam_id, "name": "Echeveria" }),
    )
    .await;
    let gen_id = genus["id"].as_str().unwrap();

    let (_, sp) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/taxonomy/species",
        json!({ "genus_id": gen_id, "name": "elegans" }),
    )
    .await;
    let sp_id = sp["id"].as_str().unwrap();

    // 1. Active UNIQUE with 1 unit -> UNIQUE_AVAILABLE, active promo
    let now = Utc::now();
    let (st, p_unique) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/products",
        json!({
            "sku": "PUB-UNQ-1",
            "slug": "echeveria-lola-unica",
            "commercial_name": "Echeveria Lola Unica",
            "description": "Exemplar raro variegata",
            "modality": "UNIQUE",
            "family_id": fam_id,
            "genus_id": gen_id,
            "cultivar": "Lola",
            "variegation": "YES",
            "price_regular": "120.00",
            "price_promo": "99.90",
            "promo_starts_at": (now - Duration::hours(1)).to_rfc3339(),
            "promo_ends_at": (now + Duration::hours(2)).to_rfc3339(),
            "cost_price": "35.00",
            "weight_grams": 150,
            "length_cm": "12",
            "width_cm": "12",
            "height_cm": "10"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let unique_id = Uuid::parse_str(p_unique["id"].as_str().unwrap()).unwrap();
    seed_photo(&pool, unique_id, "REAL").await;
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/inventory/initial-entry",
        json!({ "product_id": unique_id, "quantity": 1, "reason": "Entrada inicial" }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        &format!("/api/v1/admin/products/{unique_id}/activate"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 2. Active STANDARD with 2 units -> LOW_STOCK, expired promo (must NOT leak expired promo!)
    let (st, p_low) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/products",
        json!({
            "sku": "PUB-STD-LOW",
            "slug": "echeveria-elegans-pote-9",
            "commercial_name": "Echeveria Elegans Pote 9",
            "description": "Planta padrao",
            "modality": "STANDARD",
            "family_id": fam_id,
            "genus_id": gen_id,
            "species_id": sp_id,
            "price_regular": "29.90",
            "price_promo": "19.90",
            "promo_starts_at": (now - Duration::days(3)).to_rfc3339(),
            "promo_ends_at": (now - Duration::days(1)).to_rfc3339(),
            "cost_price": "8.00",
            "weight_grams": 110,
            "length_cm": "10",
            "width_cm": "10",
            "height_cm": "8"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let low_id = Uuid::parse_str(p_low["id"].as_str().unwrap()).unwrap();
    seed_photo(&pool, low_id, "REPRESENTATIVE").await;
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/inventory/initial-entry",
        json!({ "product_id": low_id, "quantity": 2, "reason": "Entrada inicial" }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        &format!("/api/v1/admin/products/{low_id}/activate"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 3. Active STANDARD with 0 units -> OUT_OF_STOCK
    let (st, p_oos) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/products",
        json!({
            "sku": "PUB-STD-OOS",
            "slug": "echeveria-esgotada",
            "commercial_name": "Echeveria Esgotada",
            "description": "Sem saldo no momento",
            "modality": "STANDARD",
            "family_id": fam_id,
            "genus_id": gen_id,
            "cultivar": "Esgotada",
            "price_regular": "25.00",
            "cost_price": "7.50",
            "weight_grams": 100,
            "length_cm": "10",
            "width_cm": "10",
            "height_cm": "8"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let oos_id = Uuid::parse_str(p_oos["id"].as_str().unwrap()).unwrap();
    seed_photo(&pool, oos_id, "REPRESENTATIVE").await;
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        &format!("/api/v1/admin/products/{oos_id}/activate"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 4. DRAFT product -> MUST NOT appear publicly
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/products",
        json!({
            "sku": "PUB-DRAFT-1",
            "slug": "rascunho-privado",
            "commercial_name": "Rascunho Privado",
            "modality": "STANDARD",
            "cost_price": "50.00"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    // 5. INACTIVE product -> MUST NOT appear publicly
    let (st, p_inact) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/products",
        json!({
            "sku": "PUB-INACT-1",
            "slug": "produto-inativo",
            "commercial_name": "Produto Inativo",
            "description": "Inativado",
            "modality": "STANDARD",
            "family_id": fam_id,
            "genus_id": gen_id,
            "cultivar": "Inativo",
            "price_regular": "40.00",
            "weight_grams": 100,
            "length_cm": "10",
            "width_cm": "10",
            "height_cm": "8"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let inact_id = Uuid::parse_str(p_inact["id"].as_str().unwrap()).unwrap();
    seed_photo(&pool, inact_id, "REPRESENTATIVE").await;
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        &format!("/api/v1/admin/products/{inact_id}/activate"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        &format!("/api/v1/admin/products/{inact_id}/deactivate"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 6. Active KIT composed of 2x p_low -> derived availability = 2 / 2 = 1 -> LOW_STOCK
    let (st, p_kit) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        "/api/v1/admin/products",
        json!({
            "sku": "PUB-KIT-1",
            "slug": "kit-dupla-elegans",
            "commercial_name": "Kit Dupla Elegans",
            "description": "Duas unidades especiais",
            "modality": "KIT",
            "price_regular": "54.90",
            "cost_price": "16.00",
            "weight_grams": 220,
            "length_cm": "15",
            "width_cm": "15",
            "height_cm": "10"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let kit_id = Uuid::parse_str(p_kit["id"].as_str().unwrap()).unwrap();
    seed_photo(&pool, kit_id, "REPRESENTATIVE").await;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/v1/admin/products/{kit_id}/kit-components"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &adm_cookie)
                .header(CSRF_HEADER_NAME, &adm_me.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "components": [{ "component_id": low_id, "quantity": 2 }]
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let (st, _) = admin_post(
        &app,
        &adm_cookie,
        &adm_me.csrf_token,
        &format!("/api/v1/admin/products/{kit_id}/activate"),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // === Public GET /api/v1/products (defaults: page=1, page_size=24) ===
    let (st, list) = public_get(&app, "/api/v1/products").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list["page"], 1);
    assert_eq!(list["page_size"], 24);
    assert_eq!(list["total"], 4); // unique, low, oos, kit (draft & inactive excluded!)

    // Verify zero private fields across every returned item
    for item in list["items"].as_array().unwrap() {
        assert!(
            item.get("cost_price").is_none(),
            "leaked cost_price: {item}"
        );
        assert!(
            item.get("stock_balance").is_none(),
            "leaked stock_balance: {item}"
        );
        assert!(
            item.get("available_qty").is_none(),
            "leaked available_qty: {item}"
        );
        assert!(item.get("status").is_none(), "leaked status: {item}");
        assert!(
            item["shipping_notice"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("raiz nua")
        );
    }

    // === Pagination cap at 100 ===
    let (st, capped) = public_get(&app, "/api/v1/products?page_size=500").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(capped["page_size"], 100);

    // === available_only=true excludes OOS ===
    let (st, avail) = public_get(&app, "/api/v1/products?available_only=true").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(avail["total"], 3); // unique, low, kit

    // === Botanical & modality filters ===
    let (st, filtered) = public_get(
        &app,
        &format!("/api/v1/products?family_id={fam_id}&variegation=YES&modality=UNIQUE"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(filtered["total"], 1);
    assert_eq!(filtered["items"][0]["slug"], "echeveria-lola-unica");

    // === Search q ===
    let (st, searched) = public_get(&app, "/api/v1/products?q=Elegans").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(searched["total"], 2); // Elegans Pote 9 + Kit Dupla Elegans

    // === Public GET /api/v1/products/{slug}: active promo vs expired promo vs KIT ===
    let (st, unique_dto) = public_get(&app, "/api/v1/products/echeveria-lola-unica").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(unique_dto["currency"], "BRL");
    assert_eq!(unique_dto["price_regular"], "120.00");
    assert_eq!(unique_dto["price_promo"], "99.90");
    assert_eq!(unique_dto["effective_price"], "99.90");
    assert_eq!(unique_dto["availability"], "UNIQUE_AVAILABLE");
    assert!(unique_dto.get("cost_price").is_none());

    let (st, low_dto) = public_get(&app, "/api/v1/products/echeveria-elegans-pote-9").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(low_dto["price_regular"], "29.90");
    assert!(low_dto.get("price_promo").is_none()); // expired promo hidden!
    assert_eq!(low_dto["effective_price"], "29.90");
    assert_eq!(low_dto["availability"], "LOW_STOCK");

    let (st, oos_dto) = public_get(&app, "/api/v1/products/echeveria-esgotada").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(oos_dto["availability"], "OUT_OF_STOCK");

    let (st, kit_dto) = public_get(&app, "/api/v1/products/kit-dupla-elegans").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(kit_dto["availability"], "LOW_STOCK");
    assert_eq!(kit_dto["kit_components"].as_array().unwrap().len(), 1);

    // === DRAFT, INACTIVE, and non-existent slugs return 404 ===
    let (st, _) = public_get(&app, "/api/v1/products/rascunho-privado").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = public_get(&app, "/api/v1/products/produto-inativo").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = public_get(&app, "/api/v1/products/slug-inexistente").await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // === Public read-only taxonomy endpoints for storefront filters ===
    let (st, fams) = public_get(&app, "/api/v1/taxonomy/families").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(fams.as_array().unwrap().len(), 1);

    let (st, gens) = public_get(&app, &format!("/api/v1/taxonomy/genera?family_id={fam_id}")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(gens.as_array().unwrap().len(), 1);

    let (st, sps) = public_get(&app, &format!("/api/v1/taxonomy/species?genus_id={gen_id}")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(sps.as_array().unwrap().len(), 1);
}
