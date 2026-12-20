use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Request, StatusCode, header},
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use ibaretama::identity::{
    adapters::{
        inbound::{
            csrf::{CSRF_HEADER_NAME, verify_csrf},
            session::{
                SessionPolicy, build_session_layer, establish_session, validate_and_touch_session,
            },
        },
        outbound::pg_repository::PgIdentityRepository,
    },
    application::ports::IdentityRepository,
    domain::{ExternalIdentity, Role, UserId, VerifiedGoogleClaims},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions::Session;
use tower_sessions_sqlx_store::PostgresStore;

#[derive(Clone)]
struct TestState {
    repo: PgIdentityRepository,
    clock: Arc<Mutex<DateTime<Utc>>>,
    policy: SessionPolicy,
    allowed_origins: Vec<String>,
}

impl TestState {
    fn now(&self) -> DateTime<Utc> {
        *self.clock.lock().expect("clock lock")
    }

    fn advance(&self, delta: Duration) {
        let mut guard = self.clock.lock().expect("clock lock");
        *guard += delta;
    }
}

fn build_test_app(store: PostgresStore, state: TestState) -> Router {
    Router::new()
        .route("/login/{user_id}", post(login_as))
        .route("/protected", get(protected_get))
        .route("/mutate", post(protected_mutate))
        .layer(build_session_layer(store, true))
        .with_state(state)
}

async fn login_as(
    State(state): State<TestState>,
    axum::extract::Path(user_id): axum::extract::Path<uuid::Uuid>,
    session: Session,
) -> Json<Value> {
    let user = state
        .repo
        .find_user_by_id(UserId(user_id))
        .await
        .expect("lookup")
        .expect("user exists");
    let csrf = establish_session(&session, &user, state.now())
        .await
        .expect("establish session");
    Json(json!({ "csrf_token": csrf }))
}

async fn protected_get(State(state): State<TestState>, session: Session) -> StatusCode {
    match validate_and_touch_session(&session, &state.repo, state.policy, state.now()).await {
        Ok(_) => StatusCode::OK,
        Err(_) => StatusCode::UNAUTHORIZED,
    }
}

async fn protected_mutate(
    State(state): State<TestState>,
    headers: HeaderMap,
    session: Session,
) -> Result<StatusCode, StatusCode> {
    let auth = validate_and_touch_session(&session, &state.repo, state.policy, state.now())
        .await
        .map_err(|_| StatusCode::UNAUTHORIZED)?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(|_| StatusCode::FORBIDDEN)?;

    Ok(StatusCode::NO_CONTENT)
}

async fn extract_cookie_and_csrf(res: axum::http::Response<Body>) -> (String, String) {
    use http_body_util::BodyExt;

    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .expect("Set-Cookie header")
        .to_str()
        .expect("utf8")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string();

    let body = res.into_body().collect().await.expect("collect").to_bytes();
    let json: Value = serde_json::from_slice(&body).expect("json");
    let csrf = json["csrf_token"].as_str().expect("csrf_token").to_string();

    (cookie, csrf)
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn enforces_tec24_staff_inactivity_and_absolute_limits(pool: PgPool) {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.expect("session table migrate");

    let repo = PgIdentityRepository::new(pool.clone());
    let (user, _, _) = repo
        .find_or_register_by_external_identity(&VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", "staff-1").unwrap(),
            email: Some("mgr@example.com".into()),
            email_verified: true,
            full_name: "Gestora".into(),
        })
        .await
        .expect("seed user");

    sqlx::query("UPDATE users SET role = 'MANAGER'::user_role WHERE id = $1")
        .bind(user.id.into_inner())
        .execute(&pool)
        .await
        .expect("promote manager");

    let state = TestState {
        repo,
        clock: Arc::new(Mutex::new(Utc::now())),
        policy: SessionPolicy::default(),
        allowed_origins: vec!["http://localhost:4200".into()],
    };
    let app = build_test_app(store, state.clone());

    let login_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/login/{}", user.id.into_inner()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (cookie, _) = extract_cookie_and_csrf(login_res).await;

    // Keep touching session every 20m (< 30m inactivity) until 12h+1m absolute cap is exceeded
    for _ in 0..35 {
        state.advance(Duration::minutes(20));
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/protected")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    // 36 * 20m = 12h00m; add 21m -> 12h21m > 12h absolute cap for MANAGER
    state.advance(Duration::minutes(21));
    let expired_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/protected")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(expired_res.status(), StatusCode::UNAUTHORIZED);

    // Also test 30m inactivity timeout on a fresh staff session
    let login_res_2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/login/{}", user.id.into_inner()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (cookie_2, _) = extract_cookie_and_csrf(login_res_2).await;

    state.advance(Duration::minutes(31));
    let idle_res = app
        .oneshot(
            Request::builder()
                .uri("/protected")
                .header(header::COOKIE, &cookie_2)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(idle_res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn role_change_revokes_active_session_and_csrf_guards_mutations(pool: PgPool) {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.expect("session table migrate");

    let repo = PgIdentityRepository::new(pool.clone());
    let (admin, _, _) = repo
        .find_or_register_by_external_identity(&VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", "adm-1").unwrap(),
            email: Some("adm@example.com".into()),
            email_verified: true,
            full_name: "Admin".into(),
        })
        .await
        .unwrap();
    let (customer, _, _) = repo
        .find_or_register_by_external_identity(&VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", "cus-1").unwrap(),
            email: Some("cus@example.com".into()),
            email_verified: true,
            full_name: "Cliente".into(),
        })
        .await
        .unwrap();

    let state = TestState {
        repo: repo.clone(),
        clock: Arc::new(Mutex::new(Utc::now())),
        policy: SessionPolicy::default(),
        allowed_origins: vec!["http://localhost:4200".into()],
    };
    let app = build_test_app(store, state);

    let login_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/login/{}", customer.id.into_inner()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (cookie, csrf) = extract_cookie_and_csrf(login_res).await;

    // 1. Mutation without CSRF token is rejected with 403
    let missing_csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mutate")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_csrf.status(), StatusCode::FORBIDDEN);

    // 2. Mutation with valid CSRF token + allowed Origin succeeds
    let ok_csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mutate")
                .header(header::COOKIE, &cookie)
                .header(CSRF_HEADER_NAME, &csrf)
                .header(header::ORIGIN, "http://localhost:4200")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_csrf.status(), StatusCode::NO_CONTENT);

    // 3. Updating user's role increments session_version -> existing session immediately returns 401
    repo.update_user_role(admin.id, customer.id, Role::Manager, None)
        .await
        .expect("role update");

    let revoked_res = app
        .oneshot(
            Request::builder()
                .uri("/protected")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked_res.status(), StatusCode::UNAUTHORIZED);
}
