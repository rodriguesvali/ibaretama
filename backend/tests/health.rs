use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    build_router,
    config::{AppConfig, AppEnv},
    shared::problem::{PROBLEM_JSON_CONTENT_TYPE, ProblemDetails},
};
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Test,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        database_url: "postgres://unused@localhost:5432/unused".to_string(),
        cookie_secure: true,
        google_client_id: None,
        allowed_origins: vec!["http://localhost:4200".to_string()],
        image_storage_path: std::env::temp_dir().join("ibaretama-test-images"),
        public_base_url: "http://localhost:4200".to_string(),
    }
}

#[sqlx::test(migrations = false)]
async fn health_live_returns_ok_with_request_id(pool: PgPool) {
    let app = build_router(pool, &test_config());

    let response = app
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().contains_key("x-request-id"));

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("body should be valid json");
    assert_eq!(payload["status"], "ok");
}

#[sqlx::test(migrations = false)]
async fn health_ready_returns_ok_when_postgres_is_available(pool: PgPool) {
    let app = build_router(pool, &test_config());

    let response = app
        .oneshot(
            Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("body should be valid json");
    assert_eq!(payload["status"], "ready");
}

#[sqlx::test(migrations = false)]
async fn health_ready_returns_service_unavailable_when_pool_is_closed(pool: PgPool) {
    pool.close().await;
    let app = build_router(pool, &test_config());

    let response = app
        .oneshot(
            Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("body should be valid json");
    assert_eq!(payload["status"], "unavailable");
}

#[sqlx::test(migrations = false)]
async fn api_v1_unknown_route_returns_problem_json_with_request_id(pool: PgPool) {
    let app = build_router(pool, &test_config());

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/does-not-exist")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some(PROBLEM_JSON_CONTENT_TYPE)
    );
    let header_req_id = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    assert!(header_req_id.is_some());

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let problem: ProblemDetails =
        serde_json::from_slice(&body).expect("response must be valid ProblemDetails");
    assert_eq!(problem.status, 404);
    assert_eq!(problem.code, "NOT_FOUND");
    assert_eq!(problem.request_id, header_req_id);
}
