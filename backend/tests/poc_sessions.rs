use axum::{
    Json, Router,
    body::Body,
    http::{Request, StatusCode, header},
    routing::{get, post},
};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions::{
    ExpiredDeletion, Expiry, Session, SessionManagerLayer,
    cookie::{SameSite, time::Duration},
};
use tower_sessions_sqlx_store::PostgresStore;

const SESSION_COOKIE_NAME: &str = "ibaretama_sid";
const USER_ID_KEY: &str = "user_id";

fn build_poc_session_router(store: PostgresStore, expiry: Expiry) -> Router {
    let session_layer = SessionManagerLayer::new(store)
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(true)
        .with_expiry(expiry);

    Router::new()
        .route("/poc/login", post(login))
        .route("/poc/me", get(me))
        .route("/poc/rotate", post(rotate))
        .route("/poc/logout", post(logout))
        .layer(session_layer)
}

async fn login(session: Session) -> StatusCode {
    session
        .insert(USER_ID_KEY, "customer-001")
        .await
        .expect("session insert should succeed");
    session
        .cycle_id()
        .await
        .expect("session cycle_id should succeed");
    StatusCode::OK
}

async fn me(session: Session) -> Result<Json<Value>, StatusCode> {
    let user_id: Option<String> = session
        .get(USER_ID_KEY)
        .await
        .expect("session get should succeed");

    match user_id {
        Some(id) => Ok(Json(serde_json::json!({ "user_id": id }))),
        None => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn rotate(session: Session) -> StatusCode {
    session
        .cycle_id()
        .await
        .expect("session rotation should succeed");
    StatusCode::OK
}

async fn logout(session: Session) -> StatusCode {
    session.flush().await.expect("session flush should succeed");
    StatusCode::NO_CONTENT
}

fn extract_session_cookie_pair(response: &axum::http::Response<Body>) -> String {
    let raw = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("response must include Set-Cookie header")
        .to_str()
        .expect("Set-Cookie header should be valid UTF-8");

    raw.split(';')
        .next()
        .expect("cookie pair must precede attributes")
        .to_string()
}

#[sqlx::test(migrations = false)]
async fn postgres_session_persists_across_restart_rotates_and_revokes(pool: PgPool) {
    let store = PostgresStore::new(pool.clone());
    store
        .migrate()
        .await
        .expect("tower-sessions PostgresStore migration should succeed");

    let expiry = Expiry::OnInactivity(Duration::seconds(300));
    let app = build_poc_session_router(store, expiry);

    // 1. Login creates opaque session and verifies security cookie attributes (ADR-007 / ADR-023)
    let login_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/poc/login")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("login request should succeed");

    assert_eq!(login_res.status(), StatusCode::OK);
    let set_cookie = login_res
        .headers()
        .get(header::SET_COOKIE)
        .expect("login must set session cookie")
        .to_str()
        .expect("Set-Cookie should be UTF-8");

    assert!(set_cookie.starts_with("ibaretama_sid="));
    assert!(
        set_cookie.contains("HttpOnly"),
        "missing HttpOnly: {set_cookie}"
    );
    assert!(
        set_cookie.contains("SameSite=Lax"),
        "missing SameSite=Lax: {set_cookie}"
    );
    assert!(
        set_cookie.contains("Secure"),
        "missing Secure: {set_cookie}"
    );

    let initial_cookie = extract_session_cookie_pair(&login_res);

    // 2. Simulate full server restart with a brand new PostgresStore and Router on the same DB
    let restarted_store = PostgresStore::new(pool.clone());
    let restarted_app = build_poc_session_router(restarted_store, expiry);

    let me_res = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/poc/me")
                .header(header::COOKIE, &initial_cookie)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("me request should succeed");

    assert_eq!(me_res.status(), StatusCode::OK);
    let body = me_res
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("valid json");
    assert_eq!(payload["user_id"], "customer-001");

    // 3. Rotate session ID and confirm old ID is invalidated while new ID preserves data
    let rotate_res = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/poc/rotate")
                .header(header::COOKIE, &initial_cookie)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("rotate request should succeed");

    assert_eq!(rotate_res.status(), StatusCode::OK);
    let rotated_cookie = extract_session_cookie_pair(&rotate_res);
    assert_ne!(
        rotated_cookie, initial_cookie,
        "cycle_id must issue a fresh opaque session identifier"
    );

    let old_cookie_res = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/poc/me")
                .header(header::COOKIE, &initial_cookie)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("old cookie check should succeed");
    assert_eq!(old_cookie_res.status(), StatusCode::UNAUTHORIZED);

    let new_cookie_res = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/poc/me")
                .header(header::COOKIE, &rotated_cookie)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("new cookie check should succeed");
    assert_eq!(new_cookie_res.status(), StatusCode::OK);

    // 4. Logout flushes session from PostgreSQL so subsequent access is denied
    let logout_res = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/poc/logout")
                .header(header::COOKIE, &rotated_cookie)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("logout request should succeed");
    assert_eq!(logout_res.status(), StatusCode::NO_CONTENT);

    let after_logout_res = restarted_app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/poc/me")
                .header(header::COOKIE, &rotated_cookie)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("post-logout check should succeed");
    assert_eq!(after_logout_res.status(), StatusCode::UNAUTHORIZED);

    let remaining_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tower_sessions.session")
        .fetch_one(&pool)
        .await
        .expect("session table count should succeed");
    assert_eq!(remaining_rows, 0);
}

#[sqlx::test(migrations = false)]
async fn postgres_session_expired_records_are_cleaned_up(pool: PgPool) {
    let store = PostgresStore::new(pool.clone());
    store
        .migrate()
        .await
        .expect("tower-sessions PostgresStore migration should succeed");

    // Expire immediately (-1s) so the stored record is already past expiry_date.
    let app = build_poc_session_router(store.clone(), Expiry::OnInactivity(Duration::seconds(-1)));

    let login_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/poc/login")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("login should succeed");
    assert_eq!(login_res.status(), StatusCode::OK);

    store
        .delete_expired()
        .await
        .expect("delete_expired should succeed on PostgreSQL 18.7");

    let remaining_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tower_sessions.session")
        .fetch_one(&pool)
        .await
        .expect("session table count should succeed");
    assert_eq!(remaining_rows, 0);
}
