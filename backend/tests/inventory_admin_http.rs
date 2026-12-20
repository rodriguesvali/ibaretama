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
        image_storage_path: std::env::temp_dir().join("ibaretama-inv-http-test"),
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
async fn admin_inventory_http_enforces_rbac_movements_transfers_incidents_and_admin_only_settings(
    pool: PgPool,
) {
    let app = setup_app(&pool).await;
    let (adm_cookie, adm_me) = login_with_role(&app, &pool, "adm-inv", "ADMIN").await;
    let (mgr_cookie, mgr_me) = login_with_role(&app, &pool, "mgr-inv", "MANAGER").await;
    let (cus_cookie, cus_me) = login_with_role(&app, &pool, "cus-inv", "CUSTOMER").await;

    let adm = Some((adm_cookie.as_str(), adm_me.csrf_token.as_str()));
    let mgr = Some((mgr_cookie.as_str(), mgr_me.csrf_token.as_str()));
    let cus = Some((cus_cookie.as_str(), cus_me.csrf_token.as_str()));

    // 1. Anonymous gets 401, CUSTOMER gets 403
    let (st, _) = req_json(&app, "GET", "/api/v1/admin/inventory/balances", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = req_json(&app, "GET", "/api/v1/admin/inventory/balances", cus, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Seed two STANDARD SKUs
    let sku1 = Uuid::new_v4();
    let sku2 = Uuid::new_v4();
    for (id, code) in [(sku1, "HTTP-STD-1"), (sku2, "HTTP-STD-2")] {
        sqlx::query(
            "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated)
             VALUES ($1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE)",
        )
        .bind(id)
        .bind(code)
        .bind(code.to_ascii_lowercase())
        .bind(format!("Planta {code}"))
        .execute(&pool)
        .await
        .unwrap();
    }

    // 2. MANAGER registers initial entry, restock, quarantine + resolution, and SKU transfer
    let (st, _) = req_json(
        &app,
        "POST",
        "/api/v1/admin/inventory/initial-entry",
        mgr,
        Some(json!({ "product_id": sku1, "quantity": 5, "reason": "Inicial" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, restock) = req_json(
        &app,
        "POST",
        "/api/v1/admin/inventory/movements",
        mgr,
        Some(json!({
            "product_id": sku1,
            "movement_type": "RESTOCK",
            "quantity": 3,
            "reason": "Reposicao semanal"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(restock["available_qty"], 8);

    let (st, q_out) = req_json(
        &app,
        "POST",
        "/api/v1/admin/inventory/movements",
        mgr,
        Some(json!({
            "product_id": sku1,
            "movement_type": "QUARANTINE_OUT",
            "quantity": 2,
            "reason": "Isolamento preventivo"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let incident_id = q_out["incident_id"].as_str().unwrap();

    let (st, resolved) = req_json(
        &app,
        "POST",
        &format!("/api/v1/admin/inventory/incidents/{incident_id}/quarantine-resolve"),
        mgr,
        Some(json!({
            "quantity": 2,
            "action": "RETURN_TO_STOCK",
            "note": "Aptas novamente"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(resolved["incident"]["status"], "RESOLVED");
    assert_eq!(resolved["movement"]["available_qty"], 8);

    let (st, trf) = req_json(
        &app,
        "POST",
        "/api/v1/admin/inventory/transfers",
        mgr,
        Some(json!({
            "source_product_id": sku1,
            "target_product_id": sku2,
            "quantity": 3,
            "reason": "Reclassificacao de lote"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(trf["source_balances"]["physical"], 5);
    assert_eq!(trf["target_balances"]["physical"], 3);

    // 3. Balances & movement history endpoints return full auditability
    let (st, balances) = req_json(&app, "GET", "/api/v1/admin/inventory/balances", mgr, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(balances.as_array().unwrap().len(), 2);

    let (st, history) = req_json(&app, "GET", "/api/v1/admin/inventory/movements", mgr, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(history["total"], 6); // init + restock + q_out + q_in + trf_out + trf_in

    // 4. Settings: MANAGER can read (200) but CANNOT update (403); ADMIN updates (200)
    let (st, cfg) = req_json(&app, "GET", "/api/v1/admin/inventory/settings", mgr, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cfg["reservation_ttl_minutes"], 30);

    let (st, _) = req_json(
        &app,
        "PATCH",
        "/api/v1/admin/inventory/settings",
        mgr,
        Some(json!({ "reservation_ttl_minutes": 45 })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, updated_cfg) = req_json(
        &app,
        "PATCH",
        "/api/v1/admin/inventory/settings",
        adm,
        Some(json!({ "reservation_ttl_minutes": 45 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(updated_cfg["reservation_ttl_minutes"], 45);
}
