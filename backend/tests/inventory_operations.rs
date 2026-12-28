use std::sync::Arc;

use ibaretama::{
    identity::domain::Role,
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository,
        application::{
            InventoryService,
            ports::{
                AdminMovementCommand, MovementListFilter, ResolveQuarantineCommand,
                TransferBetweenSkusCommand,
            },
        },
        domain::{
            InventoryError,
            operations::{
                CommittedPool, MovementType, QuarantineResolutionAction, StockIncidentStatus,
                StockIncidentType,
            },
        },
    },
};
use sqlx::PgPool;
use uuid::Uuid;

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
async fn movements_quarantine_committed_deficit_and_reallocation_follow_dom07_and_log06(
    pool: PgPool,
) {
    let svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let actor_id = Uuid::new_v4();
    let std_id = seed_product(&pool, "OP-STD-1", "STANDARD").await;
    let unq_id = seed_product(&pool, "OP-UNQ-1", "UNIQUE").await;

    // 1. Initial entries
    svc.register_initial_entry(std_id, 5, actor_id, "Lote inicial", None)
        .await
        .unwrap();
    svc.register_initial_entry(unq_id, 1, actor_id, "Exemplar unico inicial", None)
        .await
        .unwrap();

    // 2. Restock succeeds on STANDARD, BLOCKED on UNIQUE
    let restock = svc
        .register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::Restock {
                product_id: std_id,
                quantity: 3,
                reason: "Reposicao semanal".into(),
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(restock.balances.physical, 8);
    assert_eq!(restock.balances.available(), 8);

    assert!(matches!(
        svc.register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::Restock {
                product_id: unq_id,
                quantity: 1,
                reason: "Tentativa indevida".into(),
            },
            None,
        )
        .await,
        Err(InventoryError::Conflict(_))
    ));

    // 3. Quarantine out 2 units -> physical drops 8 -> 6, opens QUARANTINE incident
    let q_out = svc
        .register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::QuarantineOut {
                product_id: std_id,
                quantity: 2,
                reason: "Observacao cochonilha".into(),
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(q_out.balances.physical, 6);
    let q_inc_id = q_out.incident_id.expect("quarantine incident created");

    // Partial resolution: 1 recovered (QUARANTINE_IN -> physical 7), 1 declared permanent LOSS (stays 7, incident RESOLVED)
    let (inc_part, mov_rec) = svc
        .resolve_quarantine(
            actor_id,
            Role::Manager,
            ResolveQuarantineCommand {
                incident_id: q_inc_id,
                quantity: 1,
                action: QuarantineResolutionAction::ReturnToStock,
                note: "Recuperada apos tratamento".into(),
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(inc_part.status, StockIncidentStatus::Open);
    assert_eq!(inc_part.remaining_qty, 1);
    assert_eq!(mov_rec.balances.physical, 7);

    let (inc_done, mov_loss) = svc
        .resolve_quarantine(
            actor_id,
            Role::Manager,
            ResolveQuarantineCommand {
                incident_id: q_inc_id,
                quantity: 1,
                action: QuarantineResolutionAction::DeclareLoss,
                note: "Perda definitiva".into(),
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(inc_done.status, StockIncidentStatus::Resolved);
    assert_eq!(inc_done.remaining_qty, 0);
    assert_eq!(mov_loss.balances.physical, 7);
    assert_eq!(mov_loss.movement_type, MovementType::Loss);

    // 4. Create real ACTIVE reservations for 2 STANDARD units and 1 UNIQUE unit, then record COMMITTED_LOSS.
    let cust_std = Uuid::new_v4();
    let cust_unq = Uuid::new_v4();
    let std_res_id = Uuid::new_v4();
    let unq_res_id = Uuid::new_v4();
    for (seq, (cid, res_id, prod_id, qty)) in [
        (80001_u32, (cust_std, std_res_id, std_id, 2)),
        (80002_u32, (cust_unq, unq_res_id, unq_id, 1)),
    ] {
        let ord_id = Uuid::new_v4();
        sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER', TRUE)")
            .bind(cid)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO orders (
                id, public_number, customer_id, status, currency,
                items_subtotal, shipping_amount, total_amount,
                address_snapshot, shipping_snapshot, terms_version, accepted_at
             ) VALUES (
                $1, $2, $3, 'PENDING_PAYMENT'::order_status, 'BRL',
                50.00, 15.00, 65.00,
                '{}'::jsonb, '{}'::jsonb, 'v1', NOW()
             )",
        )
        .bind(ord_id)
        .bind(format!("IBA-{seq:08}"))
        .bind(cid)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at)
             VALUES ($1, $2, $3, $4, 'hash', 'ACTIVE'::reservation_status, NOW() + INTERVAL '30 minutes')",
        )
        .bind(res_id)
        .bind(cid)
        .bind(ord_id)
        .bind(format!("key-{res_id}"))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO reservation_items (reservation_id, product_id, quantity, deficit_qty)
             VALUES ($1, $2, $3, 0)",
        )
        .bind(res_id)
        .bind(prod_id)
        .bind(qty)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE inventories SET reserved_qty = 2 WHERE product_id = $1")
        .bind(std_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE inventories SET reserved_qty = 1 WHERE product_id = $1")
        .bind(unq_id)
        .execute(&pool)
        .await
        .unwrap();

    // C4 regression: RESERVED without reservation_id and SOLD without order_id MUST be rejected.
    assert!(matches!(
        svc.register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::CommittedLoss {
                product_id: std_id,
                quantity: 1,
                pool: CommittedPool::Reserved,
                reservation_id: None,
                order_id: None,
                reason: "Sem reservation_id".into(),
            },
            None,
        )
        .await,
        Err(InventoryError::InvalidInput(_))
    ));
    assert!(matches!(
        svc.register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::CommittedLoss {
                product_id: std_id,
                quantity: 1,
                pool: CommittedPool::Sold,
                reservation_id: None,
                order_id: None,
                reason: "Sem order_id".into(),
            },
            None,
        )
        .await,
        Err(InventoryError::InvalidInput(_))
    ));

    // STANDARD committed loss of 1 reserved unit -> physical 7->6, reserved 2->1, reserved_deficit 0->1, available stays 5!
    let std_closs = svc
        .register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::CommittedLoss {
                product_id: std_id,
                quantity: 1,
                pool: CommittedPool::Reserved,
                reservation_id: Some(std_res_id),
                order_id: None,
                reason: "Avaria na separacao".into(),
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(std_closs.balances.physical, 6);
    assert_eq!(std_closs.balances.reserved, 1);
    assert_eq!(std_closs.balances.reserved_deficit, 1);
    assert_eq!(std_closs.balances.available(), 5);
    let std_deficit_inc = std_closs.incident_id.unwrap();

    // Reallocate 1 free STANDARD unit to cover deficit -> reserved 1->2, reserved_deficit 1->0, available 5->4, incident RESOLVED!
    let (reall_inc, reall_mov) = svc
        .reallocate_standard_deficit(
            actor_id,
            Role::Manager,
            std_deficit_inc,
            1,
            "Realocado exemplar equivalente",
            None,
        )
        .await
        .unwrap();
    assert_eq!(reall_inc.status, StockIncidentStatus::Resolved);
    assert!(!reall_inc.blocking);
    assert_eq!(reall_mov.balances.reserved, 2);
    assert_eq!(reall_mov.balances.reserved_deficit, 0);
    assert_eq!(reall_mov.balances.available(), 4);

    // UNIQUE committed loss -> physical 1->0, reserved 1->0, reserved_deficit 1, available stays 0, reallocation REJECTED!
    let unq_closs = svc
        .register_admin_movement(
            actor_id,
            Role::Manager,
            AdminMovementCommand::CommittedLoss {
                product_id: unq_id,
                quantity: 1,
                pool: CommittedPool::Reserved,
                reservation_id: Some(unq_res_id),
                order_id: None,
                reason: "Exemplar unico danificado".into(),
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(unq_closs.balances.physical, 0);
    assert_eq!(unq_closs.balances.reserved_deficit, 1);
    assert_eq!(unq_closs.balances.available(), 0);
    let unq_inc_id = unq_closs.incident_id.unwrap();

    let unq_incidents = svc
        .list_incidents(Role::Manager, Some(StockIncidentStatus::Open), Some(unq_id))
        .await
        .unwrap();
    assert_eq!(unq_incidents.len(), 1);
    assert_eq!(
        unq_incidents[0].incident_type,
        StockIncidentType::CommittedReservedDeficit
    );
    assert!(unq_incidents[0].blocking);

    assert!(matches!(
        svc.reallocate_standard_deficit(
            actor_id,
            Role::Manager,
            unq_inc_id,
            1,
            "Nao permitido em UNIQUE",
            None,
        )
        .await,
        Err(InventoryError::Conflict(_))
    ));

    // 5. Immutable movement history lists all recorded movements
    let hist = svc
        .list_movements(
            Role::Manager,
            &MovementListFilter {
                product_id: Some(std_id),
                movement_type: None,
                page: 1,
                page_size: 20,
            },
        )
        .await
        .unwrap();
    assert!(hist.total >= 6);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_bidirectional_sku_transfers_avoid_deadlock_and_preserve_total(pool: PgPool) {
    let svc = Arc::new(InventoryService::new(PgInventoryRepository::new(
        pool.clone(),
    )));
    let actor_id = Uuid::new_v4();
    let sku_a = seed_product(&pool, "TRF-A", "STANDARD").await;
    let sku_b = seed_product(&pool, "TRF-B", "STANDARD").await;

    svc.register_initial_entry(sku_a, 10, actor_id, "Inicial A", None)
        .await
        .unwrap();
    svc.register_initial_entry(sku_b, 10, actor_id, "Inicial B", None)
        .await
        .unwrap();

    // Run simultaneous A->B and B->A transfers; global ascending lock order guarantees zero deadlocks!
    let mut handles = Vec::new();
    for i in 0..6 {
        let s = Arc::clone(&svc);
        let (src, dst) = if i % 2 == 0 {
            (sku_a, sku_b)
        } else {
            (sku_b, sku_a)
        };
        handles.push(tokio::spawn(async move {
            s.transfer_between_skus(
                actor_id,
                Role::Manager,
                TransferBetweenSkusCommand {
                    source_product_id: src,
                    target_product_id: dst,
                    quantity: 2,
                    reason: format!("Transferencia lote {i}"),
                },
                None,
            )
            .await
        }));
    }

    for h in handles {
        let outcome = h.await.unwrap().expect("transfer must succeed cleanly");
        assert_ne!(outcome.source_movement_id, outcome.target_movement_id);
    }

    let bal_a = svc.get_single_balance(sku_a).await.unwrap().unwrap();
    let bal_b = svc.get_single_balance(sku_b).await.unwrap().unwrap();
    assert_eq!(bal_a.physical + bal_b.physical, 20);
    assert_eq!(bal_a.physical, 10);
    assert_eq!(bal_b.physical, 10);

    // Settings update is strictly ADMIN-only
    let admin_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'ADMIN'::user_role, TRUE)")
        .bind(admin_id)
        .execute(&pool)
        .await
        .unwrap();

    assert!(matches!(
        svc.update_settings(actor_id, Role::Manager, 45, None).await,
        Err(InventoryError::Forbidden(_))
    ));
    let updated = svc
        .update_settings(admin_id, Role::Admin, 45, None)
        .await
        .unwrap();
    assert_eq!(updated.reservation_ttl_minutes, 45);
}
