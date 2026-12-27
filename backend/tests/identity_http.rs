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
            http::{AddressDto, MeResponse, SharedTokenVerifier},
        },
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, Role, VerifiedGoogleClaims},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;

#[derive(Clone)]
struct MapTokenVerifier;

impl IdentityTokenVerifier for MapTokenVerifier {
    async fn verify_id_token(
        &self,
        raw_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        // Test convention: "sub:<subject>:<name>" is valid; anything else fails.
        let parts: Vec<&str> = raw_token.split(':').collect();
        if parts.len() == 3 && parts[0] == "sub" {
            Ok(VerifiedGoogleClaims {
                identity: ExternalIdentity::new("https://accounts.google.com", parts[1])?,
                email: Some(format!("{}@example.com", parts[1])),
                email_verified: true,
                full_name: parts[2].to_string(),
            })
        } else {
            Err(IdentityError::InvalidCredentials(
                "invalid test token".into(),
            ))
        }
    }
}

async fn setup_app(pool: &PgPool) -> Router {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.expect("session table migrate");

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
        SharedTokenVerifier::new(MapTokenVerifier),
    )
}

async fn login(app: &Router, token: &str, ip: &str) -> (String, MeResponse) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", ip)
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": token })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .expect("login must set cookie")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let me: MeResponse = serde_json::from_slice(&body).expect("valid MeResponse");
    (cookie, me)
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn end_to_end_auth_addresses_ownership_and_logout(pool: PgPool) {
    let app = setup_app(&pool).await;

    // Public auth config returns client ID
    let cfg_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cfg_res.status(), StatusCode::OK);

    // Unauthenticated /me returns 401
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Login Customer A and Customer B
    let (cookie_a, me_a) = login(&app, "sub:cust-a:Cliente A", "10.0.0.1").await;
    let (cookie_b, me_b) = login(&app, "sub:cust-b:Cliente B", "10.0.0.2").await;
    assert_eq!(me_a.user.role, Role::Customer);

    // Customer A creates address with valid CSRF
    let create_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/me/addresses")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie_a)
                .header(CSRF_HEADER_NAME, &me_a.csrf_token)
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "recipient_name": "Cliente A",
                        "postal_code": "30140-071",
                        "street": "Rua das Suculentas",
                        "number": "42",
                        "neighborhood": "Centro",
                        "city": "Belo Horizonte",
                        "state": "mg",
                        "is_default": true
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_res.status(), StatusCode::CREATED);
    let addr_bytes = create_res.into_body().collect().await.unwrap().to_bytes();
    let created_addr: AddressDto = serde_json::from_slice(&addr_bytes).unwrap();
    assert_eq!(created_addr.postal_code, "30140071");
    assert_eq!(created_addr.state, "MG");

    // Customer B cannot delete Customer A's address (IDOR protection)
    let idor_delete = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/v1/me/addresses/{}", created_addr.id))
                .header(header::COOKIE, &cookie_b)
                .header(CSRF_HEADER_NAME, &me_b.csrf_token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(idor_delete.status(), StatusCode::NOT_FOUND);

    // Customer A logs out -> subsequent /me returns 401
    let logout_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header(header::COOKIE, &cookie_a)
                .header(CSRF_HEADER_NAME, &me_a.csrf_token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_res.status(), StatusCode::NO_CONTENT);

    let after_logout = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/me")
                .header(header::COOKIE, &cookie_a)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn rbac_restricts_admin_users_to_admin_only_and_revokes_target_session(pool: PgPool) {
    let app = setup_app(&pool).await;

    let (cookie_admin, me_admin) = login(&app, "sub:adm-1:Admin", "10.0.1.1").await;
    let (cookie_mgr, me_mgr) = login(&app, "sub:mgr-1:Gestora", "10.0.1.2").await;
    let (cookie_cust, me_cust) = login(&app, "sub:cus-1:Compradora", "10.0.1.3").await;

    sqlx::query("UPDATE users SET role = 'ADMIN'::user_role WHERE id = $1")
        .bind(me_admin.user.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET role = 'MANAGER'::user_role WHERE id = $1")
        .bind(me_mgr.user.id)
        .execute(&pool)
        .await
        .unwrap();

    // Anonymous -> 401
    let anon = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/users")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);

    // CUSTOMER and MANAGER -> 403 Forbidden (ADR-006)
    for cookie in [&cookie_cust, &cookie_mgr] {
        let forbidden = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/admin/users")
                    .header(header::COOKIE, cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    }

    // ADMIN lists users -> 200 OK
    let list_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/users")
                .header(header::COOKIE, &cookie_admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let users: Vec<Value> =
        serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(users.len(), 3);

    // Filter STAFF (ADMIN + MANAGER) excludes CUSTOMER
    let staff_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/users?role=STAFF")
                .header(header::COOKIE, &cookie_admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(staff_res.status(), StatusCode::OK);
    let staff_users: Vec<Value> =
        serde_json::from_slice(&staff_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(staff_users.len(), 2);
    assert!(staff_users.iter().all(|u| u["role"] != "CUSTOMER"));

    // Filter CUSTOMER + search by email/name
    let cust_search_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/users?role=CUSTOMER&q=compradora")
                .header(header::COOKIE, &cookie_admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cust_search_res.status(), StatusCode::OK);
    let cust_search_users: Vec<Value> = serde_json::from_slice(
        &cust_search_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(cust_search_users.len(), 1);
    assert_eq!(cust_search_users[0]["role"], "CUSTOMER");

    // Invalid role filter -> 400 Bad Request
    let bad_filter = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/admin/users?role=SUPERUSER")
                .header(header::COOKIE, &cookie_admin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_filter.status(), StatusCode::BAD_REQUEST);

    // ADMIN promotes CUSTOMER -> MANAGER; customer's existing session is immediately revoked
    let promote_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/v1/admin/users/{}/role", me_cust.user.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie_admin)
                .header(CSRF_HEADER_NAME, &me_admin.csrf_token)
                .body(Body::from(
                    serde_json::to_vec(&json!({ "role": "MANAGER" })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(promote_res.status(), StatusCode::OK);

    let revoked_me = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/me")
                .header(header::COOKIE, &cookie_cust)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked_me.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn login_rate_limit_returns_429_with_retry_after(pool: PgPool) {
    let app = setup_app(&pool).await;

    for _ in 0..10 {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/google")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", "203.0.113.5")
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "id_token": "invalid" })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    let throttled = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/google")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "203.0.113.5")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "id_token": "invalid" })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(throttled.headers().contains_key(header::RETRY_AFTER));
}
