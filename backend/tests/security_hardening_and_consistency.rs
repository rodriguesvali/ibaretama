use std::net::SocketAddr;
use std::time::Instant;

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::{
        MIGRATOR, build_router_with_verifier,
        config::{AppConfig, AppEnv},
    },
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

fn config_with_hsts(cookie_secure: bool) -> AppConfig {
    AppConfig {
        app_env: if cookie_secure {
            AppEnv::Production
        } else {
            AppEnv::Development
        },
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-6a-{}", Uuid::new_v4())),
        public_base_url: ORIGIN.into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec![ORIGIN.into()],
        cookie_secure,
    }
}

async fn login(app: &Router, sub: &str) -> (String, String, Uuid) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ORIGIN, ORIGIN)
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

#[sqlx::test(migrator = "MIGRATOR")]
async fn dat05_security_headers_rate_limits_dat04_consistency_and_dat06_lgpd_export(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();

    // 1. Development router: security headers + GIS CSP present, HSTS absent (TLS not yet active)
    let dev_app = build_router_with_verifier(
        pool.clone(),
        &config_with_hsts(false),
        SharedTokenVerifier::new(StubGoogleVerifier),
    );

    let health_resp = dev_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    assert_eq!(
        health_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        health_resp.headers().get(header::X_FRAME_OPTIONS).unwrap(),
        "DENY"
    );
    let csp = health_resp
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("https://accounts.google.com/gsi/client"));
    assert!(csp.contains("frame-ancestors 'none'"));
    assert!(
        health_resp
            .headers()
            .get(header::STRICT_TRANSPORT_SECURITY)
            .is_none(),
        "HSTS must stay disabled when cookie_secure/TLS is off"
    );

    // 2. Production router: HSTS is strictly enabled
    let prod_app = build_router_with_verifier(
        pool.clone(),
        &config_with_hsts(true),
        SharedTokenVerifier::new(StubGoogleVerifier),
    );
    let prod_health = prod_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        prod_health
            .headers()
            .get(header::STRICT_TRANSPORT_SECURITY)
            .is_some(),
        "HSTS must be enabled when cookie_secure/TLS is active"
    );

    // 3. DAT-04 Daily Consistency Check: ADMIN-only (MANAGER & CUSTOMER get 403)
    let (admin_cookie, _, admin_id) = login(&dev_app, "sub-admin-6a").await;
    let (manager_cookie, _, manager_id) = login(&dev_app, "sub-manager-6a").await;
    let (cust_cookie, _, cust_id) = login(&dev_app, "sub-cust-6a").await;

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

    for (role_name, cookie) in [("MANAGER", &manager_cookie), ("CUSTOMER", &cust_cookie)] {
        let resp = dev_app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/admin/operations/consistency-check")
                    .header(header::COOKIE, cookie.as_str())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{role_name} must receive 403 on consistency-check"
        );
    }

    let admin_check = dev_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/operations/consistency-check")
                .header(header::COOKIE, admin_cookie.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_check.status(), StatusCode::OK);
    let check_json: Value =
        serde_json::from_slice(&admin_check.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(check_json["healthy"], true);
    assert_eq!(check_json["invalid_inventory_balance_count"], 0);
    assert_eq!(check_json["paid_orders_without_applied_payment_count"], 0);

    // 4. DAT-06 LGPD self-export: authenticated owner only, no-store, no secrets/other users
    let unauth_export = dev_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/me/privacy/export")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_export.status(), StatusCode::UNAUTHORIZED);

    let export_resp = dev_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/me/privacy/export")
                .header(header::COOKIE, cust_cookie.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(export_resp.status(), StatusCode::OK);
    assert_eq!(
        export_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    let export_bytes = export_resp.into_body().collect().await.unwrap().to_bytes();
    let export_text = String::from_utf8_lossy(&export_bytes);
    assert!(!export_text.contains("csrf_token"));
    assert!(!export_text.contains("cost_price"));
    let export_json: Value = serde_json::from_slice(&export_bytes).unwrap();
    assert_eq!(export_json["user_id"], cust_id.to_string());
    assert_eq!(
        export_json["profile"]["contact_email"],
        "sub-cust-6a@ibaretama.local"
    );

    // 5. DAT-05 Global Read Rate Limit (60/min/IP) + DAT-07 local p95 latency check
    let mut read_durations_ms = Vec::with_capacity(60);
    for i in 0..60 {
        let start = Instant::now();
        let resp = dev_app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/products")
                    .header("x-forwarded-for", "203.0.113.42")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        read_durations_ms.push(start.elapsed().as_millis());
        assert_eq!(resp.status(), StatusCode::OK, "read #{i} must pass");
    }
    read_durations_ms.sort_unstable();
    let p95_ms = read_durations_ms[(read_durations_ms.len() * 95) / 100];
    assert!(
        p95_ms <= 500,
        "DAT-07 local baseline catalog read p95 ({p95_ms}ms) exceeded 500ms"
    );

    // 61st read from same IP MUST return 429 + Retry-After!
    let limited_resp = dev_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/products")
                .header("x-forwarded-for", "203.0.113.42")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(limited_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited_resp.headers().get(header::RETRY_AFTER).is_some());

    // Health endpoint MUST remain exempt from API rate limiting
    let health_still_ok = dev_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .header("x-forwarded-for", "203.0.113.42")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_still_ok.status(), StatusCode::OK);
}
