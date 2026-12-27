use chrono::Utc;
use ibaretama::{
    identity::domain::Role,
    inventory::{
        adapters::outbound::{
            pg_repository::PgInventoryRepository,
            pg_reservation_repository::PgReservationRepository,
        },
        application::{
            InventoryService,
            ports::AdminMovementCommand,
            reservation_service::{ReservationActor, ReservationService, ReserveForOrderCommand},
        },
        domain::{
            InventoryError,
            operations::{CommittedPool, StockIncidentStatus, StockIncidentType},
            reservation::{ReleaseTarget, RequestedProductLine, ReservationStatus},
        },
    },
};
use sqlx::PgPool;
use uuid::Uuid;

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

async fn seed_product(pool: &PgPool, sku: &str, modality: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated)
         VALUES ($1, $2, $3, $4, $5::product_modality, 'ACTIVE'::product_status, TRUE)",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .bind(modality)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn reservation_lifecycle_idempotency_kits_and_late_payment_rules(pool: PgPool) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = ReservationService::new(PgReservationRepository::new(pool.clone()));
    let staff_id = Uuid::new_v4();
    let customer_id = seed_user(&pool).await;

    let std_a = seed_product(&pool, "RES-STD-A", "STANDARD").await;
    let std_b = seed_product(&pool, "RES-STD-B", "STANDARD").await;
    let kit_id = seed_product(&pool, "RES-KIT-1", "KIT").await;
    sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 2), ($1, $3, 1)",
    )
    .bind(kit_id)
    .bind(std_a)
    .bind(std_b)
    .execute(&pool)
    .await
    .unwrap();

    inv_svc
        .register_initial_entry(std_a, 5, staff_id, "Inicial A", None)
        .await
        .unwrap();
    inv_svc
        .register_initial_entry(std_b, 3, staff_id, "Inicial B", None)
        .await
        .unwrap();

    let now = Utc::now();
    let order1 = seed_order(&pool, customer_id).await;

    // 1. Reserve 1x standalone std_a + 1x kit (2x std_a + 1x std_b) => consolidated 3x std_a + 1x std_b!
    let cmd = ReserveForOrderCommand {
        customer_id,
        order_id: order1,
        idempotency_key: "idem-order-1".into(),
        requested_lines: vec![
            RequestedProductLine {
                product_id: std_a,
                quantity: 1,
            },
            RequestedProductLine {
                product_id: kit_id,
                quantity: 1,
            },
        ],
        now,
        request_id: Some("req-1".into()),
    };
    let r1 = res_svc.reserve_for_order(cmd.clone()).await.unwrap();
    assert_eq!(r1.status, ReservationStatus::Active);
    assert_eq!(r1.items.len(), 2);

    let bal_a = inv_svc.get_single_balance(std_a).await.unwrap().unwrap();
    let bal_b = inv_svc.get_single_balance(std_b).await.unwrap().unwrap();
    assert_eq!(
        (bal_a.physical, bal_a.reserved, bal_a.available()),
        (5, 3, 2)
    );
    assert_eq!(
        (bal_b.physical, bal_b.reserved, bal_b.available()),
        (3, 1, 2)
    );

    // 2. Identical idempotency_key returns original reservation without double-reserving!
    let r1_dup = res_svc.reserve_for_order(cmd).await.unwrap();
    assert_eq!(r1_dup.id, r1.id);
    assert_eq!(
        inv_svc
            .get_single_balance(std_a)
            .await
            .unwrap()
            .unwrap()
            .reserved,
        3
    );

    // 3. Same idempotency_key with different payload returns Conflict (DAT-03)
    let conflict_order_id = seed_order(&pool, customer_id).await;
    let conflict_idem = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id,
            order_id: conflict_order_id,
            idempotency_key: "idem-order-1".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: std_a,
                quantity: 1,
            }],
            now,
            request_id: None,
        })
        .await;
    assert!(matches!(conflict_idem, Err(InventoryError::Conflict(_))));

    // 4. Same customer cannot open a second concurrent reservation (DOM-08)
    let second_order_id = seed_order(&pool, customer_id).await;
    let second_open = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id,
            order_id: second_order_id,
            idempotency_key: "idem-order-2".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: std_b,
                quantity: 1,
            }],
            now,
            request_id: None,
        })
        .await;
    assert!(matches!(second_open, Err(InventoryError::Conflict(_))));

    // 5. Direct ACTIVE -> EXPIRED is forbidden; must pass through RECONCILING!
    assert!(matches!(
        res_svc
            .release_reservation(
                r1.id,
                ReleaseTarget::Expired,
                ReservationActor::System,
                "Expiracao direta indevida",
                None,
                now,
            )
            .await,
        Err(InventoryError::Conflict(_))
    ));

    // 6. Mark RECONCILING keeps reserved intact, then EXPIRED releases reserved cleanly
    let r1_rec = res_svc.mark_reconciling(r1.id, now).await.unwrap();
    assert_eq!(r1_rec.status, ReservationStatus::Reconciling);
    assert_eq!(
        inv_svc
            .get_single_balance(std_a)
            .await
            .unwrap()
            .unwrap()
            .reserved,
        3
    );

    let r1_exp = res_svc
        .release_reservation(
            r1.id,
            ReleaseTarget::Expired,
            ReservationActor::System,
            "Conciliacao confirmou ausencia de pagamento",
            None,
            now,
        )
        .await
        .unwrap();
    assert_eq!(r1_exp.status, ReservationStatus::Expired);
    assert_eq!(
        inv_svc
            .get_single_balance(std_a)
            .await
            .unwrap()
            .unwrap()
            .available(),
        5
    );

    // 7. Late payment after EXPIRED returns LatePaymentAfterRelease without reactivating or deducting stock!
    let late = res_svc
        .consume_on_verified_payment(r1.id, ReservationActor::System, "Webhook tardio", None, now)
        .await;
    assert!(matches!(
        late,
        Err(InventoryError::LatePaymentAfterRelease(_))
    ));
    assert_eq!(
        inv_svc
            .get_single_balance(std_a)
            .await
            .unwrap()
            .unwrap()
            .sold,
        0
    );
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn committed_loss_during_reservation_converts_on_payment_and_clears_without_fictitious_stock_on_cancel(
    pool: PgPool,
) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = ReservationService::new(PgReservationRepository::new(pool.clone()));
    let staff_id = Uuid::new_v4();
    let cust1 = seed_user(&pool).await;
    let cust2 = seed_user(&pool).await;

    // Scenario A: UNIQUE reserved -> lost -> payment arrives -> sold_deficit=1, available=0, blocking incident stays OPEN!
    let unq_paid = seed_product(&pool, "DEF-UNQ-PAID", "UNIQUE").await;
    inv_svc
        .register_initial_entry(unq_paid, 1, staff_id, "Inicial", None)
        .await
        .unwrap();

    let now = Utc::now();
    let order_paid = seed_order(&pool, cust1).await;
    let r_paid = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id: cust1,
            order_id: order_paid,
            idempotency_key: "idem-def-paid".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: unq_paid,
                quantity: 1,
            }],
            now,
            request_id: None,
        })
        .await
        .unwrap();

    inv_svc
        .register_admin_movement(
            staff_id,
            Role::Manager,
            AdminMovementCommand::CommittedLoss {
                product_id: unq_paid,
                quantity: 1,
                pool: CommittedPool::Reserved,
                reservation_id: Some(r_paid.id),
                order_id: Some(r_paid.order_id),
                reason: "Exemplar unico sofreu avaria grave".into(),
            },
            None,
        )
        .await
        .unwrap();

    let consumed = res_svc
        .consume_on_verified_payment(
            r_paid.id,
            ReservationActor::System,
            "Pagamento confirmado durante deficit",
            None,
            now,
        )
        .await
        .unwrap();
    assert_eq!(consumed.status, ReservationStatus::Consumed);

    // Duplicate webhook consumption is 100% idempotent!
    let consumed_again = res_svc
        .consume_on_verified_payment(
            r_paid.id,
            ReservationActor::System,
            "Webhook duplicado",
            None,
            now,
        )
        .await
        .unwrap();
    assert_eq!(consumed_again.version, consumed.version);

    let balances = inv_svc
        .list_admin_balances(Role::Manager, Some("DEF-UNQ-PAID"))
        .await
        .unwrap();
    assert_eq!(balances[0].balances.physical, 0);
    assert_eq!(balances[0].balances.reserved, 0);
    assert_eq!(balances[0].balances.sold, 0);
    assert_eq!(balances[0].balances.reserved_deficit, 0);
    assert_eq!(balances[0].balances.sold_deficit, 1);
    assert_eq!(balances[0].available_qty, 0);

    let open_incs = inv_svc
        .list_incidents(
            Role::Manager,
            Some(StockIncidentStatus::Open),
            Some(unq_paid),
        )
        .await
        .unwrap();
    assert_eq!(open_incs.len(), 1);
    assert_eq!(
        open_incs[0].incident_type,
        StockIncidentType::CommittedSoldDeficit
    );
    assert!(open_incs[0].blocking);

    // Scenario B: UNIQUE reserved -> lost -> reservation CANCELLED -> reserved_deficit=0, available STILL 0, incident RESOLVED!
    let unq_canc = seed_product(&pool, "DEF-UNQ-CANC", "UNIQUE").await;
    inv_svc
        .register_initial_entry(unq_canc, 1, staff_id, "Inicial", None)
        .await
        .unwrap();

    let order_canc = seed_order(&pool, cust2).await;
    let r_canc = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id: cust2,
            order_id: order_canc,
            idempotency_key: "idem-def-canc".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: unq_canc,
                quantity: 1,
            }],
            now,
            request_id: None,
        })
        .await
        .unwrap();

    inv_svc
        .register_admin_movement(
            staff_id,
            Role::Manager,
            AdminMovementCommand::CommittedLoss {
                product_id: unq_canc,
                quantity: 1,
                pool: CommittedPool::Reserved,
                reservation_id: Some(r_canc.id),
                order_id: Some(r_canc.order_id),
                reason: "Perda antes do pagamento".into(),
            },
            None,
        )
        .await
        .unwrap();

    let cancelled = res_svc
        .release_reservation(
            r_canc.id,
            ReleaseTarget::Cancelled,
            ReservationActor::User(staff_id),
            "Cancelamento seguro confirmado",
            None,
            now,
        )
        .await
        .unwrap();
    assert_eq!(cancelled.status, ReservationStatus::Cancelled);

    let canc_bal = inv_svc
        .list_admin_balances(Role::Manager, Some("DEF-UNQ-CANC"))
        .await
        .unwrap();
    assert_eq!(canc_bal[0].balances.physical, 0);
    assert_eq!(canc_bal[0].balances.reserved, 0);
    assert_eq!(canc_bal[0].balances.reserved_deficit, 0);
    assert_eq!(canc_bal[0].available_qty, 0);

    let canc_open_incs = inv_svc
        .list_incidents(
            Role::Manager,
            Some(StockIncidentStatus::Open),
            Some(unq_canc),
        )
        .await
        .unwrap();
    assert!(canc_open_incs.is_empty());
}
