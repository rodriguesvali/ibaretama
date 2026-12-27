use std::sync::{Arc, Mutex};

use chrono::{Duration, Utc};
use ibaretama::inventory::{
    adapters::outbound::{
        pg_repository::PgInventoryRepository, pg_reservation_repository::PgReservationRepository,
    },
    application::{
        InventoryService,
        reservation_service::{ReservationService, ReserveForOrderCommand},
        reservation_worker::{
            ReconciliationOutcome, ReservationPaymentReconciler, ReservationReconciliationWorker,
        },
    },
    domain::reservation::{RequestedProductLine, ReservationStatus},
};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
struct ScriptedReconciler {
    next_outcome: Arc<Mutex<ReconciliationOutcome>>,
}

impl ScriptedReconciler {
    fn new(initial: ReconciliationOutcome) -> Self {
        Self {
            next_outcome: Arc::new(Mutex::new(initial)),
        }
    }

    fn set(&self, outcome: ReconciliationOutcome) {
        *self.next_outcome.lock().unwrap() = outcome;
    }
}

impl ReservationPaymentReconciler for ScriptedReconciler {
    async fn check_payment_status(
        &self,
        _reservation_id: Uuid,
        _order_id: Uuid,
    ) -> ReconciliationOutcome {
        self.next_outcome.lock().unwrap().clone()
    }
}

async fn seed_user(pool: &PgPool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn seed_order(pool: &PgPool, customer_id: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    let seq: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO orders (id, public_number, customer_id, status, items_subtotal, shipping_amount, total_amount, address_snapshot, shipping_snapshot, terms_version, accepted_at)
         VALUES ($1, $2, $3, 'PENDING_PAYMENT'::order_status, 10.00, 0.00, 10.00, '{}'::jsonb, '{}'::jsonb, 'v1', NOW())",
    )
    .bind(id)
    .bind(format!("IBA-{seq:08}"))
    .bind(customer_id)
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn seed_product(pool: &PgPool, sku: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated)
         VALUES ($1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE)",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn worker_holds_uncertain_reservations_emits_15m_60m_alerts_and_recovers_after_restart(
    pool: PgPool,
) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = ReservationService::new(PgReservationRepository::new(pool.clone()));
    let staff_id = Uuid::new_v4();
    let cust1 = seed_user(&pool).await;
    let cust2 = seed_user(&pool).await;
    let prod = seed_product(&pool, "WRK-STD-1").await;

    inv_svc
        .register_initial_entry(prod, 4, staff_id, "Inicial worker", None)
        .await
        .unwrap();

    let t0 = Utc::now();
    let order1 = seed_order(&pool, cust1).await;
    let r1 = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id: cust1,
            order_id: order1,
            idempotency_key: "wrk-idem-1".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: prod,
                quantity: 2,
            }],
            now: t0,
            request_id: None,
        })
        .await
        .unwrap();

    // 1. At t0 + 31m, reservation is past 30m TTL -> provider unavailable -> stays RECONCILING, stock STILL reserved!
    let reconciler = ScriptedReconciler::new(ReconciliationOutcome::UncertainOrPending {
        reason: "Gateway timeout 504".into(),
        retry_after_seconds: None,
    });
    let worker1 = ReservationReconciliationWorker::new(res_svc.clone(), reconciler.clone());
    let tick1 = worker1.run_tick(t0 + Duration::minutes(31)).await.unwrap();
    assert_eq!(tick1.promoted_to_reconciling, 1);
    assert_eq!(tick1.rescheduled, 1);
    assert_eq!(tick1.expired, 0);
    assert_eq!(tick1.alerts_15m, 0);

    // Stock MUST remain reserved!
    assert_eq!(
        inv_svc
            .get_single_balance(prod)
            .await
            .unwrap()
            .unwrap()
            .reserved,
        2
    );

    // 2. Simulate restart: brand-new worker instance picks up persisted RECONCILING at +16m (>15m alert) and +65m (>60m escalation)
    let worker_restarted =
        ReservationReconciliationWorker::new(res_svc.clone(), reconciler.clone());
    let tick_15m = worker_restarted
        .run_tick(t0 + Duration::minutes(47))
        .await
        .unwrap();
    assert_eq!(tick_15m.rescheduled, 1);
    assert_eq!(tick_15m.alerts_15m, 1);
    assert_eq!(tick_15m.escalations_60m, 0);

    let tick_60m = worker_restarted
        .run_tick(t0 + Duration::minutes(95))
        .await
        .unwrap();
    assert_eq!(tick_60m.rescheduled, 1);
    assert_eq!(tick_60m.alerts_15m, 0); // already emitted once
    assert_eq!(tick_60m.escalations_60m, 1);

    // 3. Provider now confirms no payment possible -> worker transitions to EXPIRED and releases 2 units!
    reconciler.set(ReconciliationOutcome::ConfirmedNoPaymentPossible {
        reason: "Sessao de pagamento expirada sem tentativa aprovada".into(),
    });
    let tick_expire = worker_restarted
        .run_tick(t0 + Duration::minutes(130))
        .await
        .unwrap();
    assert_eq!(tick_expire.expired, 1);

    let r1_final = res_svc.find_by_id(r1.id).await.unwrap().unwrap();
    assert_eq!(r1_final.status, ReservationStatus::Expired);
    assert_eq!(
        inv_svc
            .get_single_balance(prod)
            .await
            .unwrap()
            .unwrap()
            .available(),
        4
    );

    // 4. Second reservation approved during RECONCILING -> worker consumes once (CONSUMED -> sold=1)
    let order2 = seed_order(&pool, cust2).await;
    let r2 = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id: cust2,
            order_id: order2,
            idempotency_key: "wrk-idem-2".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: prod,
                quantity: 1,
            }],
            now: t0,
            request_id: None,
        })
        .await
        .unwrap();

    reconciler.set(ReconciliationOutcome::PaymentApproved {
        reason: "Pagamento PIX confirmado na conciliacao".into(),
    });
    let tick_consume = worker_restarted
        .run_tick(t0 + Duration::minutes(35))
        .await
        .unwrap();
    assert_eq!(tick_consume.promoted_to_reconciling, 1);
    assert_eq!(tick_consume.consumed, 1);

    let r2_final = res_svc.find_by_id(r2.id).await.unwrap().unwrap();
    assert_eq!(r2_final.status, ReservationStatus::Consumed);
    let bal = inv_svc.get_single_balance(prod).await.unwrap().unwrap();
    assert_eq!(
        (bal.physical, bal.reserved, bal.sold, bal.available()),
        (4, 0, 1, 3)
    );
}
