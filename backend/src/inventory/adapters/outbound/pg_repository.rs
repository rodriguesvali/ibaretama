use std::collections::HashMap;

use serde_json::json;
use sqlx::{PgPool, Postgres, QueryBuilder, Row, Transaction};
use uuid::Uuid;

use crate::inventory::{
    application::ports::{
        AdminInventoryBalanceItem, AdminMovementCommand, InventoryMovementRecord,
        InventoryRepository, InventorySettings, MovementListFilter, MovementOutcome,
        PaginatedMovements, ResolveQuarantineCommand, StockIncidentRecord,
        TransferBetweenSkusCommand, TransferOutcome,
    },
    domain::{
        InitialEntryResult, InventoryError, ProductAvailabilitySnapshot, PublicAvailability,
        StockBalance, derive_kit_availability,
        operations::{
            CommittedPool, InventoryBalances, MovementType, QuarantineResolutionAction,
            StockIncidentStatus, StockIncidentType,
        },
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct PgInventoryRepository {
    pool: PgPool,
}

impl PgInventoryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct LockedProductMeta {
    modality: String,
    status: String,
}

impl LockedProductMeta {
    fn is_unique(&self) -> bool {
        self.modality == "UNIQUE"
    }
}

impl InventoryRepository for PgInventoryRepository {
    async fn register_initial_entry(
        &self,
        product_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        reason: &str,
        request_id: Option<String>,
    ) -> Result<InitialEntryResult, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let meta = lock_single_sku_product(&mut tx, product_id).await?;
        let new_balance = StockBalance::apply_initial_entry(quantity, meta.is_unique())?;

        let existing_inv: Option<Uuid> = sqlx::query_scalar(
            "SELECT product_id FROM inventories WHERE product_id = $1 FOR UPDATE",
        )
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        if existing_inv.is_some() {
            return Err(InventoryError::Conflict(
                "initial stock entry has already been registered for this product".into(),
            ));
        }

        sqlx::query(
            "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty)
             VALUES ($1, $2, 0, 0, 0, 0)",
        )
        .bind(product_id)
        .bind(new_balance.physical)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let before = InventoryBalances::zero();
        let after = InventoryBalances::new(new_balance.physical, 0, 0, 0, 0)?;

        let movement_id = insert_movement_in_tx(
            &mut tx,
            product_id,
            MovementType::InitialEntry,
            quantity,
            before,
            after,
            "USER",
            Some(actor_id),
            reason,
            None,
            None,
        )
        .await?;

        record_inventory_audit_in_tx(
            &mut tx,
            actor_id,
            "INVENTORY_INITIAL_ENTRY",
            product_id,
            request_id,
            json!({
                "movement_id": movement_id,
                "quantity": quantity,
                "physical_after": after.physical,
                "reason": reason,
            }),
        )
        .await?;

        tx.commit().await.map_err(db_err)?;

        Ok(InitialEntryResult {
            product_id,
            movement_id,
            balance: new_balance,
        })
    }

    async fn register_admin_movement(
        &self,
        cmd: &AdminMovementCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<MovementOutcome, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let (product_id, movement_type, quantity, reason, reference_id, before, after, incident_id) =
            match cmd {
                AdminMovementCommand::Restock {
                    product_id,
                    quantity,
                    reason,
                } => {
                    let meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_restock(*quantity, meta.is_unique())?;
                    (
                        *product_id,
                        MovementType::Restock,
                        *quantity,
                        reason.as_str(),
                        None,
                        before,
                        after,
                        None,
                    )
                }
                AdminMovementCommand::FreeLoss {
                    product_id,
                    quantity,
                    reason,
                } => {
                    let _meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_free_outflow(*quantity, "loss")?;
                    (
                        *product_id,
                        MovementType::Loss,
                        *quantity,
                        reason.as_str(),
                        None,
                        before,
                        after,
                        None,
                    )
                }
                AdminMovementCommand::ReturnToStock {
                    product_id,
                    quantity,
                    reason,
                    reference_id,
                } => {
                    let meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_return(*quantity, meta.is_unique())?;
                    (
                        *product_id,
                        MovementType::Return,
                        *quantity,
                        reason.as_str(),
                        *reference_id,
                        before,
                        after,
                        None,
                    )
                }
                AdminMovementCommand::AdjustmentIn {
                    product_id,
                    quantity,
                    reason,
                } => {
                    let meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_adjustment_in(*quantity, meta.is_unique())?;
                    (
                        *product_id,
                        MovementType::AdjustmentIn,
                        *quantity,
                        reason.as_str(),
                        None,
                        before,
                        after,
                        None,
                    )
                }
                AdminMovementCommand::AdjustmentOut {
                    product_id,
                    quantity,
                    reason,
                } => {
                    let _meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_free_outflow(*quantity, "adjustment_out")?;
                    (
                        *product_id,
                        MovementType::AdjustmentOut,
                        *quantity,
                        reason.as_str(),
                        None,
                        before,
                        after,
                        None,
                    )
                }
                AdminMovementCommand::QuarantineOut {
                    product_id,
                    quantity,
                    reason,
                } => {
                    let _meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_free_outflow(*quantity, "quarantine_out")?;

                    let inc_id = Uuid::new_v4();
                    sqlx::query(
                        "INSERT INTO stock_incidents (
                        id, product_id, incident_type, status, quantity, remaining_qty,
                        blocking, reason, actor_id
                     ) VALUES (
                        $1, $2, 'QUARANTINE'::stock_incident_type, 'OPEN'::stock_incident_status,
                        $3, $3, FALSE, $4, $5
                     )",
                    )
                    .bind(inc_id)
                    .bind(*product_id)
                    .bind(*quantity)
                    .bind(reason)
                    .bind(actor_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;

                    (
                        *product_id,
                        MovementType::QuarantineOut,
                        *quantity,
                        reason.as_str(),
                        Some(inc_id),
                        before,
                        after,
                        Some(inc_id),
                    )
                }
                AdminMovementCommand::CommittedLoss {
                    product_id,
                    quantity,
                    pool,
                    reservation_id,
                    order_id,
                    reason,
                } => {
                    // Canonical lock order (DAT-02): lock stock_reservations + reservation_items
                    // (or orders for SOLD pool) BEFORE products/inventories to match
                    // consume_on_verified_payment/release_reservation/cancel_paid_order_pre_dispatch.
                    match pool {
                        CommittedPool::Reserved => {
                            let Some(res_id) = *reservation_id else {
                                return Err(InventoryError::InvalidInput(
                                    "reservation_id is required when committed_pool is RESERVED (LOG-06)"
                                        .into(),
                                ));
                            };
                            let res_row = sqlx::query(
                                "SELECT r.status::text AS status, ri.quantity, ri.deficit_qty
                                 FROM stock_reservations r
                                 INNER JOIN reservation_items ri ON ri.reservation_id = r.id
                                 WHERE r.id = $1 AND ri.product_id = $2
                                 FOR UPDATE",
                            )
                            .bind(res_id)
                            .bind(*product_id)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(db_err)?
                            .ok_or_else(|| {
                                InventoryError::NotFound(
                                    "reservation item not found for product".into(),
                                )
                            })?;

                            let res_status: String = res_row.try_get("status").map_err(db_err)?;
                            if res_status != "ACTIVE" && res_status != "RECONCILING" {
                                return Err(InventoryError::Conflict(
                                    "cannot record reserved committed loss on a finalized reservation"
                                        .into(),
                                ));
                            }
                            let item_qty: i32 = res_row.try_get("quantity").map_err(db_err)?;
                            let item_deficit: i32 =
                                res_row.try_get("deficit_qty").map_err(db_err)?;
                            if item_qty - item_deficit < *quantity {
                                return Err(InventoryError::Conflict(
                                    "committed loss quantity exceeds non-deficit reserved item quantity"
                                        .into(),
                                ));
                            }
                        }
                        CommittedPool::Sold => {
                            if reservation_id.is_some() {
                                return Err(InventoryError::InvalidInput(
                                    "reservation_id can only be paired with RESERVED committed pool"
                                        .into(),
                                ));
                            }
                            let Some(ord_id) = *order_id else {
                                return Err(InventoryError::InvalidInput(
                                    "order_id is required when committed_pool is SOLD (LOG-06)"
                                        .into(),
                                ));
                            };
                            let ord_status: Option<String> = sqlx::query_scalar(
                                "SELECT status::text FROM orders WHERE id = $1 FOR UPDATE",
                            )
                            .bind(ord_id)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(db_err)?;
                            let Some(ord_status) = ord_status else {
                                return Err(InventoryError::NotFound("order not found".into()));
                            };
                            if ord_status != "PAID" && ord_status != "PREPARING" {
                                return Err(InventoryError::Conflict(format!(
                                    "cannot record sold committed loss for order in status {ord_status}"
                                )));
                            }
                        }
                    }

                    let _meta = lock_single_sku_product(&mut tx, *product_id).await?;
                    let before = require_existing_balances_for_update(&mut tx, *product_id).await?;
                    let after = before.apply_committed_loss(*quantity, *pool)?;

                    if let Some(res_id) = reservation_id {
                        sqlx::query(
                            "UPDATE reservation_items
                             SET deficit_qty = deficit_qty + $1
                             WHERE reservation_id = $2 AND product_id = $3",
                        )
                        .bind(*quantity)
                        .bind(res_id)
                        .bind(*product_id)
                        .execute(&mut *tx)
                        .await
                        .map_err(db_err)?;
                    }

                    let inc_type = match pool {
                        CommittedPool::Reserved => StockIncidentType::CommittedReservedDeficit,
                        CommittedPool::Sold => StockIncidentType::CommittedSoldDeficit,
                    };
                    let inc_id = Uuid::new_v4();
                    sqlx::query(
                        "INSERT INTO stock_incidents (
                        id, product_id, incident_type, status, quantity, remaining_qty,
                        blocking, reservation_id, order_id, reason, actor_id
                     ) VALUES (
                        $1, $2, $3::stock_incident_type, 'OPEN'::stock_incident_status,
                        $4, $4, TRUE, $5, $6, $7, $8
                     )",
                    )
                    .bind(inc_id)
                    .bind(*product_id)
                    .bind(inc_type.as_str())
                    .bind(*quantity)
                    .bind(reservation_id)
                    .bind(order_id)
                    .bind(reason)
                    .bind(actor_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;

                    (
                        *product_id,
                        MovementType::CommittedLoss,
                        *quantity,
                        reason.as_str(),
                        reservation_id.or(*order_id).or(Some(inc_id)),
                        before,
                        after,
                        Some(inc_id),
                    )
                }
            };

        persist_balances_in_tx(&mut tx, product_id, after).await?;

        let movement_id = insert_movement_in_tx(
            &mut tx,
            product_id,
            movement_type,
            quantity,
            before,
            after,
            "USER",
            Some(actor_id),
            reason,
            reference_id,
            None,
        )
        .await?;

        record_inventory_audit_in_tx(
            &mut tx,
            actor_id,
            &format!("INVENTORY_{}", movement_type.as_str()),
            product_id,
            request_id,
            json!({
                "movement_id": movement_id,
                "movement_type": movement_type.as_str(),
                "quantity": quantity,
                "physical_before": before.physical,
                "physical_after": after.physical,
                "reserved_deficit_after": after.reserved_deficit,
                "sold_deficit_after": after.sold_deficit,
                "incident_id": incident_id,
                "reason": reason,
            }),
        )
        .await?;

        tx.commit().await.map_err(db_err)?;

        Ok(MovementOutcome {
            product_id,
            movement_id,
            movement_type,
            quantity,
            balances: after,
            incident_id,
        })
    }

    async fn transfer_between_skus(
        &self,
        cmd: &TransferBetweenSkusCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<TransferOutcome, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        // DAT-02: Strict global ascending product_id lock order prevents deadlocks under concurrent A<->B transfers.
        let (first_id, second_id) = if cmd.source_product_id < cmd.target_product_id {
            (cmd.source_product_id, cmd.target_product_id)
        } else {
            (cmd.target_product_id, cmd.source_product_id)
        };

        let first_meta = lock_single_sku_product(&mut tx, first_id).await?;
        let second_meta = lock_single_sku_product(&mut tx, second_id).await?;

        let target_meta = if cmd.target_product_id == first_id {
            first_meta
        } else {
            second_meta
        };

        // Ensure target inventory row exists (initialize 0 row if target has never had initial entry)
        sqlx::query(
            "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty)
             VALUES ($1, 0, 0, 0, 0, 0)
             ON CONFLICT (product_id) DO NOTHING",
        )
        .bind(cmd.target_product_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        // Lock inventory rows in the exact same ascending product_id order
        let first_bal = require_existing_balances_for_update(&mut tx, first_id).await?;
        let second_bal = require_existing_balances_for_update(&mut tx, second_id).await?;

        let (source_before, target_before) = if cmd.source_product_id == first_id {
            (first_bal, second_bal)
        } else {
            (second_bal, first_bal)
        };

        let source_after = source_before.apply_free_outflow(cmd.quantity, "transfer_out")?;
        let target_after =
            target_before.apply_transfer_in(cmd.quantity, target_meta.is_unique())?;

        persist_balances_in_tx(&mut tx, cmd.source_product_id, source_after).await?;
        persist_balances_in_tx(&mut tx, cmd.target_product_id, target_after).await?;

        let correlation_id = Uuid::new_v4();
        let source_movement_id = insert_movement_in_tx(
            &mut tx,
            cmd.source_product_id,
            MovementType::TransferOut,
            cmd.quantity,
            source_before,
            source_after,
            "USER",
            Some(actor_id),
            &cmd.reason,
            Some(cmd.target_product_id),
            Some(correlation_id),
        )
        .await?;

        let target_movement_id = insert_movement_in_tx(
            &mut tx,
            cmd.target_product_id,
            MovementType::TransferIn,
            cmd.quantity,
            target_before,
            target_after,
            "USER",
            Some(actor_id),
            &cmd.reason,
            Some(cmd.source_product_id),
            Some(correlation_id),
        )
        .await?;

        record_inventory_audit_in_tx(
            &mut tx,
            actor_id,
            "INVENTORY_SKU_TRANSFER",
            correlation_id,
            request_id,
            json!({
                "correlation_id": correlation_id,
                "source_product_id": cmd.source_product_id,
                "target_product_id": cmd.target_product_id,
                "quantity": cmd.quantity,
                "source_movement_id": source_movement_id,
                "target_movement_id": target_movement_id,
                "reason": cmd.reason,
            }),
        )
        .await?;

        tx.commit().await.map_err(db_err)?;

        Ok(TransferOutcome {
            correlation_id,
            source_movement_id,
            target_movement_id,
            source_product_id: cmd.source_product_id,
            target_product_id: cmd.target_product_id,
            quantity: cmd.quantity,
            source_balances: source_after,
            target_balances: target_after,
        })
    }

    async fn resolve_quarantine(
        &self,
        cmd: &ResolveQuarantineCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<(StockIncidentRecord, MovementOutcome), InventoryError> {
        let incident_id = cmd.incident_id;
        let quantity = cmd.quantity;
        let action = cmd.action;
        let note = cmd.note.as_str();
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let inc_row = sqlx::query(
            "SELECT id, product_id, incident_type::text AS incident_type,
                    status::text AS status, remaining_qty
             FROM stock_incidents
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(incident_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| InventoryError::NotFound("stock incident not found".into()))?;

        let inc_type = StockIncidentType::parse(
            &inc_row
                .try_get::<String, _>("incident_type")
                .map_err(db_err)?,
        )?;
        let inc_status =
            StockIncidentStatus::parse(&inc_row.try_get::<String, _>("status").map_err(db_err)?)?;
        let remaining: i32 = inc_row.try_get("remaining_qty").map_err(db_err)?;
        let product_id: Uuid = inc_row.try_get("product_id").map_err(db_err)?;

        if inc_type != StockIncidentType::Quarantine {
            return Err(InventoryError::Conflict(
                "incident is not a quarantine incident".into(),
            ));
        }
        if inc_status != StockIncidentStatus::Open {
            return Err(InventoryError::Conflict(
                "quarantine incident is already resolved".into(),
            ));
        }
        if quantity > remaining {
            return Err(InventoryError::InvalidInput(format!(
                "resolution quantity ({quantity}) exceeds remaining quarantined units ({remaining})"
            )));
        }

        let meta = lock_single_sku_product(&mut tx, product_id).await?;
        let before = require_existing_balances_for_update(&mut tx, product_id).await?;

        let (movement_type, after) = match action {
            QuarantineResolutionAction::ReturnToStock => (
                MovementType::QuarantineIn,
                before.apply_quarantine_in(quantity, meta.is_unique())?,
            ),
            QuarantineResolutionAction::DeclareLoss => {
                // Physical apt balance was already reduced upon QUARANTINE_OUT; permanent loss records the outcome without double-subtracting.
                (MovementType::Loss, before)
            }
        };

        persist_balances_in_tx(&mut tx, product_id, after).await?;

        let next_remaining = remaining - quantity;
        if next_remaining == 0 {
            sqlx::query(
                "UPDATE stock_incidents
                 SET remaining_qty = 0,
                     status = 'RESOLVED'::stock_incident_status,
                     resolution_note = $1,
                     resolved_by = $2,
                     resolved_at = NOW(),
                     updated_at = NOW()
                 WHERE id = $3",
            )
            .bind(note)
            .bind(actor_id)
            .bind(incident_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query(
                "UPDATE stock_incidents
                 SET remaining_qty = $1,
                     resolution_note = $2,
                     updated_at = NOW()
                 WHERE id = $3",
            )
            .bind(next_remaining)
            .bind(note)
            .bind(incident_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        let movement_id = insert_movement_in_tx(
            &mut tx,
            product_id,
            movement_type,
            quantity,
            before,
            after,
            "USER",
            Some(actor_id),
            note,
            Some(incident_id),
            None,
        )
        .await?;

        record_inventory_audit_in_tx(
            &mut tx,
            actor_id,
            "INVENTORY_QUARANTINE_RESOLVED",
            incident_id,
            request_id,
            json!({
                "incident_id": incident_id,
                "product_id": product_id,
                "movement_id": movement_id,
                "movement_type": movement_type.as_str(),
                "quantity": quantity,
                "remaining_after": next_remaining,
                "note": note,
            }),
        )
        .await?;

        let updated_incident = fetch_incident_in_tx(&mut tx, incident_id)
            .await?
            .ok_or_else(|| InventoryError::Internal("updated incident missing".into()))?;
        tx.commit().await.map_err(db_err)?;

        Ok((
            updated_incident,
            MovementOutcome {
                product_id,
                movement_id,
                movement_type,
                quantity,
                balances: after,
                incident_id: Some(incident_id),
            },
        ))
    }

    async fn reallocate_standard_deficit(
        &self,
        incident_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        note: &str,
        request_id: Option<String>,
    ) -> Result<(StockIncidentRecord, MovementOutcome), InventoryError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        // Read target product/reservation without locking first so we acquire locks
        // in canonical order: stock_reservations -> products/inventories -> stock_incidents.
        let hint_row = sqlx::query(
            "SELECT product_id, reservation_id
             FROM stock_incidents
             WHERE id = $1",
        )
        .bind(incident_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| InventoryError::NotFound("stock incident not found".into()))?;

        let product_id: Uuid = hint_row.try_get("product_id").map_err(db_err)?;
        let reservation_id: Option<Uuid> = hint_row.try_get("reservation_id").map_err(db_err)?;

        if let Some(res_id) = reservation_id {
            sqlx::query("SELECT id FROM stock_reservations WHERE id = $1 FOR UPDATE")
                .bind(res_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
        }

        let meta = lock_single_sku_product(&mut tx, product_id).await?;
        let before = require_existing_balances_for_update(&mut tx, product_id).await?;

        let inc_row = sqlx::query(
            "SELECT id, incident_type::text AS incident_type,
                    status::text AS status, remaining_qty
             FROM stock_incidents
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(incident_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| InventoryError::NotFound("stock incident not found".into()))?;

        let inc_type = StockIncidentType::parse(
            &inc_row
                .try_get::<String, _>("incident_type")
                .map_err(db_err)?,
        )?;
        let inc_status =
            StockIncidentStatus::parse(&inc_row.try_get::<String, _>("status").map_err(db_err)?)?;
        let remaining: i32 = inc_row.try_get("remaining_qty").map_err(db_err)?;

        let pool = match inc_type {
            StockIncidentType::CommittedReservedDeficit => CommittedPool::Reserved,
            StockIncidentType::CommittedSoldDeficit => CommittedPool::Sold,
            StockIncidentType::Quarantine => {
                return Err(InventoryError::Conflict(
                    "quarantine incidents cannot use deficit reallocation".into(),
                ));
            }
        };

        if inc_status != StockIncidentStatus::Open {
            return Err(InventoryError::Conflict(
                "deficit incident is already resolved".into(),
            ));
        }
        if quantity > remaining {
            return Err(InventoryError::InvalidInput(format!(
                "reallocation quantity ({quantity}) exceeds remaining deficit ({remaining})"
            )));
        }

        let after = before.apply_reallocate_deficit(quantity, pool, meta.is_unique())?;

        if let Some(res_id) = reservation_id
            && pool == CommittedPool::Reserved
        {
            sqlx::query(
                "UPDATE reservation_items
                 SET deficit_qty = GREATEST(deficit_qty - $1, 0)
                 WHERE reservation_id = $2 AND product_id = $3",
            )
            .bind(quantity)
            .bind(res_id)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        persist_balances_in_tx(&mut tx, product_id, after).await?;

        let next_remaining = remaining - quantity;
        if next_remaining == 0 {
            sqlx::query(
                "UPDATE stock_incidents
                 SET remaining_qty = 0,
                     status = 'RESOLVED'::stock_incident_status,
                     blocking = FALSE,
                     resolution_note = $1,
                     resolved_by = $2,
                     resolved_at = NOW(),
                     updated_at = NOW()
                 WHERE id = $3",
            )
            .bind(note)
            .bind(actor_id)
            .bind(incident_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query(
                "UPDATE stock_incidents
                 SET remaining_qty = $1,
                     resolution_note = $2,
                     updated_at = NOW()
                 WHERE id = $3",
            )
            .bind(next_remaining)
            .bind(note)
            .bind(incident_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        let movement_id = insert_movement_in_tx(
            &mut tx,
            product_id,
            MovementType::DeficitReallocated,
            quantity,
            before,
            after,
            "USER",
            Some(actor_id),
            note,
            Some(incident_id),
            None,
        )
        .await?;

        record_inventory_audit_in_tx(
            &mut tx,
            actor_id,
            "INVENTORY_DEFICIT_REALLOCATED",
            incident_id,
            request_id,
            json!({
                "incident_id": incident_id,
                "product_id": product_id,
                "movement_id": movement_id,
                "quantity": quantity,
                "remaining_after": next_remaining,
                "note": note,
            }),
        )
        .await?;

        let updated_incident = fetch_incident_in_tx(&mut tx, incident_id)
            .await?
            .ok_or_else(|| InventoryError::Internal("updated incident missing".into()))?;
        tx.commit().await.map_err(db_err)?;

        Ok((
            updated_incident,
            MovementOutcome {
                product_id,
                movement_id,
                movement_type: MovementType::DeficitReallocated,
                quantity,
                balances: after,
                incident_id: Some(incident_id),
            },
        ))
    }

    async fn list_admin_balances(
        &self,
        query: Option<&str>,
    ) -> Result<Vec<AdminInventoryBalanceItem>, InventoryError> {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            "SELECT p.id, p.sku, p.commercial_name, p.modality::text AS modality,
                    p.status::text AS status,
                    (i.product_id IS NOT NULL) AS has_initial_entry,
                    COALESCE(i.physical_qty, 0) AS physical_qty,
                    COALESCE(i.reserved_qty, 0) AS reserved_qty,
                    COALESCE(i.sold_qty, 0) AS sold_qty,
                    COALESCE(i.reserved_deficit_qty, 0) AS reserved_deficit_qty,
                    COALESCE(i.sold_deficit_qty, 0) AS sold_deficit_qty,
                    COALESCE(oi.open_incidents_count, 0)::bigint AS open_incidents_count
             FROM products p
             LEFT JOIN inventories i ON i.product_id = p.id
             LEFT JOIN (
                 SELECT product_id, COUNT(*)::bigint AS open_incidents_count
                 FROM stock_incidents
                 WHERE status = 'OPEN'::stock_incident_status
                 GROUP BY product_id
             ) oi ON oi.product_id = p.id
             WHERE p.modality <> 'KIT'::product_modality",
        );

        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            let pattern = format!("%{q}%");
            qb.push(" AND (p.commercial_name ILIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" OR p.sku ILIKE ");
            qb.push_bind(pattern);
            qb.push(")");
        }

        qb.push(" ORDER BY open_incidents_count DESC, p.commercial_name ASC LIMIT 500");

        let rows = qb.build().fetch_all(&self.pool).await.map_err(db_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let balances = InventoryBalances::new(
                row.try_get("physical_qty").map_err(db_err)?,
                row.try_get("reserved_qty").map_err(db_err)?,
                row.try_get("sold_qty").map_err(db_err)?,
                row.try_get("reserved_deficit_qty").map_err(db_err)?,
                row.try_get("sold_deficit_qty").map_err(db_err)?,
            )?;
            out.push(AdminInventoryBalanceItem {
                product_id: row.try_get("id").map_err(db_err)?,
                sku: row.try_get("sku").map_err(db_err)?,
                commercial_name: row.try_get("commercial_name").map_err(db_err)?,
                modality: row.try_get("modality").map_err(db_err)?,
                status: row.try_get("status").map_err(db_err)?,
                has_initial_entry: row.try_get("has_initial_entry").map_err(db_err)?,
                available_qty: balances.available(),
                balances,
                open_incidents_count: row.try_get("open_incidents_count").map_err(db_err)?,
            });
        }
        Ok(out)
    }

    async fn list_movements(
        &self,
        filter: &MovementListFilter,
    ) -> Result<PaginatedMovements, InventoryError> {
        let page = filter.page.max(1);
        let page_size = filter.page_size.clamp(1, 100);
        let offset = i64::from(page - 1) * i64::from(page_size);

        let mut count_qb: QueryBuilder<Postgres> =
            QueryBuilder::new("SELECT COUNT(*) FROM inventory_movements m WHERE 1=1");
        apply_movement_filters(&mut count_qb, filter);
        let total: i64 = count_qb
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(db_err)?;

        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            "SELECT m.id, m.product_id, p.sku AS product_sku, p.commercial_name AS product_name,
                    m.movement_type::text AS movement_type, m.quantity,
                    m.physical_before, m.physical_after,
                    m.reserved_before, m.reserved_after,
                    m.sold_before, m.sold_after,
                    m.reserved_deficit_before, m.reserved_deficit_after,
                    m.sold_deficit_before, m.sold_deficit_after,
                    m.actor_type, m.actor_id, m.reason, m.reference_id, m.correlation_id,
                    m.created_at
             FROM inventory_movements m
             INNER JOIN products p ON p.id = m.product_id
             WHERE 1=1",
        );
        apply_movement_filters(&mut qb, filter);
        qb.push(" ORDER BY m.created_at DESC, m.id DESC LIMIT ");
        qb.push_bind(i64::from(page_size));
        qb.push(" OFFSET ");
        qb.push_bind(offset);

        let rows = qb.build().fetch_all(&self.pool).await.map_err(db_err)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let mt_raw: String = row.try_get("movement_type").map_err(db_err)?;
            let balances_before = InventoryBalances::new(
                row.try_get("physical_before").map_err(db_err)?,
                row.try_get("reserved_before").map_err(db_err)?,
                row.try_get("sold_before").map_err(db_err)?,
                row.try_get("reserved_deficit_before").map_err(db_err)?,
                row.try_get("sold_deficit_before").map_err(db_err)?,
            )?;
            let balances_after = InventoryBalances::new(
                row.try_get("physical_after").map_err(db_err)?,
                row.try_get("reserved_after").map_err(db_err)?,
                row.try_get("sold_after").map_err(db_err)?,
                row.try_get("reserved_deficit_after").map_err(db_err)?,
                row.try_get("sold_deficit_after").map_err(db_err)?,
            )?;
            items.push(InventoryMovementRecord {
                id: row.try_get("id").map_err(db_err)?,
                product_id: row.try_get("product_id").map_err(db_err)?,
                product_sku: row.try_get("product_sku").map_err(db_err)?,
                product_name: row.try_get("product_name").map_err(db_err)?,
                movement_type: MovementType::parse(&mt_raw)?,
                quantity: row.try_get("quantity").map_err(db_err)?,
                balances_before,
                balances_after,
                actor_type: row.try_get("actor_type").map_err(db_err)?,
                actor_id: row.try_get("actor_id").map_err(db_err)?,
                reason: row.try_get("reason").map_err(db_err)?,
                reference_id: row.try_get("reference_id").map_err(db_err)?,
                correlation_id: row.try_get("correlation_id").map_err(db_err)?,
                created_at: row.try_get("created_at").map_err(db_err)?,
            });
        }

        Ok(PaginatedMovements {
            items,
            total,
            page,
            page_size,
        })
    }

    async fn list_incidents(
        &self,
        status: Option<StockIncidentStatus>,
        product_id: Option<Uuid>,
    ) -> Result<Vec<StockIncidentRecord>, InventoryError> {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(INCIDENT_SELECT_BASE);
        qb.push(" WHERE 1=1");
        if let Some(st) = status {
            qb.push(" AND si.status = ");
            qb.push_bind(st.as_str().to_string());
            qb.push("::stock_incident_status");
        }
        if let Some(pid) = product_id {
            qb.push(" AND si.product_id = ");
            qb.push_bind(pid);
        }
        qb.push(" ORDER BY si.blocking DESC, si.created_at DESC, si.id DESC LIMIT 200");

        let rows = qb.build().fetch_all(&self.pool).await.map_err(db_err)?;
        rows.iter().map(map_incident_row).collect()
    }

    async fn get_settings(&self) -> Result<InventorySettings, InventoryError> {
        let row = sqlx::query(
            "SELECT reservation_ttl_minutes, updated_by, updated_at
             FROM inventory_settings
             WHERE id = TRUE",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(InventorySettings {
            reservation_ttl_minutes: row.try_get("reservation_ttl_minutes").map_err(db_err)?,
            updated_by: row.try_get("updated_by").map_err(db_err)?,
            updated_at: row.try_get("updated_at").map_err(db_err)?,
        })
    }

    async fn update_settings(
        &self,
        reservation_ttl_minutes: i32,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<InventorySettings, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let prev_ttl: i32 = sqlx::query_scalar(
            "SELECT reservation_ttl_minutes FROM inventory_settings WHERE id = TRUE FOR UPDATE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let row = sqlx::query(
            "UPDATE inventory_settings
             SET reservation_ttl_minutes = $1,
                 updated_by = $2,
                 updated_at = NOW()
             WHERE id = TRUE
             RETURNING reservation_ttl_minutes, updated_by, updated_at",
        )
        .bind(reservation_ttl_minutes)
        .bind(actor_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "INVENTORY_SETTINGS_UPDATED",
            "inventory_settings",
            "global",
        )
        .map_err(|e| InventoryError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "previous_reservation_ttl_minutes": prev_ttl,
            "new_reservation_ttl_minutes": reservation_ttl_minutes,
        }))
        .map_err(|e| InventoryError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| InventoryError::Internal(e.to_string()))?;

        tx.commit().await.map_err(db_err)?;

        Ok(InventorySettings {
            reservation_ttl_minutes: row.try_get("reservation_ttl_minutes").map_err(db_err)?,
            updated_by: row.try_get("updated_by").map_err(db_err)?,
            updated_at: row.try_get("updated_at").map_err(db_err)?,
        })
    }

    async fn get_single_balance(
        &self,
        product_id: Uuid,
    ) -> Result<Option<StockBalance>, InventoryError> {
        let row = sqlx::query(
            "SELECT physical_qty, reserved_qty, sold_qty
             FROM inventories
             WHERE product_id = $1",
        )
        .bind(product_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;

        row.map(|r| {
            StockBalance::new(
                r.try_get("physical_qty").map_err(db_err)?,
                r.try_get("reserved_qty").map_err(db_err)?,
                r.try_get("sold_qty").map_err(db_err)?,
            )
        })
        .transpose()
    }

    async fn get_product_availability(
        &self,
        product_id: Uuid,
    ) -> Result<Option<ProductAvailabilitySnapshot>, InventoryError> {
        let mut map = self.list_availabilities(&[product_id]).await?;
        Ok(map.remove(&product_id))
    }

    async fn list_availabilities(
        &self,
        product_ids: &[Uuid],
    ) -> Result<HashMap<Uuid, ProductAvailabilitySnapshot>, InventoryError> {
        if product_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let product_rows = sqlx::query(
            "SELECT p.id, p.modality::text AS modality, p.status::text AS status,
                    (i.product_id IS NOT NULL) AS has_inventory,
                    COALESCE(i.physical_qty, 0) AS physical_qty,
                    COALESCE(i.reserved_qty, 0) AS reserved_qty,
                    COALESCE(i.sold_qty, 0) AS sold_qty
             FROM products p
             LEFT JOIN inventories i ON i.product_id = p.id
             WHERE p.id = ANY($1)",
        )
        .bind(product_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let mut kit_ids = Vec::new();
        let mut result = HashMap::with_capacity(product_rows.len());

        for row in &product_rows {
            let id: Uuid = row.try_get("id").map_err(db_err)?;
            let modality: String = row.try_get("modality").map_err(db_err)?;
            let status: String = row.try_get("status").map_err(db_err)?;

            if modality == "KIT" {
                if status == "ACTIVE" {
                    kit_ids.push(id);
                } else {
                    result.insert(
                        id,
                        ProductAvailabilitySnapshot {
                            product_id: id,
                            available_qty: 0,
                            public_availability: PublicAvailability::OutOfStock,
                            stock_balance: None,
                        },
                    );
                }
                continue;
            }

            let has_inventory: bool = row.try_get("has_inventory").map_err(db_err)?;
            let stock_balance = if has_inventory {
                Some(StockBalance::new(
                    row.try_get("physical_qty").map_err(db_err)?,
                    row.try_get("reserved_qty").map_err(db_err)?,
                    row.try_get("sold_qty").map_err(db_err)?,
                )?)
            } else {
                None
            };

            let available_qty = if status == "ACTIVE" {
                stock_balance.map_or(0, StockBalance::available)
            } else {
                0
            };

            result.insert(
                id,
                ProductAvailabilitySnapshot {
                    product_id: id,
                    available_qty,
                    public_availability: PublicAvailability::from_single(
                        available_qty,
                        modality == "UNIQUE",
                    ),
                    stock_balance,
                },
            );
        }

        if !kit_ids.is_empty() {
            let component_rows = sqlx::query(
                "SELECT kc.kit_id, kc.quantity,
                        c.status::text AS component_status,
                        COALESCE(i.physical_qty - i.reserved_qty - i.sold_qty, 0) AS component_available
                 FROM kit_components kc
                 INNER JOIN products c ON c.id = kc.component_id
                 LEFT JOIN inventories i ON i.product_id = c.id
                 WHERE kc.kit_id = ANY($1)",
            )
            .bind(&kit_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;

            let mut by_kit: HashMap<Uuid, Vec<(i32, i32, bool)>> = HashMap::new();
            for row in component_rows {
                let kit_id: Uuid = row.try_get("kit_id").map_err(db_err)?;
                let required_qty: i32 = row.try_get("quantity").map_err(db_err)?;
                let comp_status: String = row.try_get("component_status").map_err(db_err)?;
                let comp_available: i32 = row.try_get("component_available").map_err(db_err)?;
                by_kit.entry(kit_id).or_default().push((
                    comp_available,
                    required_qty,
                    comp_status == "ACTIVE",
                ));
            }

            for kit_id in kit_ids {
                let comps = by_kit.get(&kit_id).map(Vec::as_slice).unwrap_or(&[]);
                let available_qty = derive_kit_availability(comps);
                result.insert(
                    kit_id,
                    ProductAvailabilitySnapshot {
                        product_id: kit_id,
                        available_qty,
                        public_availability: PublicAvailability::from_kit(available_qty),
                        stock_balance: None,
                    },
                );
            }
        }

        Ok(result)
    }
}

const INCIDENT_SELECT_BASE: &str = "
    SELECT si.id, si.product_id, p.sku AS product_sku, p.commercial_name AS product_name,
           p.modality::text AS product_modality,
           si.incident_type::text AS incident_type,
           si.status::text AS status,
           si.quantity, si.remaining_qty, si.blocking,
           si.reservation_id, si.order_id, si.reason, si.resolution_note,
           si.actor_id, si.resolved_by, si.created_at, si.updated_at, si.resolved_at
    FROM stock_incidents si
    INNER JOIN products p ON p.id = si.product_id
";

async fn lock_single_sku_product(
    tx: &mut Transaction<'_, Postgres>,
    product_id: Uuid,
) -> Result<LockedProductMeta, InventoryError> {
    let row = sqlx::query(
        "SELECT modality::text AS modality, status::text AS status
         FROM products
         WHERE id = $1
         FOR UPDATE",
    )
    .bind(product_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?
    .ok_or_else(|| InventoryError::NotFound("product not found".into()))?;

    let meta = LockedProductMeta {
        modality: row.try_get("modality").map_err(db_err)?,
        status: row.try_get("status").map_err(db_err)?,
    };

    if meta.modality == "KIT" {
        return Err(InventoryError::KitHasNoOwnStock);
    }
    if meta.status == "ARCHIVED" {
        return Err(InventoryError::Conflict(
            "cannot modify inventory for an ARCHIVED product".into(),
        ));
    }

    Ok(meta)
}

async fn require_existing_balances_for_update(
    tx: &mut Transaction<'_, Postgres>,
    product_id: Uuid,
) -> Result<InventoryBalances, InventoryError> {
    let row = sqlx::query(
        "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
         FROM inventories
         WHERE product_id = $1
         FOR UPDATE",
    )
    .bind(product_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?
    .ok_or_else(|| {
        InventoryError::Conflict(
            "product has no inventory record yet; register INITIAL_ENTRY first".into(),
        )
    })?;

    InventoryBalances::new(
        row.try_get("physical_qty").map_err(db_err)?,
        row.try_get("reserved_qty").map_err(db_err)?,
        row.try_get("sold_qty").map_err(db_err)?,
        row.try_get("reserved_deficit_qty").map_err(db_err)?,
        row.try_get("sold_deficit_qty").map_err(db_err)?,
    )
}

async fn persist_balances_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    product_id: Uuid,
    balances: InventoryBalances,
) -> Result<(), InventoryError> {
    sqlx::query(
        "UPDATE inventories
         SET physical_qty = $1,
             reserved_qty = $2,
             sold_qty = $3,
             reserved_deficit_qty = $4,
             sold_deficit_qty = $5,
             updated_at = NOW()
         WHERE product_id = $6",
    )
    .bind(balances.physical)
    .bind(balances.reserved)
    .bind(balances.sold)
    .bind(balances.reserved_deficit)
    .bind(balances.sold_deficit)
    .bind(product_id)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn insert_movement_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    product_id: Uuid,
    movement_type: MovementType,
    quantity: i32,
    before: InventoryBalances,
    after: InventoryBalances,
    actor_type: &str,
    actor_id: Option<Uuid>,
    reason: &str,
    reference_id: Option<Uuid>,
    correlation_id: Option<Uuid>,
) -> Result<Uuid, InventoryError> {
    let movement_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO inventory_movements (
            id, product_id, movement_type, quantity,
            physical_before, physical_after,
            reserved_before, reserved_after,
            sold_before, sold_after,
            reserved_deficit_before, reserved_deficit_after,
            sold_deficit_before, sold_deficit_after,
            actor_type, actor_id, reason, reference_id, correlation_id
         ) VALUES (
            $1, $2, $3::inventory_movement_type, $4,
            $5, $6, $7, $8, $9, $10, $11, $12, $13, $14,
            $15, $16, $17, $18, $19
         )",
    )
    .bind(movement_id)
    .bind(product_id)
    .bind(movement_type.as_str())
    .bind(quantity)
    .bind(before.physical)
    .bind(after.physical)
    .bind(before.reserved)
    .bind(after.reserved)
    .bind(before.sold)
    .bind(after.sold)
    .bind(before.reserved_deficit)
    .bind(after.reserved_deficit)
    .bind(before.sold_deficit)
    .bind(after.sold_deficit)
    .bind(actor_type)
    .bind(actor_id)
    .bind(reason)
    .bind(reference_id)
    .bind(correlation_id)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;

    Ok(movement_id)
}

async fn record_inventory_audit_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    actor_id: Uuid,
    operation: &str,
    resource_id: Uuid,
    request_id: Option<String>,
    metadata: serde_json::Value,
) -> Result<(), InventoryError> {
    let audit_entry = AuditEntry::new(
        AuditActor::User(actor_id),
        operation,
        "inventory",
        resource_id.to_string(),
    )
    .map_err(|e| InventoryError::Internal(e.to_string()))?
    .with_request_id(request_id)
    .with_metadata(metadata)
    .map_err(|e| InventoryError::Internal(e.to_string()))?;

    PgBusinessAuditWriter::record_in_tx(tx, &audit_entry)
        .await
        .map_err(|e| InventoryError::Internal(e.to_string()))?;
    Ok(())
}

async fn fetch_incident_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    incident_id: Uuid,
) -> Result<Option<StockIncidentRecord>, InventoryError> {
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(INCIDENT_SELECT_BASE);
    qb.push(" WHERE si.id = ");
    qb.push_bind(incident_id);
    let row = qb.build().fetch_optional(&mut **tx).await.map_err(db_err)?;
    row.as_ref().map(map_incident_row).transpose()
}

fn map_incident_row(row: &sqlx::postgres::PgRow) -> Result<StockIncidentRecord, InventoryError> {
    let type_raw: String = row.try_get("incident_type").map_err(db_err)?;
    let status_raw: String = row.try_get("status").map_err(db_err)?;
    Ok(StockIncidentRecord {
        id: row.try_get("id").map_err(db_err)?,
        product_id: row.try_get("product_id").map_err(db_err)?,
        product_sku: row.try_get("product_sku").map_err(db_err)?,
        product_name: row.try_get("product_name").map_err(db_err)?,
        product_modality: row.try_get("product_modality").map_err(db_err)?,
        incident_type: StockIncidentType::parse(&type_raw)?,
        status: StockIncidentStatus::parse(&status_raw)?,
        quantity: row.try_get("quantity").map_err(db_err)?,
        remaining_qty: row.try_get("remaining_qty").map_err(db_err)?,
        blocking: row.try_get("blocking").map_err(db_err)?,
        reservation_id: row.try_get("reservation_id").map_err(db_err)?,
        order_id: row.try_get("order_id").map_err(db_err)?,
        reason: row.try_get("reason").map_err(db_err)?,
        resolution_note: row.try_get("resolution_note").map_err(db_err)?,
        actor_id: row.try_get("actor_id").map_err(db_err)?,
        resolved_by: row.try_get("resolved_by").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
        updated_at: row.try_get("updated_at").map_err(db_err)?,
        resolved_at: row.try_get("resolved_at").map_err(db_err)?,
    })
}

fn apply_movement_filters(qb: &mut QueryBuilder<Postgres>, filter: &MovementListFilter) {
    if let Some(pid) = filter.product_id {
        qb.push(" AND m.product_id = ");
        qb.push_bind(pid);
    }
    if let Some(mt) = filter.movement_type {
        qb.push(" AND m.movement_type = ");
        qb.push_bind(mt.as_str().to_string());
        qb.push("::inventory_movement_type");
    }
}

fn db_err(err: sqlx::Error) -> InventoryError {
    InventoryError::Internal(err.to_string())
}
