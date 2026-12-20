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
        std::env::temp_dir().join(format!("ibaretama-img-http-test-{}", Uuid::new_v4()));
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

async fn login_manager(app: &Router, pool: &PgPool) -> (String, MeResponse) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": "mgr-img" })).unwrap(),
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

    sqlx::query("UPDATE users SET role = 'MANAGER'::user_role WHERE id = $1")
        .bind(me.user.id)
        .execute(pool)
        .await
        .unwrap();

    (cookie, me)
}

fn make_png(width: u32, height: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 80])
    }));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).unwrap();
    buf.into_inner()
}

fn build_multipart(
    boundary: &str,
    representation_kind: &str,
    alt_text: &str,
    is_primary: bool,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    let push_text = |buf: &mut Vec<u8>, name: &str, val: &str| {
        buf.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{val}\r\n"
            )
            .as_bytes(),
        );
    };
    push_text(&mut body, "representation_kind", representation_kind);
    push_text(&mut body, "alt_text", alt_text);
    push_text(
        &mut body,
        "is_primary",
        if is_primary { "true" } else { "false" },
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn product_gallery_enforces_limits_real_unique_active_guard_and_safe_media_serving(
    pool: PgPool,
) {
    let (app, storage_dir) = setup_app(&pool).await;
    let (mgr_cookie, mgr_me) = login_manager(&app, &pool).await;

    // Seed taxonomy & create UNIQUE product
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
    let gen_id = genus["id"].as_str().unwrap();

    let prod_res = app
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
                        "sku": "IMG-UNQ-1",
                        "slug": "echeveria-img-unica",
                        "commercial_name": "Echeveria Foto Real",
                        "description": "Exemplar real",
                        "modality": "UNIQUE",
                        "family_id": fam_id,
                        "genus_id": gen_id,
                        "cultivar": "FotoReal",
                        "price_regular": "95.00",
                        "weight_grams": 150,
                        "length_cm": "12",
                        "width_cm": "12",
                        "height_cm": "10"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prod_res.status(), StatusCode::CREATED);
    let prod: Value =
        serde_json::from_slice(&prod_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let prod_id = prod["id"].as_str().unwrap();

    let png_bytes = make_png(400, 400);
    let boundary = "----IbaretamaBoundary";

    // 1. UNIQUE rejects REPRESENTATIVE image (DOM-03) and cleans up orphan files
    let bad_body = build_multipart(boundary, "REPRESENTATIVE", "Foto errada", true, &png_bytes);
    let res = app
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
                .body(Body::from(bad_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let disk_entries = std::fs::read_dir(&storage_dir)
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(
        disk_entries, 0,
        "rejected upload must not leave orphan files"
    );

    // 2. Upload 6 REAL photos -> all succeed; 7th fails with 409 Conflict
    let mut image_ids: Vec<String> = Vec::new();
    let mut first_storage_key = String::new();
    for i in 0..6 {
        let body = build_multipart(boundary, "REAL", &format!("Angulo {i}"), false, &png_bytes);
        let res = app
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
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let dto: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        if i == 0 {
            assert_eq!(dto["is_primary"], true);
            first_storage_key = dto["storage_key"].as_str().unwrap().to_string();
        }
        image_ids.push(dto["id"].as_str().unwrap().to_string());
    }

    let seventh = build_multipart(boundary, "REAL", "Setima", false, &png_bytes);
    let res7 = app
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
                .body(Body::from(seventh))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res7.status(), StatusCode::CONFLICT);
    assert_eq!(std::fs::read_dir(&storage_dir).unwrap().count(), 6);

    // 3. Reorder & switch primary image
    let mut reversed = image_ids.clone();
    reversed.reverse();
    let new_primary = reversed[0].clone();
    let reorder_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/v1/admin/products/{prod_id}/images/order"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "image_ids": reversed,
                        "primary_image_id": new_primary
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reorder_res.status(), StatusCode::OK);
    let reordered: Value =
        serde_json::from_slice(&reorder_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(reordered[0]["id"], new_primary);
    assert_eq!(reordered[0]["is_primary"], true);

    // 4. Serve /media/images/{key}/800.webp publicly + block path traversal
    let media_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/media/images/{first_storage_key}/800.webp"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(media_res.status(), StatusCode::OK);
    assert_eq!(
        media_res.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/webp"
    );
    assert!(
        media_res
            .headers()
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("public")
    );
    let media_bytes = media_res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&media_bytes[..4], b"RIFF");
    assert_eq!(&media_bytes[8..12], b"WEBP");

    for bad_uri in [
        "/media/images/..%2F..%2Fetc/800.webp",
        "/media/images/not-a-uuid/800.webp",
        &format!("/media/images/{first_storage_key}/original.png"),
        &format!("/media/images/{first_storage_key}/999.webp"),
    ] {
        let bad_res = app
            .clone()
            .oneshot(Request::builder().uri(bad_uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            bad_res.status(),
            StatusCode::NOT_FOUND,
            "must reject {bad_uri}"
        );
    }

    // 5. Activate product, delete 5 images, and confirm deleting the last photo is BLOCKED (409)
    let act_res = app
        .clone()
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

    for img_id in &image_ids[1..] {
        let del_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/v1/admin/products/{prod_id}/images/{img_id}"))
                    .header(header::COOKIE, &mgr_cookie)
                    .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_res.status(), StatusCode::NO_CONTENT);
    }

    let last_img = &image_ids[0];
    let last_del = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!(
                    "/api/v1/admin/products/{prod_id}/images/{last_img}"
                ))
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(last_del.status(), StatusCode::CONFLICT);

    // 6. Replace the remaining photo atomically -> old key deleted, new key served
    let replace_body = build_multipart(boundary, "REAL", "Foto substituida", true, &png_bytes);
    let rep_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!(
                    "/api/v1/admin/products/{prod_id}/images/{last_img}"
                ))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::COOKIE, &mgr_cookie)
                .header(CSRF_HEADER_NAME, &mgr_me.csrf_token)
                .body(Body::from(replace_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rep_res.status(), StatusCode::OK);
    let rep_dto: Value =
        serde_json::from_slice(&rep_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let new_key = rep_dto["storage_key"].as_str().unwrap();
    assert_ne!(new_key, first_storage_key);
    assert_eq!(std::fs::read_dir(&storage_dir).unwrap().count(), 1);

    let _ = std::fs::remove_dir_all(&storage_dir);
}
