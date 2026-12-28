use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::inventory::{
    adapters::outbound::pg_repository::insert_movement_in_tx,
    application::reservation_service::{
        ReservationActor, ReservationRepository, ReserveForOrderCommand,
    },
    domain::{
        InventoryError,
        operations::{InventoryBalances, MovementType},
        reservation::{
            ReleaseTarget, ReservationItem, ReservationStatus, StockReservation, UncertaintyAlerts,
            compute_next_reconcile_delay, consolidate_sku_demand, evaluate_uncertainty_alerts,
        },
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

const MAX_TX_RETRIES: usize = 3;

#[derive(Debug, Clone)]
pub struct PgReservationRepository {
    pool: PgPool,
}

enum TxError {
    Db(sqlx::Error),
    Domain(InventoryError),
}

impl PgReservationRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn reserve_for_order_once(
        &self,
        cmd: &ReserveForOrderCommand,
        request_hash: &str,
    ) -> Result<StockReservation, TxError> {
        let mut tx = self.pool.begin().await.map_err(TxError::Db)?;

        // 1. Idempotency check (DAT-03)
        if let Some(existing) = fetch_by_idempotency_key_in_tx(&mut tx, &cmd.idempotency_key)
            .await
            .map_err(TxError::Domain)?
        {
            if existing.request_hash != request_hash {
                return Err(TxError::Domain(InventoryError::Conflict(
                    "idempotency_key was already used with a different reservation payload".into(),
                )));
            }
            tx.commit().await.map_err(TxError::Db)?;
            return Ok(existing);
        }

        // 2. Resolve requested products & expand active KITs into single-SKU demands
        let req_ids: Vec<Uuid> = cmd.requested_lines.iter().map(|l| l.product_id).collect();
        let prod_rows = sqlx::query(
            "SELECT id, modality::text AS modality, status::text AS status
             FROM products
             WHERE id = ANY($1)",
        )
        .bind(&req_ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(TxError::Db)?;

        let mut prod_meta: HashMap<Uuid, (String, String)> = HashMap::new();
        for row in prod_rows {
            let id: Uuid = row.try_get("id").map_err(TxError::Db)?;
            let modality: String = row.try_get("modality").map_err(TxError::Db)?;
            let status: String = row.try_get("status").map_err(TxError::Db)?;
            prod_meta.insert(id, (modality, status));
        }

        let mut kit_ids = Vec::new();
        for line in &cmd.requested_lines {
            let Some((modality, status)) = prod_meta.get(&line.product_id) else {
                return Err(TxError::Domain(InventoryError::NotFound(format!(
                    "product {} not found",
                    line.product_id
                ))));
            };
            if status != "ACTIVE" {
                return Err(TxError::Domain(InventoryError::Conflict(format!(
                    "product {} is not ACTIVE and cannot be reserved",
                    line.product_id
                ))));
            }
            if modality == "KIT" {
                kit_ids.push(line.product_id);
            }
        }

        let mut kit_comp_map: HashMap<Uuid, Vec<(Uuid, i32, String, String)>> = HashMap::new();
        if !kit_ids.is_empty() {
            let comp_rows = sqlx::query(
                "SELECT kc.kit_id, kc.component_id, kc.quantity,
                        cp.modality::text AS component_modality,
                        cp.status::text AS component_status
                 FROM kit_components kc
                 INNER JOIN products cp ON cp.id = kc.component_id
                 WHERE kc.kit_id = ANY($1)",
            )
            .bind(&kit_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(TxError::Db)?;

            for row in comp_rows {
                let kit_id: Uuid = row.try_get("kit_id").map_err(TxError::Db)?;
                let comp_id: Uuid = row.try_get("component_id").map_err(TxError::Db)?;
                let qty: i32 = row.try_get("quantity").map_err(TxError::Db)?;
                let comp_mod: String = row.try_get("component_modality").map_err(TxError::Db)?;
                let comp_status: String = row.try_get("component_status").map_err(TxError::Db)?;
                kit_comp_map
                    .entry(kit_id)
                    .or_default()
                    .push((comp_id, qty, comp_mod, comp_status));
            }
        }

        let mut expanded_lines: Vec<(Uuid, i32, bool)> = Vec::new();
        for line in &cmd.requested_lines {
            let (modality, _) = &prod_meta[&line.product_id];
            if modality == "KIT" {
                let Some(components) = kit_comp_map.get(&line.product_id) else {
                    return Err(TxError::Domain(InventoryError::Conflict(format!(
                        "kit {} has no components configured",
                        line.product_id
                    ))));
                };
                if components.is_empty() {
                    return Err(TxError::Domain(InventoryError::Conflict(format!(
                        "kit {} has no components configured",
                        line.product_id
                    ))));
                }
                for (comp_id, comp_qty, comp_mod, comp_status) in components {
                    if comp_status != "ACTIVE" {
                        return Err(TxError::Domain(InventoryError::Conflict(format!(
                            "kit {} contains inactive component {}",
                            line.product_id, comp_id
                        ))));
                    }
                    let total_comp_qty = line.quantity.checked_mul(*comp_qty).ok_or_else(|| {
                        TxError::Domain(InventoryError::InvalidInput(
                            "kit component demand overflow".into(),
                        ))
                    })?;
                    expanded_lines.push((*comp_id, total_comp_qty, comp_mod == "UNIQUE"));
                }
            } else {
                expanded_lines.push((line.product_id, line.quantity, modality == "UNIQUE"));
            }
        }

        // Consolidates duplicate SKUs (e.g. standalone + kit component) and sorts ascending by product_id (DAT-02).
        let demands = consolidate_sku_demand(&expanded_lines).map_err(TxError::Domain)?;

        // 3. Lock inventories in strict global ascending product_id order (prevents deadlocks!)
        let mut locked_balances: Vec<(Uuid, i32, InventoryBalances, InventoryBalances)> =
            Vec::with_capacity(demands.len());
        for demand in &demands {
            let inv_row = sqlx::query(
                "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
                 FROM inventories
                 WHERE product_id = $1
                 FOR UPDATE",
            )
            .bind(demand.product_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(TxError::Db)?
            .ok_or_else(|| {
                TxError::Domain(InventoryError::Conflict(format!(
                    "product {} has no available stock",
                    demand.product_id
                )))
            })?;

            let before = InventoryBalances::new(
                inv_row.try_get("physical_qty").map_err(TxError::Db)?,
                inv_row.try_get("reserved_qty").map_err(TxError::Db)?,
                inv_row.try_get("sold_qty").map_err(TxError::Db)?,
                inv_row
                    .try_get("reserved_deficit_qty")
                    .map_err(TxError::Db)?,
                inv_row.try_get("sold_deficit_qty").map_err(TxError::Db)?,
            )
            .map_err(TxError::Domain)?;

            let after = match before.apply_reserve(demand.quantity) {
                Ok(after) => after,
                Err(err) => {
                    // If a concurrent request with the SAME idempotency_key just committed
                    // while we waited on FOR UPDATE (e.g. double-click on a UNIQUE plant),
                    // return the existing reservation idempotently instead of failing with stock conflict.
                    if let Some(existing) =
                        fetch_by_idempotency_key_in_tx(&mut tx, &cmd.idempotency_key)
                            .await
                            .map_err(TxError::Domain)?
                    {
                        if existing.request_hash != request_hash {
                            return Err(TxError::Domain(InventoryError::Conflict(
                                "idempotency_key was already used with a different reservation payload"
                                    .into(),
                            )));
                        }
                        tx.commit().await.map_err(TxError::Db)?;
                        return Ok(existing);
                    }
                    return Err(TxError::Domain(err));
                }
            };
            locked_balances.push((demand.product_id, demand.quantity, before, after));
        }

        // 4. Read configured reservation TTL (DOM-08)
        let ttl_minutes: i32 = sqlx::query_scalar(
            "SELECT reservation_ttl_minutes FROM inventory_settings WHERE id = TRUE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(TxError::Db)?;

        let reservation_id = Uuid::new_v4();
        let expires_at = cmd.now + Duration::minutes(i64::from(ttl_minutes));

        // 5. Insert stock_reservations (enforces single open reservation per customer via partial unique index)
        sqlx::query(
            "INSERT INTO stock_reservations (
                id, customer_id, order_id, idempotency_key, request_hash,
                status, version, expires_at, created_at, updated_at
             ) VALUES (
                $1, $2, $3, $4, $5,
                'ACTIVE'::reservation_status, 1, $6, $7, $7
             )",
        )
        .bind(reservation_id)
        .bind(cmd.customer_id)
        .bind(cmd.order_id)
        .bind(&cmd.idempotency_key)
        .bind(request_hash)
        .bind(expires_at)
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxError::Db)?;

        // 6. Insert reservation_items, update inventories, record RESERVE movements
        for (product_id, quantity, before, after) in locked_balances {
            sqlx::query(
                "INSERT INTO reservation_items (reservation_id, product_id, quantity, deficit_qty)
                 VALUES ($1, $2, $3, 0)",
            )
            .bind(reservation_id)
            .bind(product_id)
            .bind(quantity)
            .execute(&mut *tx)
            .await
            .map_err(TxError::Db)?;

            sqlx::query(
                "UPDATE inventories
                 SET reserved_qty = $1, updated_at = NOW()
                 WHERE product_id = $2",
            )
            .bind(after.reserved)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(TxError::Db)?;

            insert_movement_in_tx(
                &mut tx,
                product_id,
                MovementType::Reserve,
                quantity,
                before,
                after,
                "USER",
                Some(cmd.customer_id),
                "Reserva transacional de checkout",
                Some(reservation_id),
                Some(cmd.order_id),
            )
            .await
            .map_err(TxError::Domain)?;
        }

        let audit = AuditEntry::new(
            AuditActor::User(cmd.customer_id),
            "STOCK_RESERVED",
            "stock_reservation",
            reservation_id.to_string(),
        )
        .map_err(|e| TxError::Domain(InventoryError::Internal(e.to_string())))?
        .with_request_id(cmd.request_id.clone())
        .with_metadata(json!({
            "order_id": cmd.order_id,
            "expires_at": expires_at,
            "sku_count": demands.len(),
        }))
        .map_err(|e| TxError::Domain(InventoryError::Internal(e.to_string())))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| TxError::Domain(InventoryError::Internal(e.to_string())))?;

        let created = fetch_reservation_in_tx(&mut tx, reservation_id)
            .await
            .map_err(TxError::Domain)?
            .ok_or_else(|| {
                TxError::Domain(InventoryError::Internal(
                    "created reservation missing".into(),
                ))
            })?;

        tx.commit().await.map_err(TxError::Db)?;
        Ok(created)
    }
}

impl ReservationRepository for PgReservationRepository {
    async fn reserve_for_order(
        &self,
        cmd: &ReserveForOrderCommand,
        request_hash: &str,
    ) -> Result<StockReservation, InventoryError> {
        let mut last_err: Option<InventoryError> = None;

        for _attempt in 0..MAX_TX_RETRIES {
            match self.reserve_for_order_once(cmd, request_hash).await {
                Ok(res) => return Ok(res),
                Err(TxError::Domain(err)) => return Err(err),
                Err(TxError::Db(err)) => {
                    if let Some(db_err) = err.as_database_error() {
                        let code = db_err.code().unwrap_or_default();
                        // Retry bounded deadlock / serialization conflicts (DAT-02)
                        if code == "40P01" || code == "40001" {
                            last_err = Some(InventoryError::Conflict(format!(
                                "concurrent reservation conflict ({code})"
                            )));
                            continue;
                        }
                        if code == "23505" {
                            // Always check idempotency_key first: PostgreSQL may fire
                            // uq_stock_reservations_open_customer or order_id unique index
                            // before idempotency_key when two identical requests race.
                            let mut tx = self.pool.begin().await.map_err(map_db_err)?;
                            if let Some(existing) =
                                fetch_by_idempotency_key_in_tx(&mut tx, &cmd.idempotency_key)
                                    .await?
                            {
                                tx.commit().await.map_err(map_db_err)?;
                                if existing.request_hash != request_hash {
                                    return Err(InventoryError::Conflict(
                                        "idempotency_key already used with a different payload"
                                            .into(),
                                    ));
                                }
                                return Ok(existing);
                            }
                            tx.rollback().await.map_err(map_db_err)?;

                            let constraint = db_err.constraint().unwrap_or_default();
                            if constraint == "uq_stock_reservations_open_customer" {
                                return Err(InventoryError::Conflict(
                                    "customer already has an open reservation (ACTIVE or RECONCILING)"
                                        .into(),
                                ));
                            }
                            return Err(InventoryError::Conflict(format!(
                                "unique reservation constraint violated: {constraint}"
                            )));
                        }
                    }
                    return Err(InventoryError::Internal(err.to_string()));
                }
            }
        }

        Err(last_err.unwrap_or_else(|| {
            InventoryError::Conflict("reservation failed after concurrency retries".into())
        }))
    }

    async fn mark_reconciling(
        &self,
        reservation_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<StockReservation, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_reservation_for_update_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::NotFound("reservation not found".into()))?;

        if current.status == ReservationStatus::Reconciling {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(current);
        }
        if !current
            .status
            .can_transition_to(ReservationStatus::Reconciling)
        {
            return Err(InventoryError::Conflict(format!(
                "cannot mark reservation RECONCILING from status {}",
                current.status.as_str()
            )));
        }

        sqlx::query(
            "UPDATE stock_reservations
             SET status = 'RECONCILING'::reservation_status,
                 version = version + 1,
                 reconciliation_started_at = COALESCE(reconciliation_started_at, $1),
                 next_reconcile_at = COALESCE(next_reconcile_at, $1),
                 updated_at = $1
             WHERE id = $2",
        )
        .bind(now)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let updated = fetch_reservation_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::Internal("updated reservation missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn consume_on_verified_payment(
        &self,
        reservation_id: Uuid,
        actor: ReservationActor,
        reason: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<StockReservation, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_reservation_for_update_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::NotFound("reservation not found".into()))?;

        // Idempotent duplicate payment webhook/consumption (DOM-08)
        if current.status == ReservationStatus::Consumed {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(current);
        }

        // Late verified payment after terminal release -> NEVER reactivate or deduct stock! (DOM-08)
        if matches!(
            current.status,
            ReservationStatus::Expired | ReservationStatus::Cancelled
        ) {
            return Err(InventoryError::LatePaymentAfterRelease(format!(
                "reservation {} already finalized as {}; manual refund exception required",
                reservation_id,
                current.status.as_str()
            )));
        }

        // Lock inventories in ascending product_id order (items are already fetched ordered by product_id ASC)
        for item in &current.items {
            let before = lock_balances_in_tx(&mut tx, item.product_id).await?;
            let after = before.apply_sale(item.normal_qty(), item.deficit_qty)?;

            sqlx::query(
                "UPDATE inventories
                 SET reserved_qty = $1,
                     sold_qty = $2,
                     reserved_deficit_qty = $3,
                     sold_deficit_qty = $4,
                     updated_at = NOW()
                 WHERE product_id = $5",
            )
            .bind(after.reserved)
            .bind(after.sold)
            .bind(after.reserved_deficit)
            .bind(after.sold_deficit)
            .bind(item.product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

            // LOG-06: If a reserved deficit existed on this item, convert incident to SOLD deficit keeping blocking=TRUE!
            if item.deficit_qty > 0 {
                sqlx::query(
                    "UPDATE stock_incidents
                     SET incident_type = 'COMMITTED_SOLD_DEFICIT'::stock_incident_type,
                         blocking = TRUE,
                         updated_at = NOW()
                     WHERE reservation_id = $1
                       AND product_id = $2
                       AND incident_type = 'COMMITTED_RESERVED_DEFICIT'::stock_incident_type
                       AND status = 'OPEN'::stock_incident_status",
                )
                .bind(reservation_id)
                .bind(item.product_id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;
            }

            insert_movement_in_tx(
                &mut tx,
                item.product_id,
                MovementType::Sale,
                item.quantity,
                before,
                after,
                actor.actor_type(),
                actor.actor_id(),
                reason,
                Some(reservation_id),
                Some(current.order_id),
            )
            .await?;
        }

        sqlx::query(
            "UPDATE stock_reservations
             SET status = 'CONSUMED'::reservation_status,
                 version = version + 1,
                 finalized_at = $1,
                 updated_at = $1
             WHERE id = $2",
        )
        .bind(now)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let audit_actor = match actor {
            ReservationActor::System => AuditActor::System,
            ReservationActor::User(uid) => AuditActor::User(uid),
        };
        let audit = AuditEntry::new(
            audit_actor,
            "STOCK_RESERVATION_CONSUMED",
            "stock_reservation",
            reservation_id.to_string(),
        )
        .map_err(|e| InventoryError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "order_id": current.order_id,
            "previous_status": current.status.as_str(),
            "reason": reason,
        }))
        .map_err(|e| InventoryError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| InventoryError::Internal(e.to_string()))?;

        let updated = fetch_reservation_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::Internal("consumed reservation missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn release_reservation(
        &self,
        reservation_id: Uuid,
        target: ReleaseTarget,
        actor: ReservationActor,
        reason: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<StockReservation, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_reservation_for_update_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::NotFound("reservation not found".into()))?;

        let target_status = target.status();
        if current.status == target_status {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(current);
        }

        if !current.status.can_transition_to(target_status) {
            return Err(InventoryError::Conflict(format!(
                "cannot transition reservation {} from {} to {}",
                reservation_id,
                current.status.as_str(),
                target_status.as_str()
            )));
        }

        // Lock inventories in ascending product_id order
        for item in &current.items {
            let before = lock_balances_in_tx(&mut tx, item.product_id).await?;
            // LOG-06: Normal reserved units return to available; deficit units clear reserved_deficit without increasing available!
            let after = before.apply_release(item.normal_qty(), item.deficit_qty)?;

            sqlx::query(
                "UPDATE inventories
                 SET reserved_qty = $1,
                     reserved_deficit_qty = $2,
                     updated_at = NOW()
                 WHERE product_id = $3",
            )
            .bind(after.reserved)
            .bind(after.reserved_deficit)
            .bind(item.product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

            if item.deficit_qty > 0 {
                sqlx::query(
                    "UPDATE stock_incidents
                     SET status = 'RESOLVED'::stock_incident_status,
                         remaining_qty = 0,
                         blocking = FALSE,
                         resolution_note = $1,
                         resolved_by = $2,
                         resolved_at = $3,
                         updated_at = $3
                     WHERE reservation_id = $4
                       AND product_id = $5
                       AND status = 'OPEN'::stock_incident_status",
                )
                .bind(reason)
                .bind(actor.actor_id())
                .bind(now)
                .bind(reservation_id)
                .bind(item.product_id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;
            }

            insert_movement_in_tx(
                &mut tx,
                item.product_id,
                MovementType::Release,
                item.quantity,
                before,
                after,
                actor.actor_type(),
                actor.actor_id(),
                reason,
                Some(reservation_id),
                Some(current.order_id),
            )
            .await?;
        }

        sqlx::query(
            "UPDATE stock_reservations
             SET status = $1::reservation_status,
                 version = version + 1,
                 finalized_at = $2,
                 updated_at = $2
             WHERE id = $3",
        )
        .bind(target_status.as_str())
        .bind(now)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let audit_actor = match actor {
            ReservationActor::System => AuditActor::System,
            ReservationActor::User(uid) => AuditActor::User(uid),
        };
        let audit = AuditEntry::new(
            audit_actor,
            "STOCK_RESERVATION_RELEASED",
            "stock_reservation",
            reservation_id.to_string(),
        )
        .map_err(|e| InventoryError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "order_id": current.order_id,
            "previous_status": current.status.as_str(),
            "new_status": target_status.as_str(),
            "reason": reason,
        }))
        .map_err(|e| InventoryError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| InventoryError::Internal(e.to_string()))?;

        let updated = fetch_reservation_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::Internal("released reservation missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn find_by_id(
        &self,
        reservation_id: Uuid,
    ) -> Result<Option<StockReservation>, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let res = fetch_reservation_in_tx(&mut tx, reservation_id).await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(res)
    }

    async fn promote_expired_active_to_reconciling(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<Uuid>, InventoryError> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "WITH due AS (
                SELECT id
                FROM stock_reservations
                WHERE status = 'ACTIVE'::reservation_status
                  AND expires_at <= $1
                ORDER BY expires_at ASC
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             UPDATE stock_reservations r
             SET status = 'RECONCILING'::reservation_status,
                 version = r.version + 1,
                 reconciliation_started_at = $1,
                 next_reconcile_at = $1,
                 updated_at = $1
             FROM due
             WHERE r.id = due.id
             RETURNING r.id",
        )
        .bind(now)
        .bind(limit.max(1))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(ids)
    }

    async fn list_due_reconciling_reservations(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<StockReservation>, InventoryError> {
        let rows = sqlx::query(
            "WITH claimed AS (
                SELECT id
                FROM stock_reservations
                WHERE status = 'RECONCILING'::reservation_status
                  AND (next_reconcile_at IS NULL OR next_reconcile_at <= $1)
                ORDER BY next_reconcile_at ASC NULLS FIRST, created_at ASC
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             UPDATE stock_reservations r
             SET next_reconcile_at = $1 + INTERVAL '2 minutes',
                 updated_at = $1
             FROM claimed
             WHERE r.id = claimed.id
             RETURNING r.id, r.customer_id, r.order_id, r.idempotency_key, r.request_hash,
                       r.status::text AS status, r.version, r.expires_at,
                       r.reconciliation_started_at, r.next_reconcile_at,
                       r.reconcile_attempts, r.last_reconcile_error,
                       r.alert_15m_emitted, r.alert_60m_emitted,
                       r.created_at, r.updated_at, r.finalized_at",
        )
        .bind(now)
        .bind(limit.max(1))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let ids: Vec<Uuid> = rows
            .iter()
            .map(|r| r.try_get("id"))
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_db_err)?;

        let item_rows = sqlx::query(
            "SELECT reservation_id, product_id, quantity, deficit_qty
             FROM reservation_items
             WHERE reservation_id = ANY($1)
             ORDER BY product_id ASC",
        )
        .bind(&ids)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut items_by_res: std::collections::HashMap<Uuid, Vec<ReservationItem>> =
            std::collections::HashMap::with_capacity(ids.len());
        for ir in item_rows {
            let rid: Uuid = ir.try_get("reservation_id").map_err(map_db_err)?;
            items_by_res.entry(rid).or_default().push(ReservationItem {
                product_id: ir.try_get("product_id").map_err(map_db_err)?,
                quantity: ir.try_get("quantity").map_err(map_db_err)?,
                deficit_qty: ir.try_get("deficit_qty").map_err(map_db_err)?,
            });
        }

        let mut results = Vec::with_capacity(rows.len());
        for row in rows {
            let id: Uuid = row.try_get("id").map_err(map_db_err)?;
            let status_raw: String = row.try_get("status").map_err(map_db_err)?;
            results.push(StockReservation {
                id,
                customer_id: row.try_get("customer_id").map_err(map_db_err)?,
                order_id: row.try_get("order_id").map_err(map_db_err)?,
                idempotency_key: row.try_get("idempotency_key").map_err(map_db_err)?,
                request_hash: row.try_get("request_hash").map_err(map_db_err)?,
                status: ReservationStatus::parse(&status_raw)?,
                version: row.try_get("version").map_err(map_db_err)?,
                expires_at: row.try_get("expires_at").map_err(map_db_err)?,
                reconciliation_started_at: row
                    .try_get("reconciliation_started_at")
                    .map_err(map_db_err)?,
                next_reconcile_at: row.try_get("next_reconcile_at").map_err(map_db_err)?,
                reconcile_attempts: row.try_get("reconcile_attempts").map_err(map_db_err)?,
                last_reconcile_error: row.try_get("last_reconcile_error").map_err(map_db_err)?,
                alert_15m_emitted: row.try_get("alert_15m_emitted").map_err(map_db_err)?,
                alert_60m_emitted: row.try_get("alert_60m_emitted").map_err(map_db_err)?,
                items: items_by_res.remove(&id).unwrap_or_default(),
                created_at: row.try_get("created_at").map_err(map_db_err)?,
                updated_at: row.try_get("updated_at").map_err(map_db_err)?,
                finalized_at: row.try_get("finalized_at").map_err(map_db_err)?,
            });
        }
        Ok(results)
    }

    async fn record_reconciliation_retry(
        &self,
        reservation_id: Uuid,
        now: DateTime<Utc>,
        error_reason: &str,
        retry_after_seconds: Option<u64>,
    ) -> Result<(StockReservation, UncertaintyAlerts), InventoryError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_reservation_for_update_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| InventoryError::NotFound("reservation not found".into()))?;

        if current.status != ReservationStatus::Reconciling {
            tx.commit().await.map_err(map_db_err)?;
            return Ok((
                current,
                UncertaintyAlerts {
                    emit_15m_alert: false,
                    emit_60m_escalation: false,
                },
            ));
        }

        let next_attempt = current.reconcile_attempts + 1;
        let delay = compute_next_reconcile_delay(reservation_id, next_attempt, retry_after_seconds);
        let next_at = now + delay;
        let started_at = current.reconciliation_started_at.unwrap_or(now);

        let alerts = evaluate_uncertainty_alerts(
            started_at,
            now,
            current.alert_15m_emitted,
            current.alert_60m_emitted,
        );

        let alert_15m = current.alert_15m_emitted || alerts.emit_15m_alert;
        let alert_60m = current.alert_60m_emitted || alerts.emit_60m_escalation;

        sqlx::query(
            "UPDATE stock_reservations
             SET reconcile_attempts = $1,
                 next_reconcile_at = $2,
                 last_reconcile_error = $3,
                 alert_15m_emitted = $4,
                 alert_60m_emitted = $5,
                 updated_at = $6
             WHERE id = $7",
        )
        .bind(next_attempt)
        .bind(next_at)
        .bind(error_reason)
        .bind(alert_15m)
        .bind(alert_60m)
        .bind(now)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let updated = fetch_reservation_in_tx(&mut tx, reservation_id)
            .await?
            .ok_or_else(|| {
                InventoryError::Internal("reservation missing after retry update".into())
            })?;
        tx.commit().await.map_err(map_db_err)?;

        Ok((updated, alerts))
    }
}

async fn lock_balances_in_tx(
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
    .map_err(map_db_err)?
    .ok_or_else(|| {
        InventoryError::NotFound(format!("inventory for product {product_id} not found"))
    })?;

    InventoryBalances::new(
        row.try_get("physical_qty").map_err(map_db_err)?,
        row.try_get("reserved_qty").map_err(map_db_err)?,
        row.try_get("sold_qty").map_err(map_db_err)?,
        row.try_get("reserved_deficit_qty").map_err(map_db_err)?,
        row.try_get("sold_deficit_qty").map_err(map_db_err)?,
    )
}

async fn fetch_by_idempotency_key_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    idempotency_key: &str,
) -> Result<Option<StockReservation>, InventoryError> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM stock_reservations WHERE idempotency_key = $1 FOR UPDATE",
    )
    .bind(idempotency_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_db_err)?;

    match id {
        Some(rid) => fetch_reservation_in_tx(tx, rid).await,
        None => Ok(None),
    }
}

async fn fetch_reservation_for_update_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    reservation_id: Uuid,
) -> Result<Option<StockReservation>, InventoryError> {
    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM stock_reservations WHERE id = $1 FOR UPDATE")
            .bind(reservation_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(map_db_err)?;

    if exists.is_none() {
        return Ok(None);
    }
    fetch_reservation_in_tx(tx, reservation_id).await
}

async fn fetch_reservation_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    reservation_id: Uuid,
) -> Result<Option<StockReservation>, InventoryError> {
    let row = sqlx::query(
        "SELECT id, customer_id, order_id, idempotency_key, request_hash,
                status::text AS status, version, expires_at,
                reconciliation_started_at, next_reconcile_at,
                reconcile_attempts, last_reconcile_error,
                alert_15m_emitted, alert_60m_emitted,
                created_at, updated_at, finalized_at
         FROM stock_reservations
         WHERE id = $1",
    )
    .bind(reservation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let Some(row) = row else {
        return Ok(None);
    };

    let item_rows = sqlx::query(
        "SELECT product_id, quantity, deficit_qty
         FROM reservation_items
         WHERE reservation_id = $1
         ORDER BY product_id ASC",
    )
    .bind(reservation_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let mut items = Vec::with_capacity(item_rows.len());
    for ir in item_rows {
        items.push(ReservationItem {
            product_id: ir.try_get("product_id").map_err(map_db_err)?,
            quantity: ir.try_get("quantity").map_err(map_db_err)?,
            deficit_qty: ir.try_get("deficit_qty").map_err(map_db_err)?,
        });
    }

    let status_raw: String = row.try_get("status").map_err(map_db_err)?;
    Ok(Some(StockReservation {
        id: row.try_get("id").map_err(map_db_err)?,
        customer_id: row.try_get("customer_id").map_err(map_db_err)?,
        order_id: row.try_get("order_id").map_err(map_db_err)?,
        idempotency_key: row.try_get("idempotency_key").map_err(map_db_err)?,
        request_hash: row.try_get("request_hash").map_err(map_db_err)?,
        status: ReservationStatus::parse(&status_raw)?,
        version: row.try_get("version").map_err(map_db_err)?,
        expires_at: row.try_get("expires_at").map_err(map_db_err)?,
        reconciliation_started_at: row
            .try_get("reconciliation_started_at")
            .map_err(map_db_err)?,
        next_reconcile_at: row.try_get("next_reconcile_at").map_err(map_db_err)?,
        reconcile_attempts: row.try_get("reconcile_attempts").map_err(map_db_err)?,
        last_reconcile_error: row.try_get("last_reconcile_error").map_err(map_db_err)?,
        alert_15m_emitted: row.try_get("alert_15m_emitted").map_err(map_db_err)?,
        alert_60m_emitted: row.try_get("alert_60m_emitted").map_err(map_db_err)?,
        items,
        created_at: row.try_get("created_at").map_err(map_db_err)?,
        updated_at: row.try_get("updated_at").map_err(map_db_err)?,
        finalized_at: row.try_get("finalized_at").map_err(map_db_err)?,
    }))
}

fn map_db_err(err: sqlx::Error) -> InventoryError {
    InventoryError::Internal(err.to_string())
}
