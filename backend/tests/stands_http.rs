use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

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
use image::{DynamicImage, ImageFormat, RgbImage};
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

async fn setup_app(pool: &PgPool) -> (Router, PathBuf) {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.unwrap();

    let storage_dir =
        std::env::temp_dir().join(format!("ibaretama-stands-http-test-{}", Uuid::new_v4()));
    let config = AppConfig {
        app_env: AppEnv::Test,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        database_url: "postgres://unused@localhost:5432/unused".to_string(),
        cookie_secure: true,
        google_client_id: Some("test-gis-client.apps.googleusercontent.com".to_string()),
        allowed_origins: vec!["http://localhost:4200".to_string()],
        image_storage_path: storage_dir.clone(),
        public_base_url: "http://localhost:4200".to_string(),
    };

    let router = build_router_with_verifier(
        pool.clone(),
        &config,
        SharedTokenVerifier::new(TestVerifier),
    );
    (router, storage_dir)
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
                    serde_json::to_vec(&json!({ "id_token": "adm-stands" })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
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

fn make_png() -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(320, 240, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 60])
    }));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).unwrap();
    buf.into_inner()
}

fn build_file_multipart(boundary: &str, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cover.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

async fn req_json(
    app: &Router,
    method: &str,
    uri: &str,
    auth: Option<(&str, &str)>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some((cookie, csrf)) = auth {
        builder = builder
            .header(header::COOKIE, cookie)
            .header(CSRF_HEADER_NAME, csrf);
    }
    let body = match payload {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        }
        None => Body::empty(),
    };
    let res = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let st = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let val = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (st, val)
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn stands_rest_enforces_visibility_manual_order_oos_display_and_lifecycle_urls(pool: PgPool) {
    let (app, storage_dir) = setup_app(&pool).await;
    let (cookie, me) = login_admin(&app, &pool).await;
    let auth = Some((cookie.as_str(), me.csrf_token.as_str()));

    // Taxonomy
    let (_, fam) = req_json(
        &app,
        "POST",
        "/api/v1/admin/taxonomy/families",
        auth,
        Some(json!({ "name": "Crassulaceae" })),
    )
    .await;
    let fam_id = fam["id"].as_str().unwrap();
    let (_, genus) = req_json(
        &app,
        "POST",
        "/api/v1/admin/taxonomy/genera",
        auth,
        Some(json!({ "family_id": fam_id, "name": "Echeveria" })),
    )
    .await;
    let gen_id = genus["id"].as_str().unwrap();

    // Product 1: ACTIVE with 1 unit (UNIQUE) and secret cost_price
    let (_, p1) = req_json(
        &app,
        "POST",
        "/api/v1/admin/products",
        auth,
        Some(json!({
            "sku": "STD-P1",
            "slug": "planta-disponivel",
            "commercial_name": "Planta Disponivel",
            "description": "Unica disponivel",
            "modality": "UNIQUE",
            "family_id": fam_id,
            "genus_id": gen_id,
            "cultivar": "Disp",
            "price_regular": "79.90",
            "cost_price": "22.00",
            "weight_grams": 150,
            "length_cm": "12",
            "width_cm": "12",
            "height_cm": "10"
        })),
    )
    .await;
    let p1_id = Uuid::parse_str(p1["id"].as_str().unwrap()).unwrap();
    sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, width_px, height_px)
         VALUES ($1, $2, $3, 0, TRUE, 'REAL'::image_representation_kind, 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(p1_id)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();
    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/products/{p1_id}/activate"),
        auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Product 2: ACTIVE with 0 units (OUT_OF_STOCK) -> still visible in PUBLISHED stand!
    let (_, p2) = req_json(
        &app,
        "POST",
        "/api/v1/admin/products",
        auth,
        Some(json!({
            "sku": "STD-P2",
            "slug": "planta-esgotada-stand",
            "commercial_name": "Planta Esgotada",
            "description": "Sem saldo no momento",
            "modality": "STANDARD",
            "family_id": fam_id,
            "genus_id": gen_id,
            "cultivar": "Esgot",
            "price_regular": "34.50",
            "cost_price": "10.00",
            "weight_grams": 120,
            "length_cm": "10",
            "width_cm": "10",
            "height_cm": "8"
        })),
    )
    .await;
    let p2_id = Uuid::parse_str(p2["id"].as_str().unwrap()).unwrap();
    sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, width_px, height_px)
         VALUES ($1, $2, $3, 0, TRUE, 'REPRESENTATIVE'::image_representation_kind, 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(p2_id)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();
    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/products/{p2_id}/activate"),
        auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Create DRAFT stand
    let (st, stand) = req_json(
        &app,
        "POST",
        "/api/v1/admin/stands",
        auth,
        Some(json!({
            "title": "Stand Video Domingo",
            "description": "Suculentas selecionadas",
            "slug": "stand-video-domingo",
            "youtube_url": "https://youtu.be/domingo01"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let stand_id = stand["id"].as_str().unwrap();

    // DRAFT stand is NOT listed publicly and returns 404 by slug
    let (st, pub_list) = req_json(&app, "GET", "/api/v1/stands", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(pub_list.as_array().unwrap().is_empty());
    let (st, _) = req_json(
        &app,
        "GET",
        "/api/v1/stands/stand-video-domingo",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Upload stand cover via multipart
    let boundary = "----CoverBoundary";
    let cover_body = build_file_multipart(boundary, &make_png());
    let cover_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/admin/stands/{stand_id}/cover"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::COOKIE, &cookie)
                .header(CSRF_HEADER_NAME, &me.csrf_token)
                .body(Body::from(cover_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cover_res.status(), StatusCode::OK);
    let covered: Value =
        serde_json::from_slice(&cover_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let cover_url_800 = covered["cover_url_800"].as_str().unwrap();

    // Verify cover image is publicly served
    let media_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(cover_url_800)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(media_res.status(), StatusCode::OK);

    // Associate items in explicit manual order: [p2 (OOS), p1 (UNIQUE)]
    let (st, _) = req_json(
        &app,
        "PUT",
        &format!("/api/v1/admin/stands/{stand_id}/items"),
        auth,
        Some(json!({ "product_ids": [p2_id, p1_id] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Publish blocked while both products have 0 stock
    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/publish"),
        auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Register INITIAL_ENTRY of 1 unit on p1 -> Publish succeeds!
    let (st, _) = req_json(
        &app,
        "POST",
        "/api/v1/admin/inventory/initial-entry",
        auth,
        Some(json!({ "product_id": p1_id, "quantity": 1, "reason": "Entrada inicial" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/publish"),
        auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Public list now contains 1 PUBLISHED stand; detail preserves manual order [p2, p1] and hides cost_price
    let (st, pub_list) = req_json(&app, "GET", "/api/v1/stands", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(pub_list.as_array().unwrap().len(), 1);

    let (st, detail) = req_json(
        &app,
        "GET",
        "/api/v1/stands/stand-video-domingo",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(detail["status"], "PUBLISHED");
    assert_eq!(detail["purchasing_enabled"], true);
    let items = detail["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["slug"], "planta-esgotada-stand");
    assert_eq!(items[0]["availability"], "OUT_OF_STOCK");
    assert_eq!(items[1]["slug"], "planta-disponivel");
    assert_eq!(items[1]["availability"], "UNIQUE_AVAILABLE");
    assert!(items[0].get("cost_price").is_none());
    assert!(items[1].get("cost_price").is_none());

    // Suspend stand -> excluded from /api/v1/stands, URL preserved with purchasing_enabled=false
    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/suspend"),
        auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (_, pub_list) = req_json(&app, "GET", "/api/v1/stands", None, None).await;
    assert!(pub_list.as_array().unwrap().is_empty());

    let (st, susp_detail) = req_json(
        &app,
        "GET",
        "/api/v1/stands/stand-video-domingo",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(susp_detail["status"], "SUSPENDED");
    assert_eq!(susp_detail["purchasing_enabled"], false);
    assert!(susp_detail["status_notice"].as_str().is_some());

    // Close stand -> URL still preserved with CLOSED status & purchasing_enabled=false
    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/close"),
        auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, closed_detail) = req_json(
        &app,
        "GET",
        "/api/v1/stands/stand-video-domingo",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(closed_detail["status"], "CLOSED");
    assert_eq!(closed_detail["purchasing_enabled"], false);
    assert!(closed_detail["status_notice"].as_str().is_some());

    // Duplicate closed stand into a new DRAFT stand
    let (st, dup) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/duplicate"),
        auth,
        Some(json!({ "slug": "stand-video-domingo-2" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(dup["status"], "DRAFT");
    assert_eq!(dup["items"].as_array().unwrap().len(), 2);

    let _ = std::fs::remove_dir_all(&storage_dir);
}
