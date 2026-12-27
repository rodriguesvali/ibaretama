use std::net::SocketAddr;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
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
    orders::{
        adapters::outbound::{
            pg_support_repository::PgSupportRepository,
            smtp_email::{EmailSender, OutboundEmailMessage, SentEmailReceipt, SharedEmailSender},
        },
        application::support_service::SupportService,
        domain::OrderError,
    },
};
use rust_decimal::Decimal;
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

#[derive(Clone)]
struct ToggleEmailSender {
    should_succeed: Arc<AtomicBool>,
}

impl EmailSender for ToggleEmailSender {
    async fn send_email(&self, msg: &OutboundEmailMessage) -> Result<SentEmailReceipt, OrderError> {
        if self.should_succeed.load(Ordering::SeqCst) {
            Ok(SentEmailReceipt {
                provider_message_id: format!("mock-smtp-ok-to-{}", msg.to),
            })
        } else {
            Err(OrderError::Internal(
                "simulated SMTP 421 temporary failure".into(),
            ))
        }
    }
}

fn test_config() -> AppConfig {
    AppConfig {
        app_env: AppEnv::Development,
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        database_url: "postgres://unused".into(),
        image_storage_path: std::env::temp_dir().join(format!("ibaretama-5c-{}", Uuid::new_v4())),
        public_base_url: ORIGIN.into(),
        google_client_id: Some("test-google-client-id".into()),
        allowed_origins: vec![ORIGIN.into()],
        cookie_secure: false,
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

async fn authed_raw(
    app: &Router,
    method: Method,
    uri: &str,
    cookie: &str,
    csrf: &str,
    payload: Option<Value>,
) -> (StatusCode, String) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, ORIGIN)
        .header("x-csrf-token", csrf);
    let body = if let Some(p) = payload {
        b = b.header(header::CONTENT_TYPE, "application/json");
        Body::from(p.to_string())
    } else {
        Body::empty()
    };
    let resp = app.clone().oneshot(b.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).to_string())
}

async fn authed_json(
    app: &Router,
    method: Method,
    uri: &str,
    cookie: &str,
    csrf: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let (status, text) = authed_raw(app, method, uri, cookie, csrf, payload).await;
    let val = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
    (status, val)
}

#[allow(clippy::too_many_arguments)]
async fn seed_order_for_financial(
    pool: &PgPool,
    customer_id: Uuid,
    sku: &str,
    cost_price: Option<Decimal>,
    items_subtotal: Decimal,
    shipping_amount: Decimal,
    actual_label_cost: Option<Decimal>,
    confirmed_refund: Option<Decimal>,
    admin_id: Uuid,
) -> Uuid {
    let prod_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, cost_price, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE,
            $5, $6, 150, 10, 10, 8
         )",
    )
    .bind(prod_id)
    .bind(sku)
    .bind(format!("slug-{}", sku.to_lowercase()))
    .bind(format!("Suculenta {sku}"))
    .bind(items_subtotal)
    .bind(cost_price)
    .execute(pool)
    .await
    .unwrap();

    let order_id = Uuid::new_v4();
    let seq: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
        .fetch_one(pool)
        .await
        .unwrap();
    let public_number = format!("IBA-{seq:08}");
    let total = items_subtotal + shipping_amount;

    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, status, currency,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at, paid_at
         ) VALUES (
            $1, $2, $3, 'PAID'::order_status, 'BRL',
            $4, $5, $6,
            '{}'::jsonb, '{}'::jsonb, 'v1', NOW(), NOW()
         )",
    )
    .bind(order_id)
    .bind(&public_number)
    .bind(customer_id)
    .bind(items_subtotal)
    .bind(shipping_amount)
    .bind(total)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO order_items (
            id, order_id, product_id, sku, product_name, modality, quantity, unit_price, subtotal, unit_cost_snapshot
         ) VALUES ($1, $2, $3, $4, $5, 'STANDARD'::product_modality, 1, $6, $6, $7)",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(prod_id)
    .bind(sku)
    .bind(format!("Suculenta {sku}"))
    .bind(items_subtotal)
    .bind(cost_price)
    .execute(pool)
    .await
    .unwrap();

    let effect_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payment_effects (
            id, order_id, provider_code, provider_payment_id, effect_type,
            currency, amount, provider_status
         ) VALUES ($1, $2, 'MERCADO_PAGO', $3, 'APPLIED_TO_ORDER', 'BRL', $4, 'approved')",
    )
    .bind(effect_id)
    .bind(order_id)
    .bind(format!("mp-fin-{order_id}"))
    .bind(total)
    .execute(pool)
    .await
    .unwrap();

    if let Some(label_cost) = actual_label_cost {
        sqlx::query(
            "INSERT INTO shipments (
                id, order_id, status, provider_code, service_code, service_name, carrier,
                quoted_shipping_amount, actual_label_cost, bare_root_inspected, idempotency_key
             ) VALUES (
                $1, $2, 'LABEL_READY', 'MELHOR_ENVIO', '2', 'SEDEX', 'Correios',
                $3, $4, TRUE, $5
             )",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(shipping_amount)
        .bind(label_cost)
        .bind(format!("ship-fin-{order_id}"))
        .execute(pool)
        .await
        .unwrap();
    }

    if let Some(refund_amt) = confirmed_refund {
        sqlx::query(
            "INSERT INTO refund_requests (
                id, order_id, payment_effect_id, provider_code, provider_payment_id,
                idempotency_key, currency, requested_amount, captured_amount, status,
                reason, requested_by, authorized_by, authorized_at, provider_refund_id,
                provider_status, confirmed_at
             ) VALUES (
                $1, $2, $3, 'MERCADO_PAGO', $4,
                $5, 'BRL', $6, $7, 'CONFIRMED',
                'Estorno parcial teste', $8, $8, NOW(), $9,
                'approved', NOW()
             )",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(effect_id)
        .bind(format!("mp-fin-{order_id}"))
        .bind(format!("ref-fin-{order_id}"))
        .bind(refund_amt)
        .bind(total)
        .bind(admin_id)
        .bind(format!("mp-ref-{order_id}"))
        .execute(pool)
        .await
        .unwrap();
    }

    order_id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn log08_support_outbox_retry_schedule_and_log09_admin_only_financial_and_csv(pool: PgPool) {
    PostgresStore::new(pool.clone()).migrate().await.unwrap();
    let app = build_router_with_verifier(
        pool.clone(),
        &test_config(),
        SharedTokenVerifier::new(StubGoogleVerifier),
    );

    let (admin_cookie, admin_csrf, admin_id) = login(&app, "sub-admin-5c").await;
    let (manager_cookie, manager_csrf, manager_id) = login(&app, "sub-manager-5c").await;
    let (cust_cookie, cust_csrf, customer_id) = login(&app, "sub-customer-5c").await;
    let (other_cookie, other_csrf, _) = login(&app, "sub-other-5c").await;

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

    // Seed two orders:
    // Order A (complete cost): items=100.00, shipping=25.00, captured=125.00, actual_label=22.00, cost=40.00, refund=10.00, fee=5.00 (reconciled)
    //   -> net_revenue = 125 - 10 - 5 = 110.00
    //   -> shipping_difference = 25 - 22 = 3.00
    //   -> operational_margin = 125 - 10 - 5 - 22 - 40 = 48.00
    let order_known_cost = seed_order_for_financial(
        &pool,
        customer_id,
        "FIN-KNOWN",
        Some(Decimal::new(4000, 2)),
        Decimal::new(10000, 2),
        Decimal::new(2500, 2),
        Some(Decimal::new(2200, 2)),
        Some(Decimal::new(1000, 2)),
        admin_id,
    )
    .await;

    // Order B (unknown cost_price = NULL!): items=80.00, shipping=20.00, captured=100.00, actual_label=25.00
    //   -> shipping_difference = 20 - 25 = -5.00
    //   -> known_product_cost = NULL, cost_complete = false, operational_margin = NULL (NEVER assumed zero!)
    let order_unknown_cost = seed_order_for_financial(
        &pool,
        customer_id,
        "FIN-UNKNOWN",
        None,
        Decimal::new(8000, 2),
        Decimal::new(2000, 2),
        Some(Decimal::new(2500, 2)),
        None,
        admin_id,
    )
    .await;

    // =========================================================================
    // 1. LOG-08: Customer ticket, ownership isolation, staff reply + selective email outbox,
    //    5m -> 30m -> 2h -> FAILED_FINAL retry schedule, and audited manual resend
    // =========================================================================
    let (st, ticket_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/me/orders/{order_known_cost}/tickets"),
        &cust_cookie,
        &cust_csrf,
        Some(json!({
            "category": "ADDRESS_CORRECTION",
            "subject": "Ajuste no numero da rua",
            "message": "Preciso corrigir o numero de 100 para 108."
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "customer ticket: {ticket_body}");
    let ticket_id = ticket_body["id"].as_str().unwrap().to_string();
    assert_eq!(ticket_body["status"], "OPEN");

    // Another customer MUST get 404 on customer's order tickets
    let (st, _) = authed_json(
        &app,
        Method::GET,
        &format!("/api/v1/me/orders/{order_known_cost}/tickets"),
        &other_cookie,
        &other_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Public access-help channel works unauthenticated (LOG-08)
    let pub_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/public/support/access-help")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "requester_email": "ajuda@example.com",
                        "subject": "Nao consigo logar no WebView",
                        "message": "Abri pelo YouTube e o botao Google nao apareceu."
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pub_resp.status(), StatusCode::CREATED);

    // Manager replies and enqueues a selective actionable email (ADDRESS_CORRECTION_REQUIRED)
    let (st, reply_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/tickets/{ticket_id}/messages"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "body": "Por favor confirme o CEP e o numero correto em Meus Pedidos.",
            "notify_trigger": "ADDRESS_CORRECTION_REQUIRED"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "staff reply: {reply_body}");
    assert_eq!(reply_body["ticket"]["status"], "IN_PROGRESS");
    let outbox_id = reply_body["enqueued_notification"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Verify resolving ticket without resolution_summary is rejected (400)
    let (st, _) = authed_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/tickets/{ticket_id}/status"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({ "status": "RESOLVED" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Resolve with summary succeeds
    let (st, resolved_body) = authed_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/tickets/{ticket_id}/status"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "status": "RESOLVED",
            "resolution_summary": "Endereco confirmado pelo cliente antes da etiqueta."
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "resolve ticket: {resolved_body}");
    assert_eq!(resolved_body["status"], "RESOLVED");

    // Verify LOG-08 outbox 3 retries (5m -> 30m -> 2h) -> FAILED_FINAL -> audited manual resend -> SENT!
    let toggle = Arc::new(AtomicBool::new(false));
    let worker_support = SupportService::new(
        PgSupportRepository::new(pool.clone()),
        SharedEmailSender::new(ToggleEmailSender {
            should_succeed: toggle.clone(),
        }),
    );

    let t0 = Utc::now() + Duration::seconds(1);
    assert_eq!(
        worker_support.drain_due_outbox(t0, 10).await.unwrap(),
        (0, 1)
    ); // attempt 1 -> +5m
    assert_eq!(
        worker_support
            .drain_due_outbox(t0 + Duration::minutes(4), 10)
            .await
            .unwrap(),
        (0, 0)
    );
    assert_eq!(
        worker_support
            .drain_due_outbox(t0 + Duration::minutes(6), 10)
            .await
            .unwrap(),
        (0, 1)
    ); // attempt 2 -> +30m
    assert_eq!(
        worker_support
            .drain_due_outbox(t0 + Duration::minutes(37), 10)
            .await
            .unwrap(),
        (0, 1)
    ); // attempt 3 -> +2h
    assert_eq!(
        worker_support
            .drain_due_outbox(t0 + Duration::minutes(158), 10)
            .await
            .unwrap(),
        (0, 1)
    ); // attempt 4 -> FAILED_FINAL!

    let (st, failed_list) = authed_json(
        &app,
        Method::GET,
        "/api/v1/admin/notifications/outbox?status=FAILED_FINAL",
        &manager_cookie,
        &manager_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(failed_list["items"].as_array().unwrap().len(), 1);
    assert_eq!(failed_list["items"][0]["id"], outbox_id);

    // Audited manual resend resets notification to PENDING; now SMTP succeeds -> SENT!
    let (st, resent_body) = authed_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/notifications/{outbox_id}/resend"),
        &manager_cookie,
        &manager_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "manual resend: {resent_body}");
    assert_eq!(resent_body["status"], "PENDING");

    toggle.store(true, Ordering::SeqCst);
    assert_eq!(
        worker_support
            .drain_due_outbox(Utc::now() + Duration::seconds(5), 10)
            .await
            .unwrap(),
        (1, 0)
    );

    // =========================================================================
    // 2. LOG-09: Strict ADMIN-only RBAC (MANAGER gets 403 on ALL financial endpoints + CSV!)
    // =========================================================================
    for uri in [
        "/api/v1/admin/financial/orders",
        "/api/v1/admin/financial/summary",
        "/api/v1/admin/financial/export.csv",
    ] {
        let (st, _) =
            authed_raw(&app, Method::GET, uri, &manager_cookie, &manager_csrf, None).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "MANAGER must get 403 on {uri}");
    }

    let (st, _) = authed_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/financial/orders/{order_known_cost}/reconciliation"),
        &manager_cookie,
        &manager_csrf,
        Some(json!({
            "gateway_fee_amount": "5.00",
            "gateway_fee_confirmed": true,
            "settlement_status": "RECONCILED"
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "MANAGER must not reconcile financial entries"
    );

    // ADMIN reconciles Order A with confirmed R$ 5.00 gateway fee and statement reference
    let (st, _) = authed_raw(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/financial/orders/{order_known_cost}/reconciliation"),
        &admin_cookie,
        &admin_csrf,
        Some(json!({
            "gateway_fee_amount": "5.00",
            "gateway_fee_confirmed": true,
            "settlement_status": "RECONCILED",
            "reconciliation_reference": "=EXTRATO-MP-2026-12"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // ADMIN reads per-order financial report & verifies exact margin vs unknown cost
    let (st, fin_orders) = authed_json(
        &app,
        Method::GET,
        "/api/v1/admin/financial/orders",
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "admin financial orders: {fin_orders}");
    let items = fin_orders["items"].as_array().unwrap();
    let known_row = items
        .iter()
        .find(|i| i["order_id"] == order_known_cost.to_string())
        .unwrap();
    assert_eq!(known_row["net_revenue_amount"], "110.00");
    assert_eq!(known_row["shipping_difference_amount"], "3.00");
    assert_eq!(known_row["known_product_cost_amount"], "40.00");
    assert_eq!(known_row["cost_complete"], true);
    assert_eq!(known_row["operational_margin_amount"], "48.00");

    let unknown_row = items
        .iter()
        .find(|i| i["order_id"] == order_unknown_cost.to_string())
        .unwrap();
    assert_eq!(unknown_row["shipping_difference_amount"], "-5.00");
    assert_eq!(unknown_row["cost_complete"], false);
    assert!(unknown_row["known_product_cost_amount"].is_null());
    assert!(unknown_row["operational_margin_amount"].is_null());

    // ADMIN reads period summary & verifies unknown cost is counted separately, NOT zeroed
    let (st, summary) = authed_json(
        &app,
        Method::GET,
        "/api/v1/admin/financial/summary",
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "admin financial summary: {summary}");
    assert_eq!(summary["orders_with_complete_cost_count"], 1);
    assert_eq!(summary["orders_with_unknown_cost_count"], 1);
    assert_eq!(summary["margin_on_complete_cost_orders"], "48.00");
    assert_eq!(summary["reconciled_orders_count"], 1);
    assert_eq!(summary["receivable_orders_count"], 1);

    // ADMIN exports CSV: verify formula-injection neutralization and explicit UNKNOWN cells
    let (st, csv) = authed_raw(
        &app,
        Method::GET,
        "/api/v1/admin/financial/export.csv",
        &admin_cookie,
        &admin_csrf,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(csv.contains("public_number,order_status"));
    assert!(
        csv.contains("'=EXTRATO-MP-2026-12"),
        "CSV formula guard missing: {csv}"
    );
    assert!(
        csv.contains("UNKNOWN,false,UNKNOWN"),
        "missing cost must appear as UNKNOWN in CSV: {csv}"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn financial_summary_and_csv_include_orders_after_the_first_page(pool: PgPool) {
    use ibaretama::payments::adapters::outbound::pg_financial_repository::PgFinancialRepository;

    let actor = Uuid::new_v4();
    sqlx::query("INSERT INTO users(id,role,is_active) VALUES ($1,'ADMIN',TRUE)")
        .bind(actor)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO orders(id, public_number, customer_id, status, currency, items_subtotal,
         shipping_amount, total_amount, address_snapshot, shipping_snapshot, terms_version, accepted_at, paid_at)
         SELECT gen_random_uuid(), 'IBA-' || lpad(nextval('order_public_number_seq')::text, 8, '0'),
         $1, 'PAID'::order_status, 'BRL', 100, 20, 120, '{}'::jsonb, '{}'::jsonb, 'v1', NOW(), NOW()
         FROM generate_series(1, 501)",
    )
    .bind(actor).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO payment_effects(id, order_id, provider_code, provider_payment_id,
         effect_type, currency, amount, provider_status)
         SELECT gen_random_uuid(), id, 'MERCADO_PAGO', id::text, 'APPLIED_TO_ORDER', 'BRL', 120, 'approved'
         FROM orders",
    )
    .execute(&pool).await.unwrap();

    let financial = PgFinancialRepository::new(pool);
    let summary = financial.get_financial_summary(None, None).await.unwrap();
    assert_eq!(summary.orders_count, 501);
    assert_eq!(summary.paid_orders_count, 501);
    assert_eq!(summary.captured_total, "60120.00");
    let csv = financial
        .export_financial_csv(None, None, actor, None)
        .await
        .unwrap();
    assert_eq!(csv.lines().count(), 502);
}
