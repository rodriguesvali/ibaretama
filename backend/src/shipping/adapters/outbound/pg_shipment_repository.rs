use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::inventory::{
    adapters::outbound::pg_repository::insert_movement_in_tx,
    domain::{
        InventoryError,
        operations::{InventoryBalances, MovementType},
    },
};
use crate::orders::domain::{OrderAddressSnapshot, OrderShippingSnapshot, OrderStatus};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};
use crate::shipping::{
    application::fulfillment_ports::{LabelLineItem, ProviderTrackingEvent},
    domain::{
        ShippingError,
        shipment::{
            ComplianceDocumentRecord, ComplianceDocumentType, DispatchGateInput,
            ShipmentIncidentRecord, ShipmentIncidentType, ShipmentStatus, TrackingEventRecord,
            compute_next_tracking_sync, validate_dispatch_gates,
        },
    },
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ShipmentRecord {
    pub id: Uuid,
    pub order_id: Uuid,
    pub order_public_number: String,
    pub status: ShipmentStatus,
    pub version: i64,
    pub provider_code: String,
    pub service_code: String,
    pub service_name: String,
    pub carrier: String,
    pub quoted_shipping_amount: String,
    pub actual_label_cost: Option<String>,
    pub cost_divergence_approved: bool,
    pub cost_divergence_note: Option<String>,
    pub measured_weight_grams: Option<i32>,
    pub measured_length_cm: Option<String>,
    pub measured_width_cm: Option<String>,
    pub measured_height_cm: Option<String>,
    pub bare_root_inspected: bool,
    pub provider_cart_id: Option<String>,
    pub provider_protocol: Option<String>,
    pub tracking_code: Option<String>,
    pub label_url: Option<String>,
    pub handoff_evidence: Option<String>,
    pub shipped_at: Option<DateTime<Utc>>,
    pub delivery_evidence: Option<String>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub cancellation_reason: Option<String>,
    pub last_tracking_sync_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub tracking_events: Vec<TrackingEventRecord>,
    pub incidents: Vec<ShipmentIncidentRecord>,
}

#[derive(Debug, Clone)]
pub struct ShipmentLabelPrepData {
    pub shipment: ShipmentRecord,
    pub order_public_number: String,
    pub destination: OrderAddressSnapshot,
    pub weight_grams: i32,
    pub length_cm: Decimal,
    pub width_cm: Decimal,
    pub height_cm: Decimal,
    pub declared_value: Decimal,
    pub invoice_key: Option<String>,
    pub items: Vec<LabelLineItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AdminOrderListItem {
    pub id: Uuid,
    pub public_number: String,
    pub customer_id: Uuid,
    pub status: OrderStatus,
    pub items_subtotal: String,
    pub shipping_amount: String,
    pub total_amount: String,
    pub item_count: i64,
    pub open_blocking_incidents: i64,
    pub active_shipment_id: Option<Uuid>,
    pub active_shipment_status: Option<ShipmentStatus>,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct PrepareShipmentInput {
    pub order_id: Uuid,
    pub actor_id: Uuid,
    pub measured_weight_grams: i32,
    pub measured_length_cm: Decimal,
    pub measured_width_cm: Decimal,
    pub measured_height_cm: Decimal,
    pub bare_root_inspected: bool,
    pub request_id: Option<String>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PgShipmentRepository {
    pool: PgPool,
}

impl PgShipmentRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list_admin_orders(
        &self,
        status_filter: Option<OrderStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<AdminOrderListItem>, ShippingError> {
        let rows = if let Some(st) = status_filter {
            sqlx::query(
                "SELECT o.id, o.public_number, o.customer_id, o.status::text AS status,
                        o.items_subtotal, o.shipping_amount, o.total_amount,
                        o.created_at, o.paid_at,
                        COALESCE((SELECT SUM(quantity) FROM order_items WHERE order_id = o.id), 0)::bigint AS item_count,
                        (SELECT COUNT(*) FROM order_incidents WHERE order_id = o.id AND status = 'OPEN' AND blocking = TRUE)::bigint
                          + (SELECT COUNT(*) FROM stock_incidents WHERE order_id = o.id AND status = 'OPEN'::stock_incident_status AND blocking = TRUE)::bigint
                          AS open_blocking_incidents,
                        s.id AS active_shipment_id,
                        s.status::text AS active_shipment_status
                 FROM orders o
                 LEFT JOIN shipments s ON s.order_id = o.id AND s.status <> 'CANCELLED'::shipment_status
                 WHERE o.status = $1::order_status
                 ORDER BY o.created_at DESC, o.id DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(st.as_db_str())
            .bind(limit.clamp(1, 100))
            .bind(offset.max(0))
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                "SELECT o.id, o.public_number, o.customer_id, o.status::text AS status,
                        o.items_subtotal, o.shipping_amount, o.total_amount,
                        o.created_at, o.paid_at,
                        COALESCE((SELECT SUM(quantity) FROM order_items WHERE order_id = o.id), 0)::bigint AS item_count,
                        (SELECT COUNT(*) FROM order_incidents WHERE order_id = o.id AND status = 'OPEN' AND blocking = TRUE)::bigint
                          + (SELECT COUNT(*) FROM stock_incidents WHERE order_id = o.id AND status = 'OPEN'::stock_incident_status AND blocking = TRUE)::bigint
                          AS open_blocking_incidents,
                        s.id AS active_shipment_id,
                        s.status::text AS active_shipment_status
                 FROM orders o
                 LEFT JOIN shipments s ON s.order_id = o.id AND s.status <> 'CANCELLED'::shipment_status
                 ORDER BY o.created_at DESC, o.id DESC
                 LIMIT $1 OFFSET $2",
            )
            .bind(limit.clamp(1, 100))
            .bind(offset.max(0))
            .fetch_all(&self.pool)
            .await
        }
        .map_err(|e| ShippingError::Internal(format!("failed to list admin orders: {e}")))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let status_str: String = r
                .try_get("status")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let active_ship_status: Option<String> = r
                .try_get("active_shipment_status")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let sub: Decimal = r
                .try_get("items_subtotal")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let ship_amt: Decimal = r
                .try_get("shipping_amount")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let tot: Decimal = r
                .try_get("total_amount")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;

            out.push(AdminOrderListItem {
                id: r
                    .try_get("id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                public_number: r
                    .try_get("public_number")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                customer_id: r
                    .try_get("customer_id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                status: OrderStatus::from_db_str(&status_str)
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                items_subtotal: format!("{sub:.2}"),
                shipping_amount: format!("{ship_amt:.2}"),
                total_amount: format!("{tot:.2}"),
                item_count: r
                    .try_get("item_count")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                open_blocking_incidents: r
                    .try_get("open_blocking_incidents")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                active_shipment_id: r
                    .try_get("active_shipment_id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                active_shipment_status: active_ship_status
                    .as_deref()
                    .map(ShipmentStatus::from_db_str)
                    .transpose()?,
                created_at: r
                    .try_get("created_at")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                paid_at: r
                    .try_get("paid_at")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
            });
        }
        Ok(out)
    }

    pub async fn list_order_compliance_documents(
        &self,
        order_id: Uuid,
    ) -> Result<Vec<ComplianceDocumentRecord>, ShippingError> {
        let rows = sqlx::query(
            "SELECT id, order_id, document_type, reference_code, external_uri, notes, recorded_by, created_at
             FROM order_compliance_documents
             WHERE order_id = $1
             ORDER BY created_at DESC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let doc_type_str: String = r
                .try_get("document_type")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            out.push(ComplianceDocumentRecord {
                id: r
                    .try_get("id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                order_id: r
                    .try_get("order_id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                document_type: ComplianceDocumentType::from_db_str(&doc_type_str)?,
                reference_code: r
                    .try_get("reference_code")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                external_uri: r
                    .try_get("external_uri")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                notes: r
                    .try_get("notes")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                recorded_by: r
                    .try_get("recorded_by")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                created_at: r
                    .try_get("created_at")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
            });
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_compliance_document(
        &self,
        order_id: Uuid,
        doc_type: ComplianceDocumentType,
        reference_code: &str,
        external_uri: Option<&str>,
        notes: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ComplianceDocumentRecord, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM orders WHERE id = $1")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        if exists.is_none() {
            return Err(ShippingError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO order_compliance_documents (
                id, order_id, document_type, reference_code, external_uri, notes, recorded_by, created_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(order_id)
        .bind(doc_type.as_db_str())
        .bind(reference_code)
        .bind(external_uri)
        .bind(notes)
        .bind(actor_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if e.as_database_error().and_then(|d| d.code()).as_deref() == Some("23505") {
                ShippingError::Conflict(
                    "Documento com este tipo e referencia ja registrado para o pedido.".into(),
                )
            } else {
                ShippingError::Internal(e.to_string())
            }
        })?;

        let audit = AuditEntry::new(
            AuditActor::User(actor_id),
            "COMPLIANCE_DOCUMENT_RECORDED",
            "order",
            order_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id).with_metadata(json!({
                "document_id": id,
                "document_type": doc_type.as_db_str(),
            }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        Ok(ComplianceDocumentRecord {
            id,
            order_id,
            document_type: doc_type,
            reference_code: reference_code.to_string(),
            external_uri: external_uri.map(ToString::to_string),
            notes: notes.to_string(),
            recorded_by: actor_id,
            created_at: now,
        })
    }

    /// Creates or updates the single active Shipment in `PREPARING` and transitions `Order: PAID -> PREPARING`.
    pub async fn start_preparation(
        &self,
        input: &PrepareShipmentInput,
    ) -> Result<ShipmentRecord, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let Some(order_row) = sqlx::query(
            "SELECT id, public_number, status::text AS status, shipping_amount, shipping_snapshot
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(input.order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "order {} not found",
                input.order_id
            )));
        };

        let status_str: String = order_row
            .try_get("status")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let order_status = OrderStatus::from_db_str(&status_str)
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        if !matches!(order_status, OrderStatus::Paid | OrderStatus::Preparing) {
            return Err(ShippingError::Conflict(format!(
                "Somente pedidos PAID ou PREPARING podem iniciar preparacao (atual: {}).",
                order_status.as_db_str()
            )));
        }

        // LOG-06 / COM-05: Block preparation if there are OPEN blocking order or stock incidents!
        let (order_inc, stock_inc) =
            count_blocking_order_stock_incidents_in_tx(&mut tx, input.order_id).await?;
        if order_inc > 0 || stock_inc > 0 {
            return Err(ShippingError::Conflict(
                "Preparacao bloqueada: existem ocorrencias ou deficits de estoque comprometido em aberto (LOG-06)."
                    .into(),
            ));
        }

        let existing_active: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id, status::text FROM shipments
             WHERE order_id = $1 AND status <> 'CANCELLED'::shipment_status
             FOR UPDATE",
        )
        .bind(input.order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let shipment_id = if let Some((existing_id, existing_status)) = existing_active {
            let st = ShipmentStatus::from_db_str(&existing_status)?;
            if !matches!(st, ShipmentStatus::Pending | ShipmentStatus::Preparing) {
                return Err(ShippingError::Conflict(format!(
                    "Ja existe expedicao ativa em estado {} para este pedido; cancele antes de reemitir (LOG-05).",
                    st.as_db_str()
                )));
            }
            sqlx::query(
                "UPDATE shipments
                 SET status = 'PREPARING'::shipment_status,
                     version = version + 1,
                     measured_weight_grams = $2,
                     measured_length_cm = $3,
                     measured_width_cm = $4,
                     measured_height_cm = $5,
                     bare_root_inspected = $6,
                     updated_at = $7
                 WHERE id = $1",
            )
            .bind(existing_id)
            .bind(input.measured_weight_grams)
            .bind(input.measured_length_cm)
            .bind(input.measured_width_cm)
            .bind(input.measured_height_cm)
            .bind(input.bare_root_inspected)
            .bind(input.now)
            .execute(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
            existing_id
        } else {
            let shipping_json: serde_json::Value = order_row
                .try_get("shipping_snapshot")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let shipping_snap: OrderShippingSnapshot = serde_json::from_value(shipping_json)
                .map_err(|e| ShippingError::Internal(format!("invalid shipping_snapshot: {e}")))?;
            let quoted_shipping: Decimal = order_row
                .try_get("shipping_amount")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;

            let new_id = Uuid::new_v4();
            let idem_key = format!("ship:{}:{new_id}", input.order_id);
            sqlx::query(
                "INSERT INTO shipments (
                    id, order_id, status, version, provider_code, service_code, service_name, carrier,
                    quoted_shipping_amount, measured_weight_grams, measured_length_cm,
                    measured_width_cm, measured_height_cm, bare_root_inspected,
                    idempotency_key, created_at, updated_at
                 ) VALUES (
                    $1, $2, 'PREPARING'::shipment_status, 1, $3, $4, $5, $6,
                    $7, $8, $9, $10, $11, $12, $13, $14, $14
                 )",
            )
            .bind(new_id)
            .bind(input.order_id)
            .bind(&shipping_snap.provider_code)
            .bind(&shipping_snap.service_code)
            .bind(&shipping_snap.service_name)
            .bind(&shipping_snap.carrier)
            .bind(quoted_shipping)
            .bind(input.measured_weight_grams)
            .bind(input.measured_length_cm)
            .bind(input.measured_width_cm)
            .bind(input.measured_height_cm)
            .bind(input.bare_root_inspected)
            .bind(&idem_key)
            .bind(input.now)
            .execute(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
            new_id
        };

        if order_status == OrderStatus::Paid {
            sqlx::query(
                "UPDATE orders
                 SET status = 'PREPARING'::order_status, version = version + 1, updated_at = $2
                 WHERE id = $1 AND status = 'PAID'::order_status",
            )
            .bind(input.order_id)
            .bind(input.now)
            .execute(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

            sqlx::query(
                "INSERT INTO order_events (
                    id, order_id, event_type, from_status, to_status,
                    actor_type, actor_id, note, metadata, created_at
                 ) VALUES (
                    $1, $2, 'ORDER_PREPARING', 'PAID'::order_status, 'PREPARING'::order_status,
                    'STAFF', $3, 'Preparacao em raiz nua iniciada pela gestora', '{}'::jsonb, $4
                 )",
            )
            .bind(Uuid::new_v4())
            .bind(input.order_id)
            .bind(input.actor_id)
            .bind(input.now)
            .execute(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        }

        let audit = AuditEntry::new(
            AuditActor::User(input.actor_id),
            "SHIPMENT_PREPARING_STARTED",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(input.request_id.clone())
                .with_metadata(json!({
                    "order_id": input.order_id,
                    "bare_root_inspected": input.bare_root_inspected,
                    "measured_weight_grams": input.measured_weight_grams,
                }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        self.load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::Internal("shipment disappeared after commit".into()))
    }

    pub async fn approve_cost_divergence(
        &self,
        shipment_id: Uuid,
        actor_id: Uuid,
        note: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let updated = sqlx::query(
            "UPDATE shipments
             SET cost_divergence_approved_by = $2,
                 cost_divergence_note = $3,
                 version = version + 1,
                 updated_at = $4
             WHERE id = $1 AND status <> 'CANCELLED'::shipment_status",
        )
        .bind(shipment_id)
        .bind(actor_id)
        .bind(note)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        if updated.rows_affected() == 0 {
            return Err(ShippingError::NotFound(format!(
                "active shipment {shipment_id} not found"
            )));
        }

        let audit = AuditEntry::new(
            AuditActor::User(actor_id),
            "SHIPMENT_COST_DIVERGENCE_APPROVED",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id)
                .with_metadata(json!({ "note": note }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        self.load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))
    }

    /// Validates all LOG-01/04/06/10 gates, transitions `PREPARING -> LABEL_PENDING` (durable intent)
    /// BEFORE any external Melhor Envio call, and returns payload data needed outside DB locks.
    /// If already `LABEL_READY`/`SHIPPED`/`DELIVERED`, returns immediately without mutating (safe reprint!).
    pub async fn prepare_durable_label_intent(
        &self,
        shipment_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<ShipmentLabelPrepData, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        // Canonical lock order (DAT-02): read order_id without lock first, then lock
        // orders BEFORE shipments to prevent deadlocks with cancellation/preparation.
        let Some(order_id): Option<Uuid> =
            sqlx::query_scalar("SELECT order_id FROM shipments WHERE id = $1")
                .bind(shipment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let Some(order_row) = sqlx::query(
            "SELECT public_number, status::text AS order_status, items_subtotal, address_snapshot
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "order {order_id} not found"
            )));
        };

        let Some(row) = sqlx::query(
            "SELECT id, order_id, status::text AS ship_status, bare_root_inspected,
                    quoted_shipping_amount, actual_label_cost,
                    cost_divergence_approved_by, measured_weight_grams,
                    measured_length_cm, measured_width_cm, measured_height_cm
             FROM shipments
             WHERE id = $1 AND order_id = $2
             FOR UPDATE",
        )
        .bind(shipment_id)
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let ship_status = ShipmentStatus::from_db_str(
            row.try_get::<String, _>("ship_status")
                .map_err(|e| ShippingError::Internal(e.to_string()))?
                .as_str(),
        )?;

        if ship_status == ShipmentStatus::Cancelled {
            return Err(ShippingError::Conflict(
                "Etiqueta CANCELLED nunca pode ser impressa ou reutilizada (LOG-04).".into(),
            ));
        }

        let order_public_number: String = order_row
            .try_get("public_number")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let order_status = OrderStatus::from_db_str(
            order_row
                .try_get::<String, _>("order_status")
                .map_err(|e| ShippingError::Internal(e.to_string()))?
                .as_str(),
        )
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        // Check gates if not already LABEL_READY/SHIPPED/DELIVERED
        let docs = load_compliance_docs_in_tx(&mut tx, order_id).await?;
        if matches!(
            ship_status,
            ShipmentStatus::Pending | ShipmentStatus::Preparing | ShipmentStatus::LabelPending
        ) {
            let (order_inc, stock_inc) =
                count_blocking_order_stock_incidents_in_tx(&mut tx, order_id).await?;
            let ship_inc: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM shipment_incidents
                 WHERE shipment_id = $1 AND status = 'OPEN' AND blocking = TRUE",
            )
            .bind(shipment_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

            validate_dispatch_gates(&DispatchGateInput {
                order_status,
                bare_root_inspected: row
                    .try_get("bare_root_inspected")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                open_blocking_order_incidents: order_inc,
                open_blocking_stock_incidents: stock_inc,
                open_blocking_shipment_incidents: ship_inc,
                compliance_document_types: docs.iter().map(|(t, _)| *t).collect(),
                quoted_shipping_amount: row
                    .try_get("quoted_shipping_amount")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                actual_label_cost: row
                    .try_get("actual_label_cost")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                cost_divergence_approved: row
                    .try_get::<Option<Uuid>, _>("cost_divergence_approved_by")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?
                    .is_some(),
            })?;

            if ship_status == ShipmentStatus::Preparing {
                sqlx::query(
                    "UPDATE shipments
                     SET status = 'LABEL_PENDING'::shipment_status,
                         version = version + 1,
                         updated_at = $2
                     WHERE id = $1",
                )
                .bind(shipment_id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            }
        }

        let weight_grams: i32 = row
            .try_get::<Option<i32>, _>("measured_weight_grams")
            .map_err(|e| ShippingError::Internal(e.to_string()))?
            .ok_or_else(|| {
                ShippingError::Conflict(
                    "Confirme o peso e dimensoes da caixa antes de gerar a etiqueta (LOG-02/04)."
                        .into(),
                )
            })?;
        let length_cm: Decimal = row
            .try_get::<Option<Decimal>, _>("measured_length_cm")
            .map_err(|e| ShippingError::Internal(e.to_string()))?
            .ok_or_else(|| {
                ShippingError::Conflict(
                    "Confirme o comprimento medido da caixa antes de gerar a etiqueta (LOG-02/04)."
                        .into(),
                )
            })?;
        let width_cm: Decimal = row
            .try_get::<Option<Decimal>, _>("measured_width_cm")
            .map_err(|e| ShippingError::Internal(e.to_string()))?
            .ok_or_else(|| {
                ShippingError::Conflict(
                    "Confirme a largura medida da caixa antes de gerar a etiqueta (LOG-02/04)."
                        .into(),
                )
            })?;
        let height_cm: Decimal = row
            .try_get::<Option<Decimal>, _>("measured_height_cm")
            .map_err(|e| ShippingError::Internal(e.to_string()))?
            .ok_or_else(|| {
                ShippingError::Conflict(
                    "Confirme a altura medida da caixa antes de gerar a etiqueta (LOG-02/04)."
                        .into(),
                )
            })?;
        let declared_value: Decimal = order_row
            .try_get("items_subtotal")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let destination: OrderAddressSnapshot = serde_json::from_value(
            order_row
                .try_get("address_snapshot")
                .map_err(|e| ShippingError::Internal(e.to_string()))?,
        )
        .map_err(|e| ShippingError::Internal(format!("invalid address_snapshot: {e}")))?;

        let invoice_key = docs
            .iter()
            .find(|(t, _)| *t == ComplianceDocumentType::NfeAccessKey)
            .map(|(_, ref_code)| ref_code.clone());

        let item_rows = sqlx::query(
            "SELECT product_name, quantity, unit_price FROM order_items WHERE order_id = $1",
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let mut items = Vec::with_capacity(item_rows.len());
        for ir in item_rows {
            items.push(LabelLineItem {
                name: ir
                    .try_get("product_name")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                quantity: ir
                    .try_get("quantity")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                unitary_value: ir
                    .try_get("unit_price")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
            });
        }

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let shipment = self
            .load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))?;

        Ok(ShipmentLabelPrepData {
            shipment,
            order_public_number,
            destination,
            weight_grams,
            length_cm,
            width_cm,
            height_cm,
            declared_value,
            invoice_key,
            items,
        })
    }

    pub async fn claim_provider_cart_creation(
        &self,
        shipment_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), ShippingError> {
        let claimed = sqlx::query(
            "UPDATE shipments SET label_cart_creation_claimed_at = $2
             WHERE id = $1 AND status = 'LABEL_PENDING'
               AND provider_cart_id IS NULL
               AND (label_cart_creation_claimed_at IS NULL OR label_cart_creation_claimed_at <= $2 - INTERVAL '5 minutes')",
        )
        .bind(shipment_id)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|err| ShippingError::Internal(err.to_string()))?;
        if claimed.rows_affected() != 1 {
            return Err(ShippingError::Conflict(
                "A criação do carrinho da etiqueta já está em andamento.".into(),
            ));
        }
        Ok(())
    }

    pub async fn release_provider_cart_creation(
        &self,
        shipment_id: Uuid,
        started_at: DateTime<Utc>,
    ) -> Result<(), ShippingError> {
        sqlx::query(
            "UPDATE shipments SET label_cart_creation_claimed_at = NULL
             WHERE id = $1 AND status = 'LABEL_PENDING' AND provider_cart_id IS NULL
               AND label_cart_creation_claimed_at = $2",
        )
        .bind(shipment_id)
        .bind(started_at)
        .execute(&self.pool)
        .await
        .map_err(|err| ShippingError::Internal(err.to_string()))?;
        Ok(())
    }

    pub async fn persist_provider_cart_id(
        &self,
        shipment_id: Uuid,
        provider_cart_id: &str,
        provider_protocol: Option<&str>,
        actual_price: Option<Decimal>,
        now: DateTime<Utc>,
    ) -> Result<(), ShippingError> {
        let updated = sqlx::query(
            "UPDATE shipments
             SET provider_cart_id = $2,
                 provider_protocol = COALESCE($3, provider_protocol),
                 actual_label_cost = COALESCE($4, actual_label_cost),
                 updated_at = $5,
                 label_cart_creation_claimed_at = NULL
             WHERE id = $1 AND status = 'LABEL_PENDING' AND provider_cart_id IS NULL
               AND label_cart_creation_claimed_at = $5",
        )
        .bind(shipment_id)
        .bind(provider_cart_id)
        .bind(provider_protocol)
        .bind(actual_price)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        if updated.rows_affected() != 1 {
            return Err(ShippingError::Conflict(
                "A tentativa de compra da etiqueta perdeu a autorização para continuar.".into(),
            ));
        }
        Ok(())
    }

    /// A persisted cart can be checked out once. After this transition, retries reconcile it.
    pub async fn try_start_label_purchase(
        &self,
        shipment_id: Uuid,
        provider_cart_id: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ShippingError> {
        let updated = sqlx::query(
            "UPDATE shipments SET label_purchase_started_at = $3, updated_at = $3
             WHERE id = $1 AND provider_cart_id = $2 AND status = 'LABEL_PENDING'
               AND label_purchase_started_at IS NULL",
        )
        .bind(shipment_id)
        .bind(provider_cart_id)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|err| ShippingError::Internal(err.to_string()))?;

        Ok(updated.rows_affected() == 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn mark_label_ready(
        &self,
        shipment_id: Uuid,
        provider_cart_id: &str,
        provider_protocol: Option<&str>,
        tracking_code: Option<&str>,
        label_url: &str,
        actual_price: Option<Decimal>,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let update_res = sqlx::query(
            "UPDATE shipments
             SET status = 'LABEL_READY'::shipment_status,
                 version = version + 1,
                 provider_cart_id = $2,
                 provider_protocol = COALESCE($3, provider_protocol),
                 tracking_code = COALESCE($4, tracking_code),
                 label_url = $5,
                 actual_label_cost = COALESCE($6, actual_label_cost),
                 label_purchased_at = COALESCE(label_purchased_at, $7),
                 updated_at = $7
             WHERE id = $1 AND status IN ('LABEL_PENDING'::shipment_status, 'LABEL_READY'::shipment_status)",
        )
        .bind(shipment_id)
        .bind(provider_cart_id)
        .bind(provider_protocol)
        .bind(tracking_code)
        .bind(label_url)
        .bind(actual_price)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        if update_res.rows_affected() != 1 {
            return Err(ShippingError::Conflict(
                "Expedicao nao esta mais elegivel para receber etiqueta (possivel cancelamento concorrente)."
                    .into(),
            ));
        }

        let audit = AuditEntry::new(
            AuditActor::User(actor_id),
            "SHIPMENT_LABEL_READY",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id).with_metadata(json!({
                "provider_cart_id": provider_cart_id,
                "actual_label_cost": actual_price.map(|d| format!("{d:.2}")),
            }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        self.load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))
    }

    /// LOG-04 / DOM-07 / LOG-06 / LOG-10:
    /// Confirms physical carrier handoff in a SINGLE PostgreSQL ACID transaction:
    /// - Revalidates all dispatch gates (no blocking order/stock incidents, bare-root inspected, compliance docs, cost divergence)
    /// - Locks inventories in ascending `product_id` order and applies `MovementType::Shipment` (`physical -= q`, `sold -= q`) ONCE!
    /// - Transitions `Shipment: LABEL_READY -> SHIPPED` and `Order: PREPARING -> SHIPPED`!
    /// - Repeated dispatch calls NEVER deduct stock a second time!
    #[allow(clippy::too_many_arguments)]
    pub async fn confirm_physical_handoff(
        &self,
        shipment_id: Uuid,
        tracking_code: Option<&str>,
        handoff_evidence: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let trimmed_evidence = handoff_evidence.trim();
        if trimmed_evidence.is_empty() {
            return Err(ShippingError::InvalidInput(
                "Evidencia fisica de postagem (codigo/data/comprovante) e obrigatoria (LOG-04)."
                    .into(),
            ));
        }

        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        // Global canonical lock order (anti-deadlock across cancel x dispatch):
        // 1. orders FOR UPDATE -> 2. shipments FOR UPDATE -> 3. inventories (product_id ASC) FOR UPDATE
        let Some(order_id) =
            sqlx::query_scalar::<_, Uuid>("SELECT order_id FROM shipments WHERE id = $1")
                .bind(shipment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let order_row = sqlx::query(
            "SELECT public_number, status::text AS order_status
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let Some(row) = sqlx::query(
            "SELECT id, order_id, status::text AS ship_status, bare_root_inspected,
                    quoted_shipping_amount, actual_label_cost, cost_divergence_approved_by
             FROM shipments
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(shipment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let ship_status = ShipmentStatus::from_db_str(
            row.try_get::<String, _>("ship_status")
                .map_err(|e| ShippingError::Internal(e.to_string()))?
                .as_str(),
        )?;

        // Idempotent guard: already SHIPPED/DELIVERED -> return without second stock deduction! (LOG-04)
        if matches!(
            ship_status,
            ShipmentStatus::Shipped | ShipmentStatus::Delivered
        ) {
            tx.commit()
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            return self.load_shipment_by_id(shipment_id).await?.ok_or_else(|| {
                ShippingError::NotFound(format!("shipment {shipment_id} not found"))
            });
        }

        if ship_status != ShipmentStatus::LabelReady {
            return Err(ShippingError::Conflict(format!(
                "Despacho fisico exige etiqueta pronta (LABEL_READY); estado atual: {}.",
                ship_status.as_db_str()
            )));
        }

        let public_number: String = order_row
            .try_get("public_number")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let order_status = OrderStatus::from_db_str(
            order_row
                .try_get::<String, _>("order_status")
                .map_err(|e| ShippingError::Internal(e.to_string()))?
                .as_str(),
        )
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        // Revalidate ALL gates inside the same ACID lock before deducting physical stock!
        let docs = load_compliance_docs_in_tx(&mut tx, order_id).await?;
        let (order_inc, stock_inc) =
            count_blocking_order_stock_incidents_in_tx(&mut tx, order_id).await?;
        let ship_inc: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM shipment_incidents
             WHERE shipment_id = $1 AND status = 'OPEN' AND blocking = TRUE",
        )
        .bind(shipment_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        validate_dispatch_gates(&DispatchGateInput {
            order_status,
            bare_root_inspected: row
                .try_get("bare_root_inspected")
                .map_err(|e| ShippingError::Internal(e.to_string()))?,
            open_blocking_order_incidents: order_inc,
            open_blocking_stock_incidents: stock_inc,
            open_blocking_shipment_incidents: ship_inc,
            compliance_document_types: docs.iter().map(|(t, _)| *t).collect(),
            quoted_shipping_amount: row
                .try_get("quoted_shipping_amount")
                .map_err(|e| ShippingError::Internal(e.to_string()))?,
            actual_label_cost: row
                .try_get("actual_label_cost")
                .map_err(|e| ShippingError::Internal(e.to_string()))?,
            cost_divergence_approved: row
                .try_get::<Option<Uuid>, _>("cost_divergence_approved_by")
                .map_err(|e| ShippingError::Internal(e.to_string()))?
                .is_some(),
        })?;

        // Expand order items + kit components into consolidated physical SKU quantities in ascending product_id order
        let sku_demands = load_order_physical_sku_quantities_in_tx(&mut tx, order_id).await?;
        for (product_id, qty) in sku_demands {
            let inv_row = sqlx::query(
                "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
                 FROM inventories
                 WHERE product_id = $1
                 FOR UPDATE",
            )
            .bind(product_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

            let before = InventoryBalances::new(
                inv_row
                    .try_get("physical_qty")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                inv_row
                    .try_get("reserved_qty")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                inv_row
                    .try_get("sold_qty")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                inv_row
                    .try_get("reserved_deficit_qty")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                inv_row
                    .try_get("sold_deficit_qty")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
            )
            .map_err(map_inv_err)?;

            let after = before.apply_shipment(qty).map_err(map_inv_err)?;

            sqlx::query(
                "UPDATE inventories
                 SET physical_qty = $2, sold_qty = $3, updated_at = $4
                 WHERE product_id = $1",
            )
            .bind(product_id)
            .bind(after.physical)
            .bind(after.sold)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

            insert_movement_in_tx(
                &mut tx,
                product_id,
                MovementType::Shipment,
                qty,
                before,
                after,
                "USER",
                Some(actor_id),
                &format!(
                    "Saida fisica de expedicao do pedido {public_number} ({trimmed_evidence})"
                ),
                Some(shipment_id),
                Some(order_id),
            )
            .await
            .map_err(map_inv_err)?;
        }

        let next_sync = compute_next_tracking_sync(now, 0);
        sqlx::query(
            "UPDATE shipments
             SET status = 'SHIPPED'::shipment_status,
                 version = version + 1,
                 tracking_code = COALESCE($2, tracking_code),
                 handoff_evidence = $3,
                 shipped_by = $4,
                 shipped_at = $5,
                 next_tracking_sync_at = $6,
                 updated_at = $5
             WHERE id = $1",
        )
        .bind(shipment_id)
        .bind(tracking_code.map(str::trim).filter(|s| !s.is_empty()))
        .bind(trimmed_evidence)
        .bind(actor_id)
        .bind(now)
        .bind(next_sync)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        sqlx::query(
            "INSERT INTO shipment_tracking_events (
                id, shipment_id, status_code, description, occurred_at, source, created_at
             ) VALUES ($1, $2, 'POSTED', $3, $4, 'STAFF', $4)
             ON CONFLICT (shipment_id, status_code, occurred_at, description) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(shipment_id)
        .bind(format!(
            "Objeto postado/entregue a transportadora: {trimmed_evidence}"
        ))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        sqlx::query(
            "UPDATE orders
             SET status = 'SHIPPED'::order_status, version = version + 1, updated_at = $2
             WHERE id = $1 AND status IN ('PAID'::order_status, 'PREPARING'::order_status)",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        sqlx::query(
            "INSERT INTO order_events (
                id, order_id, event_type, from_status, to_status,
                actor_type, actor_id, note, metadata, created_at
             ) VALUES (
                $1, $2, 'ORDER_SHIPPED', $3::order_status, 'SHIPPED'::order_status,
                'STAFF', $4, $5, $6, $7
             )",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(order_status.as_db_str())
        .bind(actor_id)
        .bind(format!(
            "Pedido despachado em raiz nua ({trimmed_evidence})"
        ))
        .bind(json!({ "shipment_id": shipment_id, "tracking_code": tracking_code }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let audit = AuditEntry::new(
            AuditActor::User(actor_id),
            "SHIPMENT_DISPATCHED_PHYSICAL_HANDOFF",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id).with_metadata(json!({
                "order_id": order_id,
                "public_number": public_number,
                "tracking_code": tracking_code,
            }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        self.load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))
    }

    pub async fn confirm_delivery(
        &self,
        shipment_id: Uuid,
        delivery_evidence: &str,
        actor: Option<Uuid>,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let trimmed = delivery_evidence.trim();
        if trimmed.is_empty() {
            return Err(ShippingError::InvalidInput(
                "Evidencia de entrega e obrigatoria para concluir DELIVERED (LOG-05).".into(),
            ));
        }

        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        // Canonical lock order (DAT-02): read order_id without lock first, then lock
        // orders BEFORE shipments to prevent deadlocks with post-sale order updates.
        let Some(order_id): Option<Uuid> =
            sqlx::query_scalar("SELECT order_id FROM shipments WHERE id = $1")
                .bind(shipment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        sqlx::query("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let Some(status_str): Option<String> = sqlx::query_scalar(
            "SELECT status::text FROM shipments WHERE id = $1 AND order_id = $2 FOR UPDATE",
        )
        .bind(shipment_id)
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let status = ShipmentStatus::from_db_str(&status_str)?;
        if status == ShipmentStatus::Delivered {
            tx.commit()
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            return self.load_shipment_by_id(shipment_id).await?.ok_or_else(|| {
                ShippingError::NotFound(format!("shipment {shipment_id} not found"))
            });
        }
        if status != ShipmentStatus::Shipped {
            return Err(ShippingError::Conflict(format!(
                "Entrega so pode ser confirmada a partir de SHIPPED (atual: {}).",
                status.as_db_str()
            )));
        }

        sqlx::query(
            "UPDATE shipments
             SET status = 'DELIVERED'::shipment_status,
                 version = version + 1,
                 delivery_evidence = $2,
                 delivered_at = $3,
                 next_tracking_sync_at = NULL,
                 updated_at = $3
             WHERE id = $1",
        )
        .bind(shipment_id)
        .bind(trimmed)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        sqlx::query(
            "UPDATE orders
             SET status = 'DELIVERED'::order_status, version = version + 1, updated_at = $2
             WHERE id = $1 AND status = 'SHIPPED'::order_status",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        sqlx::query(
            "INSERT INTO order_events (
                id, order_id, event_type, from_status, to_status,
                actor_type, actor_id, note, metadata, created_at
             ) VALUES (
                $1, $2, 'ORDER_DELIVERED', 'SHIPPED'::order_status, 'DELIVERED'::order_status,
                $3, $4, $5, '{}'::jsonb, $6
             )",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(if actor.is_some() { "STAFF" } else { "SYSTEM" })
        .bind(actor)
        .bind(format!("Entrega confirmada com evidencia: {trimmed}"))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let audit_actor = match actor {
            Some(uid) => AuditActor::User(uid),
            None => AuditActor::System,
        };
        let audit = AuditEntry::new(
            audit_actor,
            "SHIPMENT_DELIVERED",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id)
                .with_metadata(json!({ "order_id": order_id }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        self.load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))
    }

    /// LOG-05: Cancels a shipment BEFORE physical handoff, clearing `label_url` and unlocking audited re-issuance.
    pub async fn mark_cancelled(
        &self,
        shipment_id: Uuid,
        reason: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        // Canonical lock order (DAT-02): read order_id without lock first, then lock
        // orders BEFORE shipments to prevent deadlocks with post-sale order updates.
        let Some(order_id): Option<Uuid> =
            sqlx::query_scalar("SELECT order_id FROM shipments WHERE id = $1")
                .bind(shipment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        sqlx::query("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let Some(status_str): Option<String> = sqlx::query_scalar(
            "SELECT status::text FROM shipments WHERE id = $1 AND order_id = $2 FOR UPDATE",
        )
        .bind(shipment_id)
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let status = ShipmentStatus::from_db_str(&status_str)?;
        if !status.can_transition_to(ShipmentStatus::Cancelled) {
            return Err(ShippingError::Conflict(format!(
                "Expedicao em estado {} nao pode ser cancelada (LOG-05).",
                status.as_db_str()
            )));
        }

        sqlx::query(
            "UPDATE shipments
             SET status = 'CANCELLED'::shipment_status,
                 version = version + 1,
                 label_url = NULL,
                 cancelled_by = $2,
                 cancelled_at = $3,
                 cancellation_reason = $4,
                 next_tracking_sync_at = NULL,
                 updated_at = $3
             WHERE id = $1",
        )
        .bind(shipment_id)
        .bind(actor_id)
        .bind(now)
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let audit = AuditEntry::new(
            AuditActor::User(actor_id),
            "SHIPMENT_CANCELLED",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id)
                .with_metadata(json!({ "order_id": order_id, "reason": reason }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        self.load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))
    }

    pub async fn record_tracking_events_and_schedule(
        &self,
        shipment_id: Uuid,
        tracking_code: Option<&str>,
        events: &[ProviderTrackingEvent],
        now: DateTime<Utc>,
    ) -> Result<(), ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        for ev in events {
            sqlx::query(
                "INSERT INTO shipment_tracking_events (
                    id, shipment_id, status_code, description, location, occurred_at, source, created_at
                 ) VALUES ($1, $2, $3, $4, $5, $6, 'PROVIDER', $7)
                 ON CONFLICT (shipment_id, status_code, occurred_at, description) DO NOTHING",
            )
            .bind(Uuid::new_v4())
            .bind(shipment_id)
            .bind(&ev.status_code)
            .bind(&ev.description)
            .bind(&ev.location)
            .bind(ev.occurred_at)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        }

        let next_sync = compute_next_tracking_sync(now, 0);
        sqlx::query(
            "UPDATE shipments
             SET tracking_code = COALESCE($2, tracking_code),
                 last_tracking_sync_at = $3,
                 next_tracking_sync_at = CASE WHEN status = 'SHIPPED'::shipment_status THEN $4 ELSE NULL END,
                 tracking_sync_attempts = 0,
                 last_tracking_error = NULL,
                 updated_at = $3
             WHERE id = $1",
        )
        .bind(shipment_id)
        .bind(tracking_code)
        .bind(now)
        .bind(next_sync)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        Ok(())
    }

    pub async fn record_tracking_sync_failure(
        &self,
        shipment_id: Uuid,
        err_msg: &str,
        now: DateTime<Utc>,
    ) -> Result<(), ShippingError> {
        sqlx::query(
            "UPDATE shipments
             SET tracking_sync_attempts = tracking_sync_attempts + 1,
                 last_tracking_error = $2,
                 next_tracking_sync_at = $3 + (
                     CASE
                         WHEN tracking_sync_attempts + 1 <= 1 THEN INTERVAL '15 minutes'
                         WHEN tracking_sync_attempts + 1 = 2 THEN INTERVAL '1 hour'
                         WHEN tracking_sync_attempts + 1 = 3 THEN INTERVAL '3 hours'
                         ELSE INTERVAL '6 hours'
                     END
                 ),
                 updated_at = $3
             WHERE id = $1",
        )
        .bind(shipment_id)
        .bind(err_msg)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        Ok(())
    }

    pub async fn list_due_tracking_shipments(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<(Uuid, String)>, ShippingError> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "WITH claimed AS (
                SELECT id
                FROM shipments
                WHERE status = 'SHIPPED'::shipment_status
                  AND provider_cart_id IS NOT NULL
                  AND (next_tracking_sync_at IS NULL OR next_tracking_sync_at <= $1)
                ORDER BY next_tracking_sync_at ASC NULLS FIRST
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             UPDATE shipments s
             SET next_tracking_sync_at = $1 + INTERVAL '5 minutes',
                 updated_at = $1
             FROM claimed
             WHERE s.id = claimed.id
             RETURNING s.id, s.provider_cart_id",
        )
        .bind(now)
        .bind(limit.max(1))
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_shipment_incident(
        &self,
        shipment_id: Uuid,
        incident_type: ShipmentIncidentType,
        blocking: bool,
        summary: &str,
        evidence_note: Option<&str>,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentIncidentRecord, ShippingError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let Some(order_id): Option<Uuid> =
            sqlx::query_scalar("SELECT order_id FROM shipments WHERE id = $1")
                .bind(shipment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Err(ShippingError::NotFound(format!(
                "shipment {shipment_id} not found"
            )));
        };

        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO shipment_incidents (
                id, shipment_id, order_id, incident_type, status, blocking,
                summary, evidence_note, actor_id, created_at
             ) VALUES ($1, $2, $3, $4, 'OPEN', $5, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(shipment_id)
        .bind(order_id)
        .bind(incident_type.as_db_str())
        .bind(blocking)
        .bind(summary)
        .bind(evidence_note)
        .bind(actor_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let audit = AuditEntry::new(
            AuditActor::User(actor_id),
            "SHIPMENT_INCIDENT_OPENED",
            "shipment",
            shipment_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(request_id).with_metadata(json!({
                "incident_id": id,
                "incident_type": incident_type.as_db_str(),
                "blocking": blocking,
            }))
        })
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        Ok(ShipmentIncidentRecord {
            id,
            shipment_id,
            incident_type,
            status: "OPEN".to_string(),
            blocking,
            summary: summary.to_string(),
            evidence_note: evidence_note.map(ToString::to_string),
            created_at: now,
            resolved_at: None,
        })
    }

    pub async fn load_shipment_by_id(
        &self,
        shipment_id: Uuid,
    ) -> Result<Option<ShipmentRecord>, ShippingError> {
        let Some(r) = sqlx::query(
            "SELECT s.id, s.order_id, o.public_number AS order_public_number,
                    s.status::text AS status, s.version, s.provider_code, s.service_code,
                    s.service_name, s.carrier, s.quoted_shipping_amount, s.actual_label_cost,
                    s.cost_divergence_approved_by, s.cost_divergence_note,
                    s.measured_weight_grams, s.measured_length_cm, s.measured_width_cm,
                    s.measured_height_cm, s.bare_root_inspected, s.provider_cart_id,
                    s.provider_protocol, s.tracking_code, s.label_url, s.handoff_evidence,
                    s.shipped_at, s.delivery_evidence, s.delivered_at, s.cancelled_at,
                    s.cancellation_reason, s.last_tracking_sync_at, s.created_at, s.updated_at
             FROM shipments s
             INNER JOIN orders o ON o.id = s.order_id
             WHERE s.id = $1",
        )
        .bind(shipment_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        else {
            return Ok(None);
        };

        let tracking_events = self.load_tracking_events(shipment_id).await?;
        let incidents = self.load_shipment_incidents(shipment_id).await?;

        Ok(Some(hydrate_shipment_row(&r, tracking_events, incidents)?))
    }

    pub async fn list_order_shipments(
        &self,
        order_id: Uuid,
    ) -> Result<Vec<ShipmentRecord>, ShippingError> {
        let rows = sqlx::query(
            "SELECT s.id, s.order_id, o.public_number AS order_public_number,
                    s.status::text AS status, s.version, s.provider_code, s.service_code,
                    s.service_name, s.carrier, s.quoted_shipping_amount, s.actual_label_cost,
                    s.cost_divergence_approved_by, s.cost_divergence_note,
                    s.measured_weight_grams, s.measured_length_cm, s.measured_width_cm,
                    s.measured_height_cm, s.bare_root_inspected, s.provider_cart_id,
                    s.provider_protocol, s.tracking_code, s.label_url, s.handoff_evidence,
                    s.shipped_at, s.delivery_evidence, s.delivered_at, s.cancelled_at,
                    s.cancellation_reason, s.last_tracking_sync_at, s.created_at, s.updated_at
             FROM shipments s
             INNER JOIN orders o ON o.id = s.order_id
             WHERE s.order_id = $1
             ORDER BY s.created_at DESC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let ids: Vec<Uuid> = rows
            .iter()
            .map(|r| r.try_get("id"))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let event_rows = sqlx::query(
            "SELECT id, shipment_id, status_code, description, location, occurred_at, source
             FROM shipment_tracking_events
             WHERE shipment_id = ANY($1)
             ORDER BY occurred_at DESC, id DESC",
        )
        .bind(&ids)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let mut events_by_ship: std::collections::HashMap<Uuid, Vec<TrackingEventRecord>> =
            std::collections::HashMap::with_capacity(ids.len());
        for r in event_rows {
            let sid: Uuid = r
                .try_get("shipment_id")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            events_by_ship
                .entry(sid)
                .or_default()
                .push(TrackingEventRecord {
                    id: r
                        .try_get("id")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    status_code: r
                        .try_get("status_code")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    description: r
                        .try_get("description")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    location: r
                        .try_get("location")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    occurred_at: r
                        .try_get("occurred_at")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    source: r
                        .try_get("source")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                });
        }

        let inc_rows = sqlx::query(
            "SELECT id, shipment_id, incident_type, status, blocking, summary,
                    evidence_note, created_at, resolved_at
             FROM shipment_incidents
             WHERE shipment_id = ANY($1)
             ORDER BY created_at DESC",
        )
        .bind(&ids)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let mut incs_by_ship: std::collections::HashMap<Uuid, Vec<ShipmentIncidentRecord>> =
            std::collections::HashMap::with_capacity(ids.len());
        for r in inc_rows {
            let sid: Uuid = r
                .try_get("shipment_id")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let inc_str: String = r
                .try_get("incident_type")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            incs_by_ship
                .entry(sid)
                .or_default()
                .push(ShipmentIncidentRecord {
                    id: r
                        .try_get("id")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    shipment_id: sid,
                    incident_type: ShipmentIncidentType::from_db_str(&inc_str)?,
                    status: r
                        .try_get("status")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    blocking: r
                        .try_get("blocking")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    summary: r
                        .try_get("summary")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    evidence_note: r
                        .try_get("evidence_note")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    created_at: r
                        .try_get("created_at")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                    resolved_at: r
                        .try_get("resolved_at")
                        .map_err(|e| ShippingError::Internal(e.to_string()))?,
                });
        }

        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            let sid: Uuid = r
                .try_get("id")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            out.push(hydrate_shipment_row(
                r,
                events_by_ship.remove(&sid).unwrap_or_default(),
                incs_by_ship.remove(&sid).unwrap_or_default(),
            )?);
        }
        Ok(out)
    }

    async fn load_tracking_events(
        &self,
        shipment_id: Uuid,
    ) -> Result<Vec<TrackingEventRecord>, ShippingError> {
        let rows = sqlx::query(
            "SELECT id, status_code, description, location, occurred_at, source
             FROM shipment_tracking_events
             WHERE shipment_id = $1
             ORDER BY occurred_at DESC, id DESC",
        )
        .bind(shipment_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(TrackingEventRecord {
                id: r
                    .try_get("id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                status_code: r
                    .try_get("status_code")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                description: r
                    .try_get("description")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                location: r
                    .try_get("location")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                occurred_at: r
                    .try_get("occurred_at")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                source: r
                    .try_get("source")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
            });
        }
        Ok(out)
    }

    async fn load_shipment_incidents(
        &self,
        shipment_id: Uuid,
    ) -> Result<Vec<ShipmentIncidentRecord>, ShippingError> {
        let rows = sqlx::query(
            "SELECT id, shipment_id, incident_type, status, blocking, summary,
                    evidence_note, created_at, resolved_at
             FROM shipment_incidents
             WHERE shipment_id = $1
             ORDER BY created_at DESC",
        )
        .bind(shipment_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let inc_str: String = r
                .try_get("incident_type")
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            out.push(ShipmentIncidentRecord {
                id: r
                    .try_get("id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                shipment_id: r
                    .try_get("shipment_id")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                incident_type: ShipmentIncidentType::from_db_str(&inc_str)?,
                status: r
                    .try_get("status")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                blocking: r
                    .try_get("blocking")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                summary: r
                    .try_get("summary")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                evidence_note: r
                    .try_get("evidence_note")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                created_at: r
                    .try_get("created_at")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
                resolved_at: r
                    .try_get("resolved_at")
                    .map_err(|e| ShippingError::Internal(e.to_string()))?,
            });
        }
        Ok(out)
    }
}

fn hydrate_shipment_row(
    r: &sqlx::postgres::PgRow,
    tracking_events: Vec<TrackingEventRecord>,
    incidents: Vec<ShipmentIncidentRecord>,
) -> Result<ShipmentRecord, ShippingError> {
    let status_str: String = r
        .try_get("status")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
    let status = ShipmentStatus::from_db_str(&status_str)?;
    let quoted: Decimal = r
        .try_get("quoted_shipping_amount")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
    let actual: Option<Decimal> = r
        .try_get("actual_label_cost")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
    let len: Option<Decimal> = r
        .try_get("measured_length_cm")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
    let wid: Option<Decimal> = r
        .try_get("measured_width_cm")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
    let hgt: Option<Decimal> = r
        .try_get("measured_height_cm")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
    let raw_label_url: Option<String> = r
        .try_get("label_url")
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

    Ok(ShipmentRecord {
        id: r
            .try_get("id")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        order_id: r
            .try_get("order_id")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        order_public_number: r
            .try_get("order_public_number")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        status,
        version: r
            .try_get("version")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        provider_code: r
            .try_get("provider_code")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        service_code: r
            .try_get("service_code")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        service_name: r
            .try_get("service_name")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        carrier: r
            .try_get("carrier")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        quoted_shipping_amount: format!("{quoted:.2}"),
        actual_label_cost: actual.map(|d| format!("{d:.2}")),
        cost_divergence_approved: r
            .try_get::<Option<Uuid>, _>("cost_divergence_approved_by")
            .map_err(|e| ShippingError::Internal(e.to_string()))?
            .is_some(),
        cost_divergence_note: r
            .try_get("cost_divergence_note")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        measured_weight_grams: r
            .try_get("measured_weight_grams")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        measured_length_cm: len.map(|d| format!("{d:.2}")),
        measured_width_cm: wid.map(|d| format!("{d:.2}")),
        measured_height_cm: hgt.map(|d| format!("{d:.2}")),
        bare_root_inspected: r
            .try_get("bare_root_inspected")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        provider_cart_id: r
            .try_get("provider_cart_id")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        provider_protocol: r
            .try_get("provider_protocol")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        tracking_code: r
            .try_get("tracking_code")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        // Never expose label_url if status does not allow printing (LOG-04)
        label_url: if status.allows_label_print() {
            raw_label_url
        } else {
            None
        },
        handoff_evidence: r
            .try_get("handoff_evidence")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        shipped_at: r
            .try_get("shipped_at")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        delivery_evidence: r
            .try_get("delivery_evidence")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        delivered_at: r
            .try_get("delivered_at")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        cancelled_at: r
            .try_get("cancelled_at")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        cancellation_reason: r
            .try_get("cancellation_reason")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        last_tracking_sync_at: r
            .try_get("last_tracking_sync_at")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        created_at: r
            .try_get("created_at")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        updated_at: r
            .try_get("updated_at")
            .map_err(|e| ShippingError::Internal(e.to_string()))?,
        tracking_events,
        incidents,
    })
}

async fn count_blocking_order_stock_incidents_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<(i64, i64), ShippingError> {
    let order_inc: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM order_incidents
         WHERE order_id = $1 AND status = 'OPEN' AND blocking = TRUE",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| ShippingError::Internal(e.to_string()))?;

    let stock_inc: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_incidents
         WHERE order_id = $1 AND status = 'OPEN'::stock_incident_status AND blocking = TRUE",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| ShippingError::Internal(e.to_string()))?;

    Ok((order_inc, stock_inc))
}

async fn load_compliance_docs_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<Vec<(ComplianceDocumentType, String)>, ShippingError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT document_type, reference_code FROM order_compliance_documents WHERE order_id = $1",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| ShippingError::Internal(e.to_string()))?;

    let mut out = Vec::with_capacity(rows.len());
    for (t, r) in rows {
        out.push((ComplianceDocumentType::from_db_str(&t)?, r));
    }
    Ok(out)
}

async fn load_order_physical_sku_quantities_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<Vec<(Uuid, i32)>, ShippingError> {
    use std::collections::BTreeMap;

    let item_rows = sqlx::query(
        "SELECT id, product_id, modality::text AS modality, quantity
         FROM order_items
         WHERE order_id = $1",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| ShippingError::Internal(e.to_string()))?;

    let mut totals: BTreeMap<Uuid, i32> = BTreeMap::new();
    let mut has_kit = false;
    for r in item_rows {
        let product_id: Uuid = r
            .try_get("product_id")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let modality: String = r
            .try_get("modality")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let qty: i32 = r
            .try_get("quantity")
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        if modality == "KIT" {
            has_kit = true;
        } else {
            *totals.entry(product_id).or_insert(0) += qty;
        }
    }

    if has_kit {
        let comp_rows: Vec<(Uuid, i32)> = sqlx::query_as(
            "SELECT okc.component_product_id, okc.total_quantity
             FROM order_kit_components okc
             INNER JOIN order_items oi ON oi.id = okc.order_item_id
             WHERE oi.order_id = $1",
        )
        .bind(order_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(|e| ShippingError::Internal(e.to_string()))?;
        for (comp_id, total_qty) in comp_rows {
            *totals.entry(comp_id).or_insert(0) += total_qty;
        }
    }

    Ok(totals.into_iter().collect())
}

fn map_inv_err(err: InventoryError) -> ShippingError {
    match err {
        InventoryError::Conflict(m) => ShippingError::Conflict(m),
        InventoryError::InvalidInput(m) => ShippingError::InvalidInput(m),
        other => ShippingError::Internal(other.to_string()),
    }
}
