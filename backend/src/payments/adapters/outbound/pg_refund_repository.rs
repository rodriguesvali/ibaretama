use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::inventory::{
    adapters::outbound::pg_repository::insert_movement_in_tx,
    domain::operations::{InventoryBalances, MovementType},
};
use crate::orders::domain::OrderStatus;
use crate::payments::domain::{
    PaymentError,
    refund::{
        PaymentDisputeRecord, RefundRequestRecord, RefundRequestStatus,
        ReturnInspectionDisposition, ReturnInspectionRecord, validate_refund_ceiling,
        validate_return_inspection,
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CancelStockDestinationInput {
    pub product_id: Uuid,
    /// Number of sold units that remain apt for sale (`sold -> available`).
    pub apt_quantity: i32,
    /// Number of sold units that are damaged/inapt (`physical -= loss`, `sold -= loss`).
    pub loss_quantity: i32,
}

#[derive(Debug, Clone)]
pub struct CancelOrderPreDispatchInput {
    pub order_id: Uuid,
    pub actor_id: Uuid,
    pub reason: String,
    pub open_refund_request: bool,
    pub stock_destinations: Vec<CancelStockDestinationInput>,
    pub request_id: Option<String>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CancelOrderOutcome {
    pub order_id: Uuid,
    pub order_status: OrderStatus,
    pub cancelled_shipment_id: Option<Uuid>,
    pub provider_label_requires_manual_cancel: bool,
    pub created_refund_request: Option<RefundRequestRecord>,
}

#[derive(Debug, Clone)]
pub struct RecordReturnInspectionInput {
    pub order_id: Uuid,
    pub product_id: Uuid,
    pub quantity: i32,
    pub disposition: ReturnInspectionDisposition,
    pub is_same_unique_specimen: bool,
    pub condition_notes: String,
    pub refund_amount: Option<Decimal>,
    pub refund_reason: Option<String>,
    pub actor_id: Uuid,
    pub request_id: Option<String>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RecordReturnInspectionOutcome {
    pub inspection: ReturnInspectionRecord,
    pub created_refund_request: Option<RefundRequestRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OrderPostSaleSummary {
    pub order_id: Uuid,
    pub captured_amount: String,
    pub total_committed_refunds: String,
    pub open_disputed_amount: String,
    pub remaining_refundable_amount: String,
    pub refunds: Vec<RefundRequestRecord>,
    pub return_inspections: Vec<ReturnInspectionRecord>,
    pub disputes: Vec<PaymentDisputeRecord>,
}

#[derive(Debug, Clone, Copy)]
pub struct RefundExecution {
    refund_id: Uuid,
    token: Uuid,
}

#[derive(Debug, Clone)]
pub struct ClaimedRefundForExecution {
    pub execution: RefundExecution,
    pub refund: RefundRequestRecord,
    pub provider_order_id: Option<String>,
    pub requested_amount_dec: Decimal,
    pub captured_amount_dec: Decimal,
    pub was_reconciliation_retry: bool,
    pub prior_outcome_uncertain: bool,
}

#[derive(Debug, Clone)]
pub struct PgRefundRepository {
    pool: PgPool,
}

impl PgRefundRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn load_order_status_and_owner(
        &self,
        order_id: Uuid,
    ) -> Result<Option<(OrderStatus, Uuid, DateTime<Utc>)>, PaymentError> {
        let row = sqlx::query(
            "SELECT status::text AS status, customer_id, created_at FROM orders WHERE id = $1",
        )
        .bind(order_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;

        match row {
            Some(r) => {
                let st = OrderStatus::from_db_str(r.get::<&str, _>("status"))
                    .map_err(|e| PaymentError::Internal(e.to_string()))?;
                Ok(Some((st, r.get("customer_id"), r.get("created_at"))))
            }
            None => Ok(None),
        }
    }

    /// COM-09: Customer electronic cancellation/return request.
    /// For PAID/PREPARING, immediately opens a BLOCKING `CANCELLATION_REQUESTED` incident so dispatch cannot proceed before resolution.
    /// For SHIPPED/DELIVERED, opens a `POST_DISPATCH_RETURN` incident (non-dispatch-blocking since already shipped).
    pub async fn record_customer_cancel_request(
        &self,
        order_id: Uuid,
        customer_id: Uuid,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<(OrderStatus, Uuid), PaymentError> {
        let clean_reason = reason.trim();
        if clean_reason.is_empty() {
            return Err(PaymentError::InvalidInput(
                "Motivo da solicitacao de cancelamento/devolucao e obrigatorio.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let row = sqlx::query(
            "SELECT status::text AS status, customer_id
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| PaymentError::NotFound(format!("order {order_id} not found")))?;

        let owner: Uuid = row.get("customer_id");
        if owner != customer_id {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        let status = OrderStatus::from_db_str(row.get::<&str, _>("status"))
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        if status == OrderStatus::Cancelled {
            return Err(PaymentError::Conflict("Pedido ja esta cancelado.".into()));
        }

        let (incident_type, blocking, event_type) = match status {
            OrderStatus::PendingPayment | OrderStatus::Paid | OrderStatus::Preparing => (
                "CANCELLATION_REQUESTED",
                true,
                "CUSTOMER_CANCELLATION_REQUESTED",
            ),
            OrderStatus::Shipped | OrderStatus::Delivered => {
                ("POST_DISPATCH_RETURN", false, "CUSTOMER_RETURN_REQUESTED")
            }
            OrderStatus::Cancelled => unreachable!(),
        };

        let incident_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO order_incidents (id, order_id, incident_type, status, blocking, summary, metadata, created_at)
             VALUES ($1, $2, $3, 'OPEN', $4, $5, $6, $7)",
        )
        .bind(incident_id)
        .bind(order_id)
        .bind(incident_type)
        .bind(blocking)
        .bind(format!("Solicitacao do cliente: {clean_reason}"))
        .bind(json!({ "requested_by_customer_id": customer_id, "order_status": status.as_db_str() }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO order_events (id, order_id, event_type, from_status, to_status, actor_type, actor_id, note, metadata, created_at)
             VALUES ($1, $2, $3, $4::order_status, $4::order_status, 'CUSTOMER', $5, $6, $7, $8)",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(event_type)
        .bind(status.as_db_str())
        .bind(customer_id)
        .bind(clean_reason)
        .bind(json!({ "incident_id": incident_id }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        Ok((status, incident_id))
    }

    /// COM-05 / COM-09 / LOG-06: Atomic pre-dispatch cancellation for PAID or PREPARING orders.
    /// Locks order -> active shipment -> inventories (sorted by product_id ASC) to prevent deadlocks
    /// and defeat any concurrent dispatch race (cancel x handoff)!
    pub async fn cancel_paid_order_pre_dispatch(
        &self,
        input: CancelOrderPreDispatchInput,
    ) -> Result<CancelOrderOutcome, PaymentError> {
        let clean_reason = input.reason.trim();
        if clean_reason.is_empty() {
            return Err(PaymentError::InvalidInput(
                "Motivo do cancelamento e obrigatorio.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let order_row = sqlx::query(
            "SELECT status::text AS status, total_amount
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(input.order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| PaymentError::NotFound(format!("order {} not found", input.order_id)))?;

        let order_status = OrderStatus::from_db_str(order_row.get::<&str, _>("status"))
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        match order_status {
            OrderStatus::Paid | OrderStatus::Preparing => {}
            OrderStatus::Shipped | OrderStatus::Delivered => {
                return Err(PaymentError::Conflict(
                    "Pedido ja expedido/entregue nao pode ser cancelado pre-despacho; utilize fluxo de devolucao e inspecao (COM-05 / COM-09)."
                        .into(),
                ));
            }
            OrderStatus::Cancelled => {
                return Err(PaymentError::Conflict("Pedido ja esta cancelado.".into()));
            }
            OrderStatus::PendingPayment => {
                return Err(PaymentError::Conflict(
                    "Pedido PENDING_PAYMENT deve ser conciliado antes de cancelar.".into(),
                ));
            }
        }

        // Lock active shipment if present; strictly reject if shipment already left physical custody!
        let active_ship = sqlx::query(
            "SELECT id, status::text AS status, provider_cart_id
             FROM shipments
             WHERE order_id = $1 AND status <> 'CANCELLED'
             FOR UPDATE",
        )
        .bind(input.order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        let mut cancelled_shipment_id = None;
        let mut provider_label_requires_manual_cancel = false;
        if let Some(ship) = active_ship {
            let ship_id: Uuid = ship.get("id");
            let ship_status: &str = ship.get("status");
            let provider_cart_id: Option<String> = ship.get("provider_cart_id");
            if matches!(ship_status, "SHIPPED" | "DELIVERED") {
                return Err(PaymentError::Conflict(
                    "Expedicao ja recebeu saida fisica (SHIPPED/DELIVERED); cancelamento pre-despacho bloqueado (COM-09)."
                        .into(),
                ));
            }
            if provider_cart_id.is_some() {
                provider_label_requires_manual_cancel = true;
            }
            sqlx::query(
                "UPDATE shipments
                 SET status = 'CANCELLED',
                     version = version + 1,
                     label_url = NULL,
                     cancelled_by = $4,
                     cancelled_at = $2,
                     cancellation_reason = $3,
                     updated_at = $2
                 WHERE id = $1",
            )
            .bind(ship_id)
            .bind(input.now)
            .bind(format!("Cancelamento do pedido: {clean_reason}"))
            .bind(input.actor_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            cancelled_shipment_id = Some(ship_id);
        }

        // Compute total single-SKU demand of this order (consolidating singles + KIT components)
        let demand_by_sku = load_order_sku_demand_tx(&mut tx, input.order_id).await?;
        let dest_map: HashMap<Uuid, &CancelStockDestinationInput> = input
            .stock_destinations
            .iter()
            .map(|d| (d.product_id, d))
            .collect();

        // Lock inventories strictly in ascending product_id order (BTreeMap guarantees order)
        for (product_id, ordered_qty) in demand_by_sku {
            let inv_row = sqlx::query(
                "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
                 FROM inventories
                 WHERE product_id = $1
                 FOR UPDATE",
            )
            .bind(product_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;

            let before = InventoryBalances::new(
                inv_row.get("physical_qty"),
                inv_row.get("reserved_qty"),
                inv_row.get("sold_qty"),
                inv_row.get("reserved_deficit_qty"),
                inv_row.get("sold_deficit_qty"),
            )
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

            // Look up OPEN COMMITTED_SOLD_DEFICIT incidents belonging strictly to THIS order & SKU
            // (after locking inventories, matching canonical order: orders -> shipments -> inventories -> stock_incidents).
            let deficit_incidents = sqlx::query(
                "SELECT id, remaining_qty
                 FROM stock_incidents
                 WHERE order_id = $1
                   AND product_id = $2
                   AND incident_type = 'COMMITTED_SOLD_DEFICIT'::stock_incident_type
                   AND status = 'OPEN'::stock_incident_status
                 ORDER BY created_at ASC, id ASC
                 FOR UPDATE",
            )
            .bind(input.order_id)
            .bind(product_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;

            let order_open_deficit: i32 = deficit_incidents
                .iter()
                .map(|r| r.get::<i32, _>("remaining_qty"))
                .sum();
            let deficit_for_order = order_open_deficit.min(before.sold_deficit).min(ordered_qty);
            let remaining_sold_qty = ordered_qty - deficit_for_order;

            // Resolve/decrement the exact deficit incidents belonging to this order in the same tx (LOG-06).
            if deficit_for_order > 0 {
                let mut to_clear = deficit_for_order;
                for inc in deficit_incidents {
                    if to_clear <= 0 {
                        break;
                    }
                    let inc_id: Uuid = inc.get("id");
                    let rem: i32 = inc.get("remaining_qty");
                    let cleared = rem.min(to_clear);
                    let next_rem = rem - cleared;
                    let next_status = if next_rem == 0 { "RESOLVED" } else { "OPEN" };
                    let next_blocking = next_rem > 0;
                    sqlx::query(
                        "UPDATE stock_incidents
                         SET status = $2::stock_incident_status,
                             remaining_qty = $3,
                             blocking = $4,
                             resolution_note = CASE WHEN $3 = 0 THEN $5 ELSE resolution_note END,
                             resolved_at = CASE WHEN $3 = 0 THEN $6 ELSE resolved_at END,
                             updated_at = $6
                         WHERE id = $1",
                    )
                    .bind(inc_id)
                    .bind(next_status)
                    .bind(next_rem)
                    .bind(next_blocking)
                    .bind(format!(
                        "Pedido cancelado pre-despacho; deficit de venda encerrado sem criar estoque ficticio: {clean_reason}"
                    ))
                    .bind(input.now)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
                    to_clear -= cleared;
                }
            }

            let (apt_qty, loss_qty) = if let Some(dest) = dest_map.get(&product_id) {
                if dest.apt_quantity < 0 || dest.loss_quantity < 0 {
                    return Err(PaymentError::InvalidInput(
                        "apt_quantity e loss_quantity nao podem ser negativos.".into(),
                    ));
                }
                if dest.apt_quantity + dest.loss_quantity != remaining_sold_qty {
                    return Err(PaymentError::InvalidInput(format!(
                        "Destinacao de estoque para SKU {product_id} deve somar {remaining_sold_qty} (recebido apt={} + loss={}).",
                        dest.apt_quantity, dest.loss_quantity
                    )));
                }
                (dest.apt_quantity, dest.loss_quantity)
            } else {
                // Default: all non-deficit sold units return as apt to available
                (remaining_sold_qty, 0)
            };

            let after = before
                .apply_cancel_sold(apt_qty, loss_qty, deficit_for_order)
                .map_err(|e| PaymentError::Conflict(e.to_string()))?;

            sqlx::query(
                "UPDATE inventories
                 SET physical_qty = $2,
                     reserved_qty = $3,
                     sold_qty = $4,
                     reserved_deficit_qty = $5,
                     sold_deficit_qty = $6,
                     updated_at = NOW()
                 WHERE product_id = $1",
            )
            .bind(product_id)
            .bind(after.physical)
            .bind(after.reserved)
            .bind(after.sold)
            .bind(after.reserved_deficit)
            .bind(after.sold_deficit)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            // Record immutable inventory movements matching exact transitions
            let mut running = before;
            if apt_qty > 0 {
                let next = running
                    .apply_cancel_sold(apt_qty, 0, 0)
                    .map_err(|e| PaymentError::Internal(e.to_string()))?;
                insert_movement_in_tx(
                    &mut tx,
                    product_id,
                    MovementType::Return,
                    apt_qty,
                    running,
                    next,
                    "USER",
                    Some(input.actor_id),
                    &format!("Cancelamento pre-despacho (planta apta): {clean_reason}"),
                    Some(input.order_id),
                    None,
                )
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
                running = next;
            }
            if loss_qty > 0 {
                let next = running
                    .apply_cancel_sold(0, loss_qty, 0)
                    .map_err(|e| PaymentError::Internal(e.to_string()))?;
                insert_movement_in_tx(
                    &mut tx,
                    product_id,
                    MovementType::Loss,
                    loss_qty,
                    running,
                    next,
                    "USER",
                    Some(input.actor_id),
                    &format!("Cancelamento pre-despacho (perda): {clean_reason}"),
                    Some(input.order_id),
                    None,
                )
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
                running = next;
            }
            if deficit_for_order > 0 {
                let next = running
                    .apply_cancel_sold(0, 0, deficit_for_order)
                    .map_err(|e| PaymentError::Internal(e.to_string()))?;
                insert_movement_in_tx(
                    &mut tx,
                    product_id,
                    MovementType::Release,
                    deficit_for_order,
                    running,
                    next,
                    "USER",
                    Some(input.actor_id),
                    &format!("Cancelamento pre-despacho (baixa de deficit comprometido LOG-06): {clean_reason}"),
                    Some(input.order_id),
                    None,
                )
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            }
        }

        // Resolve open CANCELLATION_REQUESTED or STOCK_DEFICIT blocking incidents linked to cancellation
        sqlx::query(
            "UPDATE order_incidents
             SET status = 'RESOLVED',
                 resolved_by = $2,
                 resolution_note = $3,
                 resolved_at = $4
             WHERE order_id = $1
               AND status = 'OPEN'
               AND incident_type IN ('CANCELLATION_REQUESTED', 'STOCK_DEFICIT')",
        )
        .bind(input.order_id)
        .bind(input.actor_id)
        .bind(format!("Pedido cancelado pre-despacho: {clean_reason}"))
        .bind(input.now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        // Transition Order -> CANCELLED
        sqlx::query(
            "UPDATE orders
             SET status = 'CANCELLED',
                 version = version + 1,
                 cancelled_at = $2,
                 cancellation_reason = $3,
                 updated_at = $2
             WHERE id = $1",
        )
        .bind(input.order_id)
        .bind(input.now)
        .bind(clean_reason)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO order_events (id, order_id, event_type, from_status, to_status, actor_type, actor_id, note, metadata, created_at)
             VALUES ($1, $2, 'ORDER_CANCELLED_PRE_DISPATCH', $3::order_status, 'CANCELLED', 'STAFF', $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4())
        .bind(input.order_id)
        .bind(order_status.as_db_str())
        .bind(input.actor_id)
        .bind(clean_reason)
        .bind(json!({
            "cancelled_shipment_id": cancelled_shipment_id,
            "provider_label_requires_manual_cancel": provider_label_requires_manual_cancel,
        }))
        .bind(input.now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        // Optionally open RefundRequest (REQUESTED — still requires ADMIN authorization before execution!)
        let created_refund_request = if input.open_refund_request {
            let captured = load_captured_payment_effect_tx(&mut tx, input.order_id).await?;
            if let Some((effect_id, provider_code, provider_payment_id, captured_amount)) = captured
            {
                let (committed, open_disputed) =
                    compute_committed_and_disputed_tx(&mut tx, input.order_id).await?;
                let remaining = captured_amount - committed - open_disputed;
                if remaining > Decimal::ZERO {
                    Some(
                        insert_refund_request_tx(
                            &mut tx,
                            input.order_id,
                            effect_id,
                            &provider_code,
                            &provider_payment_id,
                            remaining,
                            captured_amount,
                            &format!("Cancelamento pre-despacho: {clean_reason}"),
                            input.actor_id,
                            input.now,
                        )
                        .await?,
                    )
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let audit_entry = AuditEntry::new(
            AuditActor::User(input.actor_id),
            "ORDER_CANCELLED_PRE_DISPATCH",
            "ORDER",
            input.order_id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(input.request_id)
        .with_metadata(json!({
            "previous_status": order_status.as_db_str(),
            "reason": clean_reason,
            "cancelled_shipment_id": cancelled_shipment_id,
            "refund_request_id": created_refund_request.as_ref().map(|r| r.id),
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;

        Ok(CancelOrderOutcome {
            order_id: input.order_id,
            order_status: OrderStatus::Cancelled,
            cancelled_shipment_id,
            provider_label_requires_manual_cancel,
            created_refund_request,
        })
    }

    /// COM-05 / COM-09: Post-dispatch return inspection (SHIPPED or DELIVERED only).
    /// Never regresses order/shipment status. Reintegrates RETURN only if APT_FOR_RETURN (UNIQUE requires same specimen).
    pub async fn record_return_inspection(
        &self,
        input: RecordReturnInspectionInput,
    ) -> Result<RecordReturnInspectionOutcome, PaymentError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let order_row = sqlx::query(
            "SELECT status::text AS status
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(input.order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| PaymentError::NotFound(format!("order {} not found", input.order_id)))?;

        let order_status = OrderStatus::from_db_str(order_row.get::<&str, _>("status"))
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        if !matches!(order_status, OrderStatus::Shipped | OrderStatus::Delivered) {
            return Err(PaymentError::Conflict(
                "Inspecao de devolucao pos-envio exige pedido SHIPPED ou DELIVERED (COM-09)."
                    .into(),
            ));
        }

        // Verify product belongs to this order (direct item or KIT component) and check max ordered quantity
        let demand_by_sku = load_order_sku_demand_tx(&mut tx, input.order_id).await?;
        let Some(&ordered_qty) = demand_by_sku.get(&input.product_id) else {
            return Err(PaymentError::InvalidInput(
                "Produto informado nao pertence aos itens/componentes deste pedido.".into(),
            ));
        };

        let already_inspected: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(quantity), 0)::bigint
             FROM return_inspections
             WHERE order_id = $1 AND product_id = $2",
        )
        .bind(input.order_id)
        .bind(input.product_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        if already_inspected + i64::from(input.quantity) > i64::from(ordered_qty) {
            return Err(PaymentError::Conflict(format!(
                "Quantidade inspecionada ({}) excede o total expedido ({ordered_qty}) para este SKU.",
                already_inspected + i64::from(input.quantity)
            )));
        }

        let prod_row = sqlx::query(
            "SELECT modality::text AS modality
             FROM products
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(input.product_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let is_unique = prod_row.get::<&str, _>("modality") == "UNIQUE";

        validate_return_inspection(
            is_unique,
            input.quantity,
            input.disposition,
            input.is_same_unique_specimen,
            &input.condition_notes,
        )?;

        let movement_id = if input.disposition == ReturnInspectionDisposition::AptForReturn {
            let inv_row = sqlx::query(
                "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
                 FROM inventories
                 WHERE product_id = $1
                 FOR UPDATE",
            )
            .bind(input.product_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;

            let before = InventoryBalances::new(
                inv_row.get("physical_qty"),
                inv_row.get("reserved_qty"),
                inv_row.get("sold_qty"),
                inv_row.get("reserved_deficit_qty"),
                inv_row.get("sold_deficit_qty"),
            )
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

            let after = before
                .apply_return(input.quantity, is_unique)
                .map_err(|e| PaymentError::Conflict(e.to_string()))?;

            sqlx::query(
                "UPDATE inventories
                 SET physical_qty = $2,
                     reserved_qty = $3,
                     sold_qty = $4,
                     reserved_deficit_qty = $5,
                     sold_deficit_qty = $6,
                     updated_at = NOW()
                 WHERE product_id = $1",
            )
            .bind(input.product_id)
            .bind(after.physical)
            .bind(after.reserved)
            .bind(after.sold)
            .bind(after.reserved_deficit)
            .bind(after.sold_deficit)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            let mid = insert_movement_in_tx(
                &mut tx,
                input.product_id,
                MovementType::Return,
                input.quantity,
                before,
                after,
                "USER",
                Some(input.actor_id),
                &format!(
                    "Devolucao pos-envio inspecionada apta: {}",
                    input.condition_notes.trim()
                ),
                Some(input.order_id),
                None,
            )
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
            Some(mid)
        } else {
            // LOSS post-dispatch: physical unit already exited via SHIPMENT; do NOT re-enter stock!
            None
        };

        let inspection_id = Uuid::new_v4();
        let clean_notes = input.condition_notes.trim().to_string();
        sqlx::query(
            "INSERT INTO return_inspections (
                id, order_id, product_id, quantity, disposition, is_same_unique_specimen,
                condition_notes, inspected_by, inventory_movement_id, inspected_at, created_at
             ) VALUES ($1, $2, $3, $4, $5::return_inspection_disposition, $6, $7, $8, $9, $10, $10)",
        )
        .bind(inspection_id)
        .bind(input.order_id)
        .bind(input.product_id)
        .bind(input.quantity)
        .bind(input.disposition.as_db_str())
        .bind(input.is_same_unique_specimen)
        .bind(&clean_notes)
        .bind(input.actor_id)
        .bind(movement_id)
        .bind(input.now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO order_events (id, order_id, event_type, from_status, to_status, actor_type, actor_id, note, metadata, created_at)
             VALUES ($1, $2, 'RETURN_INSPECTION_RECORDED', $3::order_status, $3::order_status, 'STAFF', $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4())
        .bind(input.order_id)
        .bind(order_status.as_db_str())
        .bind(input.actor_id)
        .bind(&clean_notes)
        .bind(json!({
            "inspection_id": inspection_id,
            "product_id": input.product_id,
            "quantity": input.quantity,
            "disposition": input.disposition.as_db_str(),
            "inventory_movement_id": movement_id,
        }))
        .bind(input.now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let created_refund_request = if let Some(refund_amount) = input.refund_amount {
            let (effect_id, provider_code, provider_payment_id, captured_amount) =
                load_captured_payment_effect_tx(&mut tx, input.order_id)
                    .await?
                    .ok_or_else(|| {
                        PaymentError::Conflict(
                            "Pedido nao possui pagamento capturado elegivel para estorno.".into(),
                        )
                    })?;
            let (committed, open_disputed) =
                compute_committed_and_disputed_tx(&mut tx, input.order_id).await?;
            validate_refund_ceiling(captured_amount, committed, open_disputed, refund_amount)?;
            let reason = input
                .refund_reason
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Estorno associado a devolucao inspecionada");
            Some(
                insert_refund_request_tx(
                    &mut tx,
                    input.order_id,
                    effect_id,
                    &provider_code,
                    &provider_payment_id,
                    refund_amount,
                    captured_amount,
                    reason,
                    input.actor_id,
                    input.now,
                )
                .await?,
            )
        } else {
            None
        };

        let audit_entry = AuditEntry::new(
            AuditActor::User(input.actor_id),
            "RETURN_INSPECTION_RECORDED",
            "ORDER",
            input.order_id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(input.request_id)
        .with_metadata(json!({
            "inspection_id": inspection_id,
            "product_id": input.product_id,
            "disposition": input.disposition.as_db_str(),
            "quantity": input.quantity,
            "refund_request_id": created_refund_request.as_ref().map(|r| r.id),
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;

        Ok(RecordReturnInspectionOutcome {
            inspection: ReturnInspectionRecord {
                id: inspection_id,
                order_id: input.order_id,
                product_id: input.product_id,
                quantity: input.quantity,
                disposition: input.disposition,
                is_same_unique_specimen: input.is_same_unique_specimen,
                condition_notes: clean_notes,
                inspected_by: input.actor_id,
                inventory_movement_id: movement_id,
                inspected_at: input.now,
            },
            created_refund_request,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_payment_dispute(
        &self,
        order_id: Uuid,
        provider_dispute_id: &str,
        disputed_amount: Decimal,
        reason: &str,
        evidence_summary: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<PaymentDisputeRecord, PaymentError> {
        let clean_dispute_id = provider_dispute_id.trim();
        let clean_reason = reason.trim();
        if clean_dispute_id.is_empty() || clean_reason.is_empty() {
            return Err(PaymentError::InvalidInput(
                "provider_dispute_id e reason sao obrigatorios.".into(),
            ));
        }
        if disputed_amount <= Decimal::ZERO {
            return Err(PaymentError::InvalidInput(
                "disputed_amount deve ser positivo.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let order_row =
            sqlx::query("SELECT status::text AS status FROM orders WHERE id = $1 FOR UPDATE")
                .bind(order_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?
                .ok_or_else(|| PaymentError::NotFound(format!("order {order_id} not found")))?;

        let order_status = OrderStatus::from_db_str(order_row.get::<&str, _>("status"))
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let captured = load_captured_payment_effect_tx(&mut tx, order_id).await?;
        let (provider_code, provider_payment_id) = match captured {
            Some((_, pc, ppid, _)) => (pc, Some(ppid)),
            None => ("MERCADO_PAGO".to_string(), None),
        };

        let dispute_id = Uuid::new_v4();
        let insert_res = sqlx::query(
            "INSERT INTO payment_disputes (
                id, order_id, provider_code, provider_dispute_id, provider_payment_id,
                disputed_amount, status, reason, evidence_summary, recorded_by, created_at, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, 'OPEN', $7, $8, $9, $10, $10)",
        )
        .bind(dispute_id)
        .bind(order_id)
        .bind(&provider_code)
        .bind(clean_dispute_id)
        .bind(&provider_payment_id)
        .bind(disputed_amount)
        .bind(clean_reason)
        .bind(evidence_summary.trim())
        .bind(actor_id)
        .bind(now)
        .execute(&mut *tx)
        .await;

        if let Err(err) = insert_res {
            if is_unique_violation(&err) {
                return Err(PaymentError::Conflict(format!(
                    "Disputa '{clean_dispute_id}' ja foi registrada."
                )));
            }
            return Err(db_err(err));
        }

        // Open BLOCKING PAYMENT_DISPUTE incident so dispatch cannot proceed if not yet shipped!
        let blocking = !matches!(order_status, OrderStatus::Shipped | OrderStatus::Delivered);
        sqlx::query(
            "INSERT INTO order_incidents (id, order_id, incident_type, status, blocking, provider_payment_id, summary, metadata, created_at)
             VALUES ($1, $2, 'PAYMENT_DISPUTE', 'OPEN', $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(blocking)
        .bind(&provider_payment_id)
        .bind(format!("Disputa/chargeback {clean_dispute_id}: {clean_reason}"))
        .bind(json!({ "dispute_id": dispute_id, "disputed_amount": format!("{:.2}", disputed_amount) }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "PAYMENT_DISPUTE_RECORDED",
            "PAYMENT_DISPUTE",
            dispute_id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "order_id": order_id,
            "provider_dispute_id": clean_dispute_id,
            "disputed_amount": format!("{:.2}", disputed_amount),
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;

        Ok(PaymentDisputeRecord {
            id: dispute_id,
            order_id,
            provider_code,
            provider_dispute_id: clean_dispute_id.to_string(),
            provider_payment_id,
            disputed_amount: format!("{:.2}", disputed_amount),
            status: "OPEN".to_string(),
            reason: clean_reason.to_string(),
            evidence_summary: evidence_summary.trim().to_string(),
            recorded_by: actor_id,
            resolved_at: None,
            created_at: now,
        })
    }

    pub async fn create_refund_request(
        &self,
        order_id: Uuid,
        requested_amount: Decimal,
        reason: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        let clean_reason = reason.trim();
        if clean_reason.is_empty() {
            return Err(PaymentError::InvalidInput(
                "Motivo do estorno e obrigatorio.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;

        // Lock order row to serialize concurrent refund requests against the same captured ceiling
        let exists: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
                .bind(order_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
        if exists.is_none() {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        let (effect_id, provider_code, provider_payment_id, captured_amount) =
            load_captured_payment_effect_tx(&mut tx, order_id)
                .await?
                .ok_or_else(|| {
                    PaymentError::Conflict(
                        "Pedido nao possui pagamento capturado elegivel para estorno.".into(),
                    )
                })?;

        let (committed, open_disputed) =
            compute_committed_and_disputed_tx(&mut tx, order_id).await?;
        validate_refund_ceiling(captured_amount, committed, open_disputed, requested_amount)?;

        let rec = insert_refund_request_tx(
            &mut tx,
            order_id,
            effect_id,
            &provider_code,
            &provider_payment_id,
            requested_amount,
            captured_amount,
            clean_reason,
            actor_id,
            now,
        )
        .await?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "REFUND_REQUESTED",
            "REFUND_REQUEST",
            rec.id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "order_id": order_id,
            "requested_amount": rec.requested_amount,
            "reason": clean_reason,
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        Ok(rec)
    }

    /// Strictly ADMIN-only transition: REQUESTED -> AUTHORIZED (enforced at HTTP boundary and audited).
    pub async fn authorize_refund_request(
        &self,
        refund_id: Uuid,
        admin_actor_id: Uuid,
        authorization_note: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let row = sqlx::query(
            "SELECT id, order_id, status::text AS status, requested_amount, captured_amount
             FROM refund_requests
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(refund_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| PaymentError::NotFound(format!("refund request {refund_id} not found")))?;

        let order_id: Uuid = row.get("order_id");
        let status = RefundRequestStatus::from_db_str(row.get::<&str, _>("status"))?;
        if !status.can_transition_to(RefundRequestStatus::Authorized) {
            return Err(PaymentError::Conflict(format!(
                "Solicitacao de estorno em estado {} nao pode ser autorizada.",
                status.as_db_str()
            )));
        }

        // Lock order row & re-verify cumulative ceiling excluding this own REQUESTED row
        sqlx::query("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
            .bind(order_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        let requested_amount: Decimal = row.get("requested_amount");
        let captured_amount: Decimal = row.get("captured_amount");
        let other_committed: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(requested_amount), 0)::numeric(14,2)
             FROM refund_requests
             WHERE order_id = $1 AND id <> $2 AND status <> 'FAILED'",
        )
        .bind(order_id)
        .bind(refund_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let open_disputed: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(disputed_amount), 0)::numeric(14,2)
             FROM payment_disputes
             WHERE order_id = $1 AND status = 'OPEN'",
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        validate_refund_ceiling(
            captured_amount,
            other_committed,
            open_disputed,
            requested_amount,
        )?;

        let clean_note = authorization_note.trim();
        let note_opt = if clean_note.is_empty() {
            None
        } else {
            Some(clean_note.to_string())
        };

        let updated = sqlx::query(
            "UPDATE refund_requests
             SET status = 'AUTHORIZED',
                 authorized_by = $2,
                 authorized_at = $3,
                 authorization_note = $4,
                 updated_at = $3
             WHERE id = $1
             RETURNING id, order_id, payment_effect_id, provider_code, provider_payment_id,
                       idempotency_key, currency, requested_amount, captured_amount,
                       status::text AS status, reason, requested_by, authorized_by, authorized_at,
                       authorization_note, provider_refund_id, provider_status, last_error,
                       confirmed_at, created_at, updated_at",
        )
        .bind(refund_id)
        .bind(admin_actor_id)
        .bind(now)
        .bind(&note_opt)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let record = map_refund_row(&updated)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(admin_actor_id),
            "REFUND_AUTHORIZED",
            "REFUND_REQUEST",
            refund_id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "order_id": order_id,
            "requested_amount": record.requested_amount,
            "authorization_note": note_opt,
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        Ok(record)
    }

    /// Claims a refund for execution or takes over an interrupted attempt.
    /// Every claim replaces the token used to persist the result.
    pub async fn claim_refund_for_execution(
        &self,
        refund_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<ClaimedRefundForExecution, PaymentError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let row = sqlx::query(
            "SELECT updated_at, id, order_id, status::text AS status, requested_amount, captured_amount, authorized_by
             FROM refund_requests
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(refund_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| PaymentError::NotFound(format!("refund request {refund_id} not found")))?;

        let status = RefundRequestStatus::from_db_str(row.get::<&str, _>("status"))?;
        let authorized_by: Option<Uuid> = row.get("authorized_by");
        if authorized_by.is_none() {
            return Err(PaymentError::Conflict(
                "Estorno exige autorizacao previa de ADMIN antes de executar (COM-09).".into(),
            ));
        }

        if status == RefundRequestStatus::Confirmed {
            return Err(PaymentError::Conflict(
                "Estorno ja confirmado no provedor.".into(),
            ));
        }
        let last_update: DateTime<Utc> = row.get("updated_at");
        // Allow an interrupted execution to be reconciled after its request could have ended.
        let interrupted = status == RefundRequestStatus::Processing
            && now - last_update >= chrono::Duration::minutes(5);
        if !interrupted && !status.can_transition_to(RefundRequestStatus::Processing) {
            return Err(PaymentError::Conflict(format!(
                "Estorno em estado {} nao pode iniciar execucao agora.",
                status.as_db_str()
            )));
        }

        let was_reconciliation_retry = interrupted
            || matches!(
                status,
                RefundRequestStatus::Unknown | RefundRequestStatus::Failed
            );

        let order_id: Uuid = row.get("order_id");
        let requested_amount: Decimal = row.get("requested_amount");
        let captured_amount: Decimal = row.get("captured_amount");

        if status == RefundRequestStatus::Failed {
            // Re-validate ceiling because FAILED did not consume ceiling while failed
            sqlx::query("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
                .bind(order_id)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            let other_committed: Decimal = sqlx::query_scalar(
                "SELECT COALESCE(SUM(requested_amount), 0)::numeric(14,2)
                 FROM refund_requests
                 WHERE order_id = $1 AND id <> $2 AND status <> 'FAILED'",
            )
            .bind(order_id)
            .bind(refund_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            let open_disputed: Decimal = sqlx::query_scalar(
                "SELECT COALESCE(SUM(disputed_amount), 0)::numeric(14,2)
                 FROM payment_disputes
                 WHERE order_id = $1 AND status = 'OPEN'",
            )
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            validate_refund_ceiling(
                captured_amount,
                other_committed,
                open_disputed,
                requested_amount,
            )?;
        }

        let execution = RefundExecution {
            refund_id,
            token: Uuid::new_v4(),
        };
        let updated = sqlx::query(
            "UPDATE refund_requests
             SET status = 'PROCESSING',
                 last_error = NULL,
                 updated_at = $2,
                 execution_token = $3
             WHERE id = $1
             RETURNING id, order_id, payment_effect_id, provider_code, provider_payment_id,
                       idempotency_key, currency, requested_amount, captured_amount,
                       status::text AS status, reason, requested_by, authorized_by, authorized_at,
                       authorization_note, provider_refund_id, provider_status, last_error,
                       confirmed_at, created_at, updated_at",
        )
        .bind(refund_id)
        .bind(now)
        .bind(execution.token)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let provider_order_id: Option<String> = sqlx::query_scalar(
            "SELECT pa.provider_reference
             FROM payment_attempts pa
             WHERE pa.order_id = $1
               AND pa.provider_mode = 'orders'
               AND pa.provider_reference IS NOT NULL
             ORDER BY pa.attempt_number DESC
             LIMIT 1",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        let refund = map_refund_row(&updated)?;
        tx.commit().await.map_err(db_err)?;

        Ok(ClaimedRefundForExecution {
            execution,
            refund,
            provider_order_id,
            requested_amount_dec: requested_amount,
            captured_amount_dec: captured_amount,
            was_reconciliation_retry,
            prior_outcome_uncertain: interrupted || status == RefundRequestStatus::Unknown,
        })
    }

    pub async fn list_confirmed_provider_refund_ids_for_payment(
        &self,
        provider_payment_id: &str,
    ) -> Result<Vec<String>, PaymentError> {
        let ids = sqlx::query_scalar(
            "SELECT provider_refund_id
             FROM refund_requests
             WHERE provider_payment_id = $1
               AND provider_refund_id IS NOT NULL",
        )
        .bind(provider_payment_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(ids)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn mark_refund_confirmed(
        &self,
        execution: RefundExecution,
        provider_refund_id: &str,
        provider_status: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        let refund_id = execution.refund_id;
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let updated = sqlx::query(
            "UPDATE refund_requests
             SET status = 'CONFIRMED',
                 provider_refund_id = $2,
                 provider_status = $3,
                 last_error = NULL,
                 confirmed_at = $4,
                 updated_at = $4,
                 execution_token = NULL
             WHERE id = $1 AND status = 'PROCESSING' AND execution_token = $5
             RETURNING id, order_id, payment_effect_id, provider_code, provider_payment_id,
                       idempotency_key, currency, requested_amount, captured_amount,
                       status::text AS status, reason, requested_by, authorized_by, authorized_at,
                       authorization_note, provider_refund_id, provider_status, last_error,
                       confirmed_at, created_at, updated_at",
        )
        .bind(refund_id)
        .bind(provider_refund_id)
        .bind(provider_status)
        .bind(now)
        .bind(execution.token)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            PaymentError::Conflict("A execução do estorno foi substituída ou já terminou.".into())
        })?;

        let record = map_refund_row(&updated)?;

        // Resolve only the open REFUND_RECONCILIATION_REQUIRED incident belonging to this refund.
        sqlx::query(
            "UPDATE order_incidents
             SET status = 'RESOLVED',
                 resolved_by = $2,
                 resolution_note = $3,
                 resolved_at = $4
             WHERE order_id = $1
               AND status = 'OPEN'
               AND incident_type = 'REFUND_RECONCILIATION_REQUIRED'
               AND metadata->>'refund_id' = $5",
        )
        .bind(record.order_id)
        .bind(actor_id)
        .bind(format!(
            "Estorno {provider_refund_id} confirmado no provedor"
        ))
        .bind(now)
        .bind(refund_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO order_events (id, order_id, event_type, actor_type, actor_id, note, metadata, created_at)
             VALUES ($1, $2, 'REFUND_CONFIRMED', 'STAFF', $3, $4, $5, $6)",
        )
        .bind(Uuid::new_v4())
        .bind(record.order_id)
        .bind(actor_id)
        .bind(format!(
            "Estorno confirmado no valor de R$ {} (ref. {})",
            record.requested_amount, provider_refund_id
        ))
        .bind(json!({
            "refund_id": refund_id,
            "provider_refund_id": provider_refund_id,
            "requested_amount": record.requested_amount,
        }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "REFUND_CONFIRMED",
            "REFUND_REQUEST",
            refund_id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "order_id": record.order_id,
            "provider_refund_id": provider_refund_id,
            "requested_amount": record.requested_amount,
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        Ok(record)
    }

    pub async fn mark_refund_failed(
        &self,
        execution: RefundExecution,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        let refund_id = execution.refund_id;
        let updated = sqlx::query(
            "UPDATE refund_requests
             SET status = 'FAILED',
                 last_error = $2,
                 updated_at = $3,
                 execution_token = NULL
             WHERE id = $1 AND status = 'PROCESSING' AND execution_token = $4
             RETURNING id, order_id, payment_effect_id, provider_code, provider_payment_id,
                       idempotency_key, currency, requested_amount, captured_amount,
                       status::text AS status, reason, requested_by, authorized_by, authorized_at,
                       authorization_note, provider_refund_id, provider_status, last_error,
                       confirmed_at, created_at, updated_at",
        )
        .bind(refund_id)
        .bind(reason)
        .bind(now)
        .bind(execution.token)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            PaymentError::Conflict("A execução do estorno foi substituída ou já terminou.".into())
        })?;

        map_refund_row(&updated)
    }

    pub async fn mark_refund_unknown(
        &self,
        execution: RefundExecution,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        let refund_id = execution.refund_id;
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let updated = sqlx::query(
            "UPDATE refund_requests
             SET status = 'UNKNOWN',
                 last_error = $2,
                 updated_at = $3,
                 execution_token = NULL
             WHERE id = $1 AND status = 'PROCESSING' AND execution_token = $4
             RETURNING id, order_id, payment_effect_id, provider_code, provider_payment_id,
                       idempotency_key, currency, requested_amount, captured_amount,
                       status::text AS status, reason, requested_by, authorized_by, authorized_at,
                       authorization_note, provider_refund_id, provider_status, last_error,
                       confirmed_at, created_at, updated_at",
        )
        .bind(refund_id)
        .bind(reason)
        .bind(now)
        .bind(execution.token)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            PaymentError::Conflict("A execução do estorno foi substituída ou já terminou.".into())
        })?;

        let record = map_refund_row(&updated)?;

        sqlx::query(
            "INSERT INTO order_incidents (id, order_id, incident_type, status, blocking, provider_payment_id, summary, metadata, created_at)
             VALUES ($1, $2, 'REFUND_RECONCILIATION_REQUIRED', 'OPEN', FALSE, $3, $4, $5, $6)",
        )
        .bind(Uuid::new_v4())
        .bind(record.order_id)
        .bind(&record.provider_payment_id)
        .bind(format!("Estorno {refund_id} em estado incerto (UNKNOWN); conciliar antes de reenviar: {reason}"))
        .bind(json!({ "refund_id": refund_id }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        Ok(record)
    }

    pub async fn get_order_post_sale_summary(
        &self,
        order_id: Uuid,
    ) -> Result<OrderPostSaleSummary, PaymentError> {
        let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM orders WHERE id = $1")
            .bind(order_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        if exists.is_none() {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        let captured_amount: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(amount, 0)::numeric(14,2)
             FROM payment_effects
             WHERE order_id = $1 AND effect_type = 'APPLIED_TO_ORDER'",
        )
        .bind(order_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?
        .unwrap_or(Decimal::ZERO);

        let refund_rows = sqlx::query(
            "SELECT id, order_id, payment_effect_id, provider_code, provider_payment_id,
                    idempotency_key, currency, requested_amount, captured_amount,
                    status::text AS status, reason, requested_by, authorized_by, authorized_at,
                    authorization_note, provider_refund_id, provider_status, last_error,
                    confirmed_at, created_at, updated_at
             FROM refund_requests
             WHERE order_id = $1
             ORDER BY created_at DESC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let mut refunds = Vec::with_capacity(refund_rows.len());
        let mut total_committed = Decimal::ZERO;
        for r in &refund_rows {
            let rec = map_refund_row(r)?;
            if rec.status.consumes_ceiling() {
                total_committed += r.get::<Decimal, _>("requested_amount");
            }
            refunds.push(rec);
        }

        let inspection_rows = sqlx::query(
            "SELECT id, order_id, product_id, quantity, disposition::text AS disposition,
                    is_same_unique_specimen, condition_notes, inspected_by,
                    inventory_movement_id, inspected_at
             FROM return_inspections
             WHERE order_id = $1
             ORDER BY inspected_at DESC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let mut return_inspections = Vec::with_capacity(inspection_rows.len());
        for r in inspection_rows {
            return_inspections.push(ReturnInspectionRecord {
                id: r.get("id"),
                order_id: r.get("order_id"),
                product_id: r.get("product_id"),
                quantity: r.get("quantity"),
                disposition: ReturnInspectionDisposition::from_db_str(r.get("disposition"))?,
                is_same_unique_specimen: r.get("is_same_unique_specimen"),
                condition_notes: r.get("condition_notes"),
                inspected_by: r.get("inspected_by"),
                inventory_movement_id: r.get("inventory_movement_id"),
                inspected_at: r.get("inspected_at"),
            });
        }

        let dispute_rows = sqlx::query(
            "SELECT id, order_id, provider_code, provider_dispute_id, provider_payment_id,
                    disputed_amount, status, reason, evidence_summary, recorded_by,
                    resolved_at, created_at
             FROM payment_disputes
             WHERE order_id = $1
             ORDER BY created_at DESC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let mut disputes = Vec::with_capacity(dispute_rows.len());
        let mut open_disputed = Decimal::ZERO;
        for r in dispute_rows {
            let status: String = r.get("status");
            let amt: Decimal = r.get("disputed_amount");
            if status == "OPEN" {
                open_disputed += amt;
            }
            disputes.push(PaymentDisputeRecord {
                id: r.get("id"),
                order_id: r.get("order_id"),
                provider_code: r.get("provider_code"),
                provider_dispute_id: r.get("provider_dispute_id"),
                provider_payment_id: r.get("provider_payment_id"),
                disputed_amount: format!("{:.2}", amt),
                status,
                reason: r.get("reason"),
                evidence_summary: r.get("evidence_summary"),
                recorded_by: r.get("recorded_by"),
                resolved_at: r.get("resolved_at"),
                created_at: r.get("created_at"),
            });
        }

        let remaining = (captured_amount - total_committed - open_disputed).max(Decimal::ZERO);

        Ok(OrderPostSaleSummary {
            order_id,
            captured_amount: format!("{:.2}", captured_amount),
            total_committed_refunds: format!("{:.2}", total_committed),
            open_disputed_amount: format!("{:.2}", open_disputed),
            remaining_refundable_amount: format!("{:.2}", remaining),
            refunds,
            return_inspections,
            disputes,
        })
    }
}

async fn load_order_sku_demand_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<BTreeMap<Uuid, i32>, PaymentError> {
    let mut demand: BTreeMap<Uuid, i32> = BTreeMap::new();

    let single_rows = sqlx::query(
        "SELECT product_id, quantity
         FROM order_items
         WHERE order_id = $1 AND modality <> 'KIT'",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_err)?;

    for r in single_rows {
        *demand.entry(r.get("product_id")).or_insert(0) += r.get::<i32, _>("quantity");
    }

    let kit_rows = sqlx::query(
        "SELECT okc.component_product_id, okc.total_quantity
         FROM order_kit_components okc
         INNER JOIN order_items oi ON oi.id = okc.order_item_id
         WHERE oi.order_id = $1",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_err)?;

    for r in kit_rows {
        *demand.entry(r.get("component_product_id")).or_insert(0) +=
            r.get::<i32, _>("total_quantity");
    }

    Ok(demand)
}

async fn load_captured_payment_effect_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<Option<(Uuid, String, String, Decimal)>, PaymentError> {
    let row = sqlx::query(
        "SELECT id, provider_code, provider_payment_id, amount
         FROM payment_effects
         WHERE order_id = $1 AND effect_type = 'APPLIED_TO_ORDER'",
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?;

    Ok(row.map(|r| {
        (
            r.get("id"),
            r.get("provider_code"),
            r.get("provider_payment_id"),
            r.get("amount"),
        )
    }))
}

async fn compute_committed_and_disputed_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<(Decimal, Decimal), PaymentError> {
    let committed: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(requested_amount), 0)::numeric(14,2)
         FROM refund_requests
         WHERE order_id = $1 AND status <> 'FAILED'",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_err)?;

    let open_disputed: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(disputed_amount), 0)::numeric(14,2)
         FROM payment_disputes
         WHERE order_id = $1 AND status = 'OPEN'",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_err)?;

    Ok((committed, open_disputed))
}

#[allow(clippy::too_many_arguments)]
async fn insert_refund_request_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
    payment_effect_id: Uuid,
    provider_code: &str,
    provider_payment_id: &str,
    requested_amount: Decimal,
    captured_amount: Decimal,
    reason: &str,
    requested_by: Uuid,
    now: DateTime<Utc>,
) -> Result<RefundRequestRecord, PaymentError> {
    let id = Uuid::new_v4();
    let idempotency_key = format!("ibaretama:refund:{id}");

    let row = sqlx::query(
        "INSERT INTO refund_requests (
            id, order_id, payment_effect_id, provider_code, provider_payment_id,
            idempotency_key, currency, requested_amount, captured_amount, status,
            reason, requested_by, created_at, updated_at
         ) VALUES (
            $1, $2, $3, $4, $5,
            $6, 'BRL', $7, $8, 'REQUESTED',
            $9, $10, $11, $11
         )
         RETURNING id, order_id, payment_effect_id, provider_code, provider_payment_id,
                   idempotency_key, currency, requested_amount, captured_amount,
                   status::text AS status, reason, requested_by, authorized_by, authorized_at,
                   authorization_note, provider_refund_id, provider_status, last_error,
                   confirmed_at, created_at, updated_at",
    )
    .bind(id)
    .bind(order_id)
    .bind(payment_effect_id)
    .bind(provider_code)
    .bind(provider_payment_id)
    .bind(&idempotency_key)
    .bind(requested_amount)
    .bind(captured_amount)
    .bind(reason)
    .bind(requested_by)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_err)?;

    map_refund_row(&row)
}

fn map_refund_row(row: &sqlx::postgres::PgRow) -> Result<RefundRequestRecord, PaymentError> {
    Ok(RefundRequestRecord {
        id: row.get("id"),
        order_id: row.get("order_id"),
        payment_effect_id: row.get("payment_effect_id"),
        provider_code: row.get("provider_code"),
        provider_payment_id: row.get("provider_payment_id"),
        idempotency_key: row.get("idempotency_key"),
        currency: row.get::<String, _>("currency").trim().to_string(),
        requested_amount: format!("{:.2}", row.get::<Decimal, _>("requested_amount")),
        captured_amount: format!("{:.2}", row.get::<Decimal, _>("captured_amount")),
        status: RefundRequestStatus::from_db_str(row.get::<&str, _>("status"))?,
        reason: row.get("reason"),
        requested_by: row.get("requested_by"),
        authorized_by: row.get("authorized_by"),
        authorized_at: row.get("authorized_at"),
        authorization_note: row.get("authorization_note"),
        provider_refund_id: row.get("provider_refund_id"),
        provider_status: row.get("provider_status"),
        last_error: row.get("last_error"),
        confirmed_at: row.get("confirmed_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    matches!(
        err,
        sqlx::Error::Database(db_err) if db_err.code().as_deref() == Some("23505")
    )
}

fn db_err(err: sqlx::Error) -> PaymentError {
    PaymentError::Internal(format!("database error in refund repository: {err}"))
}
