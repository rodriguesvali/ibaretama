use std::sync::Arc;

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
use tokio::sync::Barrier;
use uuid::Uuid;

async fn seed_customer(pool: &PgPool) -> Uuid {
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

async fn assert_inventory_invariants(pool: &PgPool, product_id: Uuid) {
    let (physical, reserved, sold, res_def, sold_def): (i32, i32, i32, i32, i32) = sqlx::query_as(
        "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
         FROM inventories WHERE product_id = $1",
    )
    .bind(product_id)
    .fetch_one(pool)
    .await
    .unwrap();

    assert!(physical >= 0, "physical_qty negative for {product_id}");
    assert!(reserved >= 0, "reserved_qty negative for {product_id}");
    assert!(sold >= 0, "sold_qty negative for {product_id}");
    assert!(
        res_def >= 0,
        "reserved_deficit_qty negative for {product_id}"
    );
    assert!(sold_def >= 0, "sold_deficit_qty negative for {product_id}");
    assert!(
        physical >= reserved + sold,
        "physical ({physical}) < reserved ({reserved}) + sold ({sold}) for {product_id}"
    );
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_unique_dispute_between_standalone_and_kit_has_single_winner_and_zero_partial_effect(
    pool: PgPool,
) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = Arc::new(ReservationService::new(PgReservationRepository::new(
        pool.clone(),
    )));
    let staff_id = Uuid::new_v4();

    // Run 6 independent synchronized rounds to exercise both lock orderings and scheduler interleavings
    for round in 0..6 {
        let unique_id = seed_product(&pool, &format!("CONC-UNQ-{round}"), "UNIQUE").await;
        let companion_id = seed_product(&pool, &format!("CONC-COMP-{round}"), "STANDARD").await;
        let kit_id = seed_product(&pool, &format!("CONC-KIT-{round}"), "KIT").await;

        sqlx::query(
            "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 1), ($1, $3, 2)",
        )
        .bind(kit_id)
        .bind(unique_id)
        .bind(companion_id)
        .execute(&pool)
        .await
        .unwrap();

        inv_svc
            .register_initial_entry(unique_id, 1, staff_id, "Inicial unique", None)
            .await
            .unwrap();
        inv_svc
            .register_initial_entry(companion_id, 5, staff_id, "Inicial companion", None)
            .await
            .unwrap();

        let cust_standalone = seed_customer(&pool).await;
        let cust_kit = seed_customer(&pool).await;
        let order_standalone = seed_order(&pool, cust_standalone).await;
        let order_kit = seed_order(&pool, cust_kit).await;
        let barrier = Arc::new(Barrier::new(2));
        let now = Utc::now();

        let svc_a = Arc::clone(&res_svc);
        let bar_a = Arc::clone(&barrier);
        let t_standalone = tokio::spawn(async move {
            bar_a.wait().await;
            svc_a
                .reserve_for_order(ReserveForOrderCommand {
                    customer_id: cust_standalone,
                    order_id: order_standalone,
                    idempotency_key: format!("conc-round-{round}-standalone"),
                    requested_lines: vec![RequestedProductLine {
                        product_id: unique_id,
                        quantity: 1,
                    }],
                    now,
                    request_id: None,
                })
                .await
        });

        let svc_b = Arc::clone(&res_svc);
        let bar_b = Arc::clone(&barrier);
        let t_kit = tokio::spawn(async move {
            bar_b.wait().await;
            svc_b
                .reserve_for_order(ReserveForOrderCommand {
                    customer_id: cust_kit,
                    order_id: order_kit,
                    idempotency_key: format!("conc-round-{round}-kit"),
                    requested_lines: vec![RequestedProductLine {
                        product_id: kit_id,
                        quantity: 1,
                    }],
                    now,
                    request_id: None,
                })
                .await
        });

        let (res_standalone, res_kit) = tokio::join!(t_standalone, t_kit);
        let res_standalone = res_standalone.unwrap();
        let res_kit = res_kit.unwrap();

        assert_inventory_invariants(&pool, unique_id).await;
        assert_inventory_invariants(&pool, companion_id).await;

        let bal_unique = inv_svc
            .get_single_balance(unique_id)
            .await
            .unwrap()
            .unwrap();
        let bal_comp = inv_svc
            .get_single_balance(companion_id)
            .await
            .unwrap()
            .unwrap();

        match (res_standalone, res_kit) {
            (Ok(_), Err(InventoryError::Conflict(_))) => {
                // Standalone won -> companion MUST have 0 reserved (no partial reservation from failed kit!)
                assert_eq!((bal_unique.reserved, bal_unique.available()), (1, 0));
                assert_eq!((bal_comp.reserved, bal_comp.available()), (0, 5));
            }
            (Err(InventoryError::Conflict(_)), Ok(_)) => {
                // Kit won -> both unique (1) and companion (2) reserved atomically
                assert_eq!((bal_unique.reserved, bal_unique.available()), (1, 0));
                assert_eq!((bal_comp.reserved, bal_comp.available()), (2, 3));
            }
            (other_a, other_b) => {
                panic!(
                    "expected exactly 1 winner and 1 Conflict in round {round}, got standalone={other_a:?}, kit={other_b:?}"
                );
            }
        }
    }
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_kits_with_shared_components_in_reversed_order_have_zero_deadlocks_and_exact_invariants(
    pool: PgPool,
) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = Arc::new(ReservationService::new(PgReservationRepository::new(
        pool.clone(),
    )));
    let staff_id = Uuid::new_v4();

    let std_a = seed_product(&pool, "DEADLOCK-STD-A", "STANDARD").await;
    let std_b = seed_product(&pool, "DEADLOCK-STD-B", "STANDARD").await;
    let kit_ab = seed_product(&pool, "DEADLOCK-KIT-AB", "KIT").await;
    let kit_ba = seed_product(&pool, "DEADLOCK-KIT-BA", "KIT").await;

    sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 1), ($1, $3, 1)",
    )
    .bind(kit_ab)
    .bind(std_a)
    .bind(std_b)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 1), ($1, $3, 1)",
    )
    .bind(kit_ba)
    .bind(std_b)
    .bind(std_a)
    .execute(&pool)
    .await
    .unwrap();

    // 10 units each; each request asks for 2x std_a + 2x std_b (via kit + standalone in opposite orders)
    // => EXACTLY 5 of the 12 concurrent customers must win, 7 must fail cleanly with zero deadlocks.
    inv_svc
        .register_initial_entry(std_a, 10, staff_id, "Inicial A", None)
        .await
        .unwrap();
    inv_svc
        .register_initial_entry(std_b, 10, staff_id, "Inicial B", None)
        .await
        .unwrap();

    let total_tasks = 12usize;
    let barrier = Arc::new(Barrier::new(total_tasks));
    let now = Utc::now();
    let mut handles = Vec::with_capacity(total_tasks);

    for idx in 0..total_tasks {
        let customer_id = seed_customer(&pool).await;
        let svc = Arc::clone(&res_svc);
        let bar = Arc::clone(&barrier);
        let requested_lines = if idx % 2 == 0 {
            vec![
                RequestedProductLine {
                    product_id: kit_ab,
                    quantity: 1,
                },
                RequestedProductLine {
                    product_id: std_b,
                    quantity: 1,
                },
                RequestedProductLine {
                    product_id: std_a,
                    quantity: 1,
                },
            ]
        } else {
            vec![
                RequestedProductLine {
                    product_id: std_b,
                    quantity: 1,
                },
                RequestedProductLine {
                    product_id: kit_ba,
                    quantity: 1,
                },
                RequestedProductLine {
                    product_id: std_a,
                    quantity: 1,
                },
            ]
        };

        let order_id = seed_order(&pool, customer_id).await;
        handles.push(tokio::spawn(async move {
            bar.wait().await;
            svc.reserve_for_order(ReserveForOrderCommand {
                customer_id,
                order_id,
                idempotency_key: format!("deadlock-test-{idx}"),
                requested_lines,
                now,
                request_id: None,
            })
            .await
        }));
    }

    let mut successes = 0usize;
    let mut conflicts = 0usize;
    for handle in handles {
        match handle.await.unwrap() {
            Ok(_) => successes += 1,
            Err(InventoryError::Conflict(_)) => conflicts += 1,
            Err(unexpected) => panic!("unexpected error under concurrent kit load: {unexpected:?}"),
        }
    }

    assert_eq!(successes, 5, "exact stock capacity allows 5 reservations");
    assert_eq!(conflicts, 7, "remaining 7 must fail cleanly with Conflict");

    assert_inventory_invariants(&pool, std_a).await;
    assert_inventory_invariants(&pool, std_b).await;

    let bal_a = inv_svc.get_single_balance(std_a).await.unwrap().unwrap();
    let bal_b = inv_svc.get_single_balance(std_b).await.unwrap().unwrap();
    assert_eq!(
        (bal_a.physical, bal_a.reserved, bal_a.available()),
        (10, 10, 0)
    );
    assert_eq!(
        (bal_b.physical, bal_b.reserved, bal_b.available()),
        (10, 10, 0)
    );

    let reserve_sum_a: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(quantity), 0)::bigint FROM inventory_movements
         WHERE product_id = $1 AND movement_type = 'RESERVE'",
    )
    .bind(std_a)
    .fetch_one(&pool)
    .await
    .unwrap();
    let reserve_sum_b: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(quantity), 0)::bigint FROM inventory_movements
         WHERE product_id = $1 AND movement_type = 'RESERVE'",
    )
    .bind(std_b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reserve_sum_a, 10);
    assert_eq!(reserve_sum_b, 10);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_reservations_for_same_customer_allow_only_one_open_reservation(pool: PgPool) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = Arc::new(ReservationService::new(PgReservationRepository::new(
        pool.clone(),
    )));
    let staff_id = Uuid::new_v4();
    let customer_id = seed_customer(&pool).await;
    let prod_id = seed_product(&pool, "ONE-OPEN-CUST", "STANDARD").await;

    inv_svc
        .register_initial_entry(prod_id, 20, staff_id, "Inicial", None)
        .await
        .unwrap();

    let total_tasks = 6usize;
    let barrier = Arc::new(Barrier::new(total_tasks));
    let now = Utc::now();
    let mut handles = Vec::with_capacity(total_tasks);

    for idx in 0..total_tasks {
        let svc = Arc::clone(&res_svc);
        let bar = Arc::clone(&barrier);
        let order_id = seed_order(&pool, customer_id).await;
        handles.push(tokio::spawn(async move {
            bar.wait().await;
            svc.reserve_for_order(ReserveForOrderCommand {
                customer_id,
                order_id,
                idempotency_key: format!("same-customer-key-{idx}"),
                requested_lines: vec![RequestedProductLine {
                    product_id: prod_id,
                    quantity: 1,
                }],
                now,
                request_id: None,
            })
            .await
        }));
    }

    let mut successes = 0usize;
    let mut conflicts = 0usize;
    for handle in handles {
        match handle.await.unwrap() {
            Ok(_) => successes += 1,
            Err(InventoryError::Conflict(_)) => conflicts += 1,
            Err(other) => panic!("unexpected error on same-customer race: {other:?}"),
        }
    }

    assert_eq!(successes, 1);
    assert_eq!(conflicts, total_tasks - 1);

    let bal = inv_svc.get_single_balance(prod_id).await.unwrap().unwrap();
    assert_eq!((bal.reserved, bal.available()), (1, 19));

    let open_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_reservations
         WHERE customer_id = $1 AND status IN ('ACTIVE', 'RECONCILING')",
    )
    .bind(customer_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(open_count, 1);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_webhook_consume_and_worker_expire_race_has_single_clean_winner(pool: PgPool) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = Arc::new(ReservationService::new(PgReservationRepository::new(
        pool.clone(),
    )));
    let staff_id = Uuid::new_v4();

    for round in 0..6 {
        let prod_id = seed_product(&pool, &format!("RACE-CW-{round}"), "STANDARD").await;
        let customer_id = seed_customer(&pool).await;
        inv_svc
            .register_initial_entry(prod_id, 5, staff_id, "Inicial", None)
            .await
            .unwrap();

        let now = Utc::now();
        let order_id = seed_order(&pool, customer_id).await;
        let res = res_svc
            .reserve_for_order(ReserveForOrderCommand {
                customer_id,
                order_id,
                idempotency_key: format!("race-cw-{round}"),
                requested_lines: vec![RequestedProductLine {
                    product_id: prod_id,
                    quantity: 2,
                }],
                now,
                request_id: None,
            })
            .await
            .unwrap();
        res_svc.mark_reconciling(res.id, now).await.unwrap();

        let barrier = Arc::new(Barrier::new(2));

        let svc_pay = Arc::clone(&res_svc);
        let bar_pay = Arc::clone(&barrier);
        let res_id = res.id;
        let t_pay = tokio::spawn(async move {
            bar_pay.wait().await;
            svc_pay
                .consume_on_verified_payment(
                    res_id,
                    ReservationActor::System,
                    "Webhook pagamento aprovado",
                    None,
                    now,
                )
                .await
        });

        let svc_exp = Arc::clone(&res_svc);
        let bar_exp = Arc::clone(&barrier);
        let t_exp = tokio::spawn(async move {
            bar_exp.wait().await;
            svc_exp
                .release_reservation(
                    res_id,
                    ReleaseTarget::Expired,
                    ReservationActor::System,
                    "Worker confirmou expiracao",
                    None,
                    now,
                )
                .await
        });

        let (pay_result, exp_result) = tokio::join!(t_pay, t_exp);
        let pay_result = pay_result.unwrap();
        let exp_result = exp_result.unwrap();

        assert_inventory_invariants(&pool, prod_id).await;
        let bal = inv_svc.get_single_balance(prod_id).await.unwrap().unwrap();
        let final_res = res_svc.find_by_id(res.id).await.unwrap().unwrap();

        let sale_moves: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM inventory_movements WHERE product_id = $1 AND movement_type = 'SALE'",
        )
        .bind(prod_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let release_moves: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM inventory_movements WHERE product_id = $1 AND movement_type = 'RELEASE'",
        )
        .bind(prod_id)
        .fetch_one(&pool)
        .await
        .unwrap();

        match (pay_result, exp_result) {
            (Ok(r), Err(InventoryError::Conflict(_))) => {
                assert_eq!(r.status, ReservationStatus::Consumed);
                assert_eq!(final_res.status, ReservationStatus::Consumed);
                assert_eq!(
                    (bal.physical, bal.reserved, bal.sold, bal.available()),
                    (5, 0, 2, 3)
                );
                assert_eq!((sale_moves, release_moves), (1, 0));
            }
            (Err(InventoryError::LatePaymentAfterRelease(_)), Ok(r)) => {
                assert_eq!(r.status, ReservationStatus::Expired);
                assert_eq!(final_res.status, ReservationStatus::Expired);
                assert_eq!(
                    (bal.physical, bal.reserved, bal.sold, bal.available()),
                    (5, 0, 0, 5)
                );
                assert_eq!((sale_moves, release_moves), (0, 1));
            }
            (other_pay, other_exp) => {
                panic!(
                    "expected clean exclusive winner in round {round}, got pay={other_pay:?}, exp={other_exp:?}"
                );
            }
        }
    }
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_duplicate_idempotency_key_on_unique_plant_is_strictly_idempotent(pool: PgPool) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let res_svc = Arc::new(ReservationService::new(PgReservationRepository::new(
        pool.clone(),
    )));
    let staff_id = Uuid::new_v4();
    let customer_id = seed_customer(&pool).await;
    let unique_id = seed_product(&pool, "IDEM-CONC-UNQ", "UNIQUE").await;

    inv_svc
        .register_initial_entry(unique_id, 1, staff_id, "Inicial", None)
        .await
        .unwrap();

    let order_id = seed_order(&pool, customer_id).await;
    let now = Utc::now();
    let total_tasks = 6usize;
    let barrier = Arc::new(Barrier::new(total_tasks));
    let mut handles = Vec::with_capacity(total_tasks);

    for _ in 0..total_tasks {
        let svc = Arc::clone(&res_svc);
        let bar = Arc::clone(&barrier);
        handles.push(tokio::spawn(async move {
            bar.wait().await;
            svc.reserve_for_order(ReserveForOrderCommand {
                customer_id,
                order_id,
                idempotency_key: "idem-double-click-unique".into(),
                requested_lines: vec![RequestedProductLine {
                    product_id: unique_id,
                    quantity: 1,
                }],
                now,
                request_id: None,
            })
            .await
        }));
    }

    let mut ids = Vec::with_capacity(total_tasks);
    for handle in handles {
        let res = handle.await.unwrap().unwrap();
        ids.push(res.id);
    }

    let first_id = ids[0];
    assert!(
        ids.iter().all(|id| *id == first_id),
        "all duplicate idempotent calls must return the same reservation id: {ids:?}"
    );

    let reserve_moves: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM inventory_movements WHERE product_id = $1 AND movement_type = 'RESERVE'",
    )
    .bind(unique_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reserve_moves, 1);

    let bal = inv_svc
        .get_single_balance(unique_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((bal.physical, bal.reserved, bal.available()), (1, 1, 0));
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_log06_committed_loss_and_payment_or_cancel_never_creates_fictitious_stock(
    pool: PgPool,
) {
    let inv_svc = Arc::new(InventoryService::new(PgInventoryRepository::new(
        pool.clone(),
    )));
    let res_svc = Arc::new(ReservationService::new(PgReservationRepository::new(
        pool.clone(),
    )));
    let staff_id = Uuid::new_v4();

    // Case 1: Committed loss vs verified payment on UNIQUE plant -> final state MUST have
    // physical=0, available=0, sold_deficit=1 (if loss happened before payment) OR sold=1/physical=1 (if payment happened first, causing Reserved committed-loss to fail with Conflict)
    let unq_pay = seed_product(&pool, "LOG06-RACE-PAY", "UNIQUE").await;
    let cust_pay = seed_customer(&pool).await;
    inv_svc
        .register_initial_entry(unq_pay, 1, staff_id, "Inicial", None)
        .await
        .unwrap();

    let now = Utc::now();
    let order_pay = seed_order(&pool, cust_pay).await;
    let res_pay = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id: cust_pay,
            order_id: order_pay,
            idempotency_key: "log06-race-pay".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: unq_pay,
                quantity: 1,
            }],
            now,
            request_id: None,
        })
        .await
        .unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let inv_a = Arc::clone(&inv_svc);
    let bar_a = Arc::clone(&barrier);
    let res_pay_id = res_pay.id;
    let res_pay_order = res_pay.order_id;
    let t_loss = tokio::spawn(async move {
        bar_a.wait().await;
        inv_a
            .register_admin_movement(
                staff_id,
                Role::Manager,
                AdminMovementCommand::CommittedLoss {
                    product_id: unq_pay,
                    quantity: 1,
                    pool: CommittedPool::Reserved,
                    reservation_id: Some(res_pay_id),
                    order_id: Some(res_pay_order),
                    reason: "Perda concorrente durante pagamento".into(),
                },
                None,
            )
            .await
    });

    let res_b = Arc::clone(&res_svc);
    let bar_b = Arc::clone(&barrier);
    let t_pay = tokio::spawn(async move {
        bar_b.wait().await;
        res_b
            .consume_on_verified_payment(
                res_pay_id,
                ReservationActor::System,
                "Pagamento concorrente",
                None,
                now,
            )
            .await
    });

    let (loss_res, pay_res) = tokio::join!(t_loss, t_pay);
    let loss_res = loss_res.unwrap();
    let pay_res = pay_res.unwrap();

    assert_inventory_invariants(&pool, unq_pay).await;
    let pay_row = &inv_svc
        .list_admin_balances(Role::Manager, Some("LOG06-RACE-PAY"))
        .await
        .unwrap()[0];

    // Payment MUST ALWAYS succeed (either normally or converting reserved_deficit -> sold_deficit)
    assert!(
        pay_res.is_ok(),
        "verified payment must succeed: {pay_res:?}"
    );
    assert_eq!(pay_row.available_qty, 0, "available must NEVER become > 0");
    assert_eq!(pay_row.balances.reserved, 0);
    assert_eq!(pay_row.balances.reserved_deficit, 0);

    match loss_res {
        Ok(_) => {
            // Loss ran first -> payment converted reserved_deficit -> sold_deficit keeping blocking incident!
            assert_eq!(pay_row.balances.physical, 0);
            assert_eq!(pay_row.balances.sold, 0);
            assert_eq!(pay_row.balances.sold_deficit, 1);
            let incs = inv_svc
                .list_incidents(
                    Role::Manager,
                    Some(StockIncidentStatus::Open),
                    Some(unq_pay),
                )
                .await
                .unwrap();
            assert_eq!(incs.len(), 1);
            assert_eq!(
                incs[0].incident_type,
                StockIncidentType::CommittedSoldDeficit
            );
            assert!(incs[0].blocking);
        }
        Err(InventoryError::Conflict(_)) => {
            // Payment ran first -> Reserved pool was already 0, so Reserved CommittedLoss rejected cleanly!
            assert_eq!(pay_row.balances.physical, 1);
            assert_eq!(pay_row.balances.sold, 1);
            assert_eq!(pay_row.balances.sold_deficit, 0);
        }
        Err(other) => panic!("unexpected loss error: {other:?}"),
    }

    // Case 2: Committed loss vs cancellation on UNIQUE plant ->
    // If loss ran first, cancellation clears reserved_deficit and resolves incident leaving physical=0, available=0 (NEVER 1!).
    // If cancellation ran first, loss rejects cleanly with Conflict leaving physical=1, available=1.
    let unq_canc = seed_product(&pool, "LOG06-RACE-CANC", "UNIQUE").await;
    let cust_canc = seed_customer(&pool).await;
    inv_svc
        .register_initial_entry(unq_canc, 1, staff_id, "Inicial", None)
        .await
        .unwrap();

    let order_canc = seed_order(&pool, cust_canc).await;
    let res_canc = res_svc
        .reserve_for_order(ReserveForOrderCommand {
            customer_id: cust_canc,
            order_id: order_canc,
            idempotency_key: "log06-race-canc".into(),
            requested_lines: vec![RequestedProductLine {
                product_id: unq_canc,
                quantity: 1,
            }],
            now,
            request_id: None,
        })
        .await
        .unwrap();

    let barrier_c = Arc::new(Barrier::new(2));
    let inv_c = Arc::clone(&inv_svc);
    let bar_c1 = Arc::clone(&barrier_c);
    let res_canc_id = res_canc.id;
    let res_canc_order = res_canc.order_id;
    let t_loss_c = tokio::spawn(async move {
        bar_c1.wait().await;
        inv_c
            .register_admin_movement(
                staff_id,
                Role::Manager,
                AdminMovementCommand::CommittedLoss {
                    product_id: unq_canc,
                    quantity: 1,
                    pool: CommittedPool::Reserved,
                    reservation_id: Some(res_canc_id),
                    order_id: Some(res_canc_order),
                    reason: "Perda concorrente durante cancelamento".into(),
                },
                None,
            )
            .await
    });

    let res_c = Arc::clone(&res_svc);
    let bar_c2 = Arc::clone(&barrier_c);
    let t_canc = tokio::spawn(async move {
        bar_c2.wait().await;
        res_c
            .release_reservation(
                res_canc_id,
                ReleaseTarget::Cancelled,
                ReservationActor::User(staff_id),
                "Cancelamento concorrente",
                None,
                now,
            )
            .await
    });

    let (loss_c_res, canc_res) = tokio::join!(t_loss_c, t_canc);
    let loss_c_res = loss_c_res.unwrap();
    let canc_res = canc_res.unwrap();

    assert_inventory_invariants(&pool, unq_canc).await;
    assert!(
        canc_res.is_ok(),
        "cancellation must always succeed: {canc_res:?}"
    );

    let canc_row = &inv_svc
        .list_admin_balances(Role::Manager, Some("LOG06-RACE-CANC"))
        .await
        .unwrap()[0];
    assert_eq!(canc_row.balances.reserved, 0);
    assert_eq!(canc_row.balances.reserved_deficit, 0);
    assert_eq!(canc_row.balances.sold_deficit, 0);

    match loss_c_res {
        Ok(_) => {
            // Loss ran first -> cancel cleared reserved_deficit without inventing available stock!
            assert_eq!(canc_row.balances.physical, 0);
            assert_eq!(canc_row.available_qty, 0);
            let incs = inv_svc
                .list_incidents(
                    Role::Manager,
                    Some(StockIncidentStatus::Open),
                    Some(unq_canc),
                )
                .await
                .unwrap();
            assert!(incs.is_empty());
        }
        Err(InventoryError::Conflict(_)) => {
            // Cancel ran first -> committed loss saw finalized reservation and rejected cleanly!
            assert_eq!(canc_row.balances.physical, 1);
            assert_eq!(canc_row.available_qty, 1);
        }
        Err(other) => panic!("unexpected cancel-race loss error: {other:?}"),
    }
}
