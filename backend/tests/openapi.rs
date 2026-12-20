use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use ibaretama::{
    build_router,
    config::{AppConfig, AppEnv},
};
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

fn config_for(app_env: AppEnv) -> AppConfig {
    AppConfig {
        app_env,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        database_url: "postgres://unused@localhost:5432/unused".to_string(),
        cookie_secure: !app_env.is_development(),
        google_client_id: Some("dev-client.apps.googleusercontent.com".to_string()),
        allowed_origins: vec!["http://localhost:4200".to_string()],
        image_storage_path: std::env::temp_dir().join("ibaretama-test-images"),
        public_base_url: "http://localhost:4200".to_string(),
    }
}

#[sqlx::test(migrations = false)]
async fn openapi_31_and_swagger_ui_are_served_in_development(pool: PgPool) {
    let app = build_router(pool, &config_for(AppEnv::Development));

    let spec_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api-docs/openapi.json")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(spec_res.status(), StatusCode::OK);
    let body = spec_res
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let doc: Value = serde_json::from_slice(&body).expect("spec must be valid json");

    assert_eq!(doc["openapi"], "3.1.0");
    assert_eq!(doc["info"]["title"], "Ibaretama API");
    assert!(doc["paths"]["/health/live"].is_object());
    assert!(doc["paths"]["/health/ready"].is_object());
    assert!(doc["paths"]["/api/v1/auth/google"].is_object());
    assert!(doc["paths"]["/api/v1/me"].is_object());
    assert!(doc["paths"]["/api/v1/admin/users"].is_object());
    assert!(doc["components"]["schemas"]["ProblemDetails"].is_object());
    assert!(doc["components"]["schemas"]["HealthResponse"].is_object());

    let ui_res = app
        .oneshot(
            Request::builder()
                .uri("/swagger-ui/")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");
    assert_eq!(ui_res.status(), StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn openapi_and_swagger_ui_are_disabled_in_production(pool: PgPool) {
    let app = build_router(pool, &config_for(AppEnv::Production));

    for path in ["/api-docs/openapi.json", "/swagger-ui/"] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .expect("request should build"),
            )
            .await
            .expect("router should respond");

        assert_eq!(
            res.status(),
            StatusCode::NOT_FOUND,
            "{path} must not be exposed in production"
        );
    }
}
