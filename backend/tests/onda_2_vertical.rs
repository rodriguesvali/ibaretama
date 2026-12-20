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
        std::env::temp_dir().join(format!("ibaretama-onda2-vertical-{}", Uuid::new_v4()));
    let config = AppConfig {
        app_env: AppEnv::Test,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        database_url: "postgres://unused@localhost:5432/unused".to_string(),
        cookie_secure: true,
        google_client_id: Some("test-gis-client.apps.googleusercontent.com".to_string()),
        allowed_origins: vec!["https://ibaretama.example".to_string()],
        image_storage_path: storage_dir.clone(),
        public_base_url: "https://ibaretama.example".to_string(),
    };

    let router = build_router_with_verifier(
        pool.clone(),
        &config,
        SharedTokenVerifier::new(TestVerifier),
    );
    (router, storage_dir)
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
    sqlx::query("UPDATE users SET role = $1::user_role WHERE id = $2")
        .bind(role)
        .bind(me.user.id)
        .execute(pool)
        .await
        .unwrap();
    (cookie, me)
}

fn make_jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 255) as u8, 140, (y % 255) as u8])
    }));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Jpeg).unwrap();
    buf.into_inner()
}

fn build_multipart(
    boundary: &str,
    fields: &[(&str, &str)],
    filename: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file_bytes);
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

/// Mandatory Onda 2 vertical acceptance test (docs/BACKLOG.md):
/// MANAGER activates a UNIQUE plant with a REAL photo -> stand publication blocked at stock 0 ->
/// MANAGER registers INITIAL_ENTRY of 1 unit -> publishes stand -> public visitor sees photo,
/// decimal BRL price, UNIQUE_AVAILABLE badge, bare-root notice, and Open Graph metadata,
/// while internal cost_price remains strictly ADMIN-only.
#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn onda_2_mandatory_vertical_flow_end_to_end(pool: PgPool) {
    let (app, storage_dir) = setup_app(&pool).await;
    let (mgr_cookie, mgr_me) = login_with_role(&app, &pool, "cida-mgr", "MANAGER").await;
    let (adm_cookie, adm_me) = login_with_role(&app, &pool, "owner-adm", "ADMIN").await;
    let mgr_auth = Some((mgr_cookie.as_str(), mgr_me.csrf_token.as_str()));
    let adm_auth = Some((adm_cookie.as_str(), adm_me.csrf_token.as_str()));

    // 1. MANAGER registers manual botanical taxonomy
    let (st, fam) = req_json(
        &app,
        "POST",
        "/api/v1/admin/taxonomy/families",
        mgr_auth,
        Some(json!({ "name": "Crassulaceae" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let fam_id = fam["id"].as_str().unwrap();

    let (st, genus) = req_json(
        &app,
        "POST",
        "/api/v1/admin/taxonomy/genera",
        mgr_auth,
        Some(json!({ "family_id": fam_id, "name": "Echeveria" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let gen_id = genus["id"].as_str().unwrap();

    // 2. MANAGER creates UNIQUE plant draft (without cost_price)
    let product_base = json!({
        "sku": "UNQ-LAUI-01",
        "slug": "echeveria-laui-matriz-01",
        "commercial_name": "Echeveria Laui Matriz Exemplar Único",
        "description": "Exemplar cultivado em sol pleno, enviado em raiz nua.",
        "modality": "UNIQUE",
        "family_id": fam_id,
        "genus_id": gen_id,
        "cultivar": "Laui Matriz",
        "variegation": "NO",
        "cristation": "NO",
        "price_regular": "189.90",
        "weight_grams": 180,
        "length_cm": "14.00",
        "width_cm": "14.00",
        "height_cm": "11.00"
    });
    let (st, prod) = req_json(
        &app,
        "POST",
        "/api/v1/admin/products",
        mgr_auth,
        Some(product_base.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let prod_id = prod["id"].as_str().unwrap();

    // 3. ADMIN sets private cost_price = "41.25"; ADMIN reads it, MANAGER never sees it nor can edit it
    let mut adm_patch = product_base.clone();
    adm_patch["cost_price"] = json!("41.25");
    let (st, adm_updated) = req_json(
        &app,
        "PATCH",
        &format!("/api/v1/admin/products/{prod_id}"),
        adm_auth,
        Some(adm_patch.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(adm_updated["cost_price"], "41.25");

    let (st, mgr_view) = req_json(
        &app,
        "GET",
        &format!("/api/v1/admin/products/{prod_id}"),
        mgr_auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(mgr_view.get("cost_price").is_none());

    let (st, _) = req_json(
        &app,
        "PATCH",
        &format!("/api/v1/admin/products/{prod_id}"),
        mgr_auth,
        Some(adm_patch),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 4. Activation blocked before uploading REAL photo (DOM-03)
    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/products/{prod_id}/activate"),
        mgr_auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // 5. MANAGER uploads REAL photo via multipart -> WebP variants created
    let boundary = "----Onda2Vertical";
    let photo_body = build_multipart(
        boundary,
        &[
            ("representation_kind", "REAL"),
            ("alt_text", "Foto real da Echeveria Laui Matriz"),
            ("is_primary", "true"),
        ],
        "laui.jpg",
        &make_jpeg(900, 900),
    );
    let photo_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/admin/products/{prod_id}/images"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(photo_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(photo_res.status(), StatusCode::CREATED);
    let photo_dto: Value =
        serde_json::from_slice(&photo_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let photo_url_800 = photo_dto["url_800"].as_str().unwrap().to_string();

    // 6. MANAGER activates UNIQUE product
    let (st, activated) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/products/{prod_id}/activate"),
        mgr_auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(activated["status"], "ACTIVE");

    // 7. MANAGER creates DRAFT stand, uploads cover, adds product -> publish BLOCKED while stock == 0!
    let (st, stand) = req_json(
        &app,
        "POST",
        "/api/v1/admin/stands",
        mgr_auth,
        Some(json!({
            "title": "Stand Especiais da Semana",
            "description": "Exemplares selecionados do vídeo do canal.",
            "slug": "stand-especiais-semana",
            "youtube_url": "https://youtu.be/cida-semana-01"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let stand_id = stand["id"].as_str().unwrap();

    let cover_body = build_multipart(boundary, &[], "capa.jpg", &make_jpeg(1200, 630));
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
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(cover_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cover_res.status(), StatusCode::OK);

    let (st, _) = req_json(
        &app,
        "PUT",
        &format!("/api/v1/admin/stands/{stand_id}/items"),
        mgr_auth,
        Some(json!({ "product_ids": [prod_id] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/publish"),
        mgr_auth,
        None,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "publishing stand must be blocked while unique product has zero stock"
    );

    // 8. MANAGER registers INITIAL_ENTRY of 1 unit -> publishes stand -> SUCCESS!
    let (st, _) = req_json(
        &app,
        "POST",
        "/api/v1/admin/inventory/initial-entry",
        mgr_auth,
        Some(json!({
            "product_id": prod_id,
            "quantity": 1,
            "reason": "Entrada inicial exemplar unico"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, published_stand) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/stands/{stand_id}/publish"),
        mgr_auth,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(published_stand["status"], "PUBLISHED");

    // 9. Public visitor accesses stand API, product API, WebP photo, and Open Graph HTML
    let (st, pub_stand) = req_json(
        &app,
        "GET",
        "/api/v1/stands/stand-especiais-semana",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(pub_stand["purchasing_enabled"], true);
    let item = &pub_stand["items"][0];
    assert_eq!(item["effective_price"], "189.90");
    assert_eq!(item["availability"], "UNIQUE_AVAILABLE");
    assert_eq!(item["images"][0]["representation_kind"], "REAL");
    assert!(
        item["shipping_notice"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("raiz nua")
    );
    assert!(item.get("cost_price").is_none());
    assert!(item.get("available_qty").is_none());

    let (st, pub_prod) = req_json(
        &app,
        "GET",
        "/api/v1/products/echeveria-laui-matriz-01",
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(pub_prod["availability"], "UNIQUE_AVAILABLE");
    assert!(pub_prod.get("cost_price").is_none());

    let img_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&photo_url_800)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(img_res.status(), StatusCode::OK);
    assert_eq!(
        img_res.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/webp"
    );

    let og_stand_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/stands/stand-especiais-semana")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(og_stand_res.status(), StatusCode::OK);
    let og_stand_html = String::from_utf8(
        og_stand_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(og_stand_html.contains("Stand Especiais da Semana"));
    assert!(og_stand_html.contains(r#"property="og:image""#));
    assert!(!og_stand_html.contains("41.25") && !og_stand_html.contains("41,25"));

    let og_prod_res = app
        .oneshot(
            Request::builder()
                .uri("/produtos/echeveria-laui-matriz-01")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(og_prod_res.status(), StatusCode::OK);
    let og_prod_html = String::from_utf8(
        og_prod_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(og_prod_html.contains("R$ 189,90"));
    assert!(og_prod_html.contains("raiz nua"));
    assert!(og_prod_html.contains(&photo_url_800));
    assert!(!og_prod_html.contains("41.25") && !og_prod_html.contains("41,25"));

    let _ = std::fs::remove_dir_all(&storage_dir);
}
