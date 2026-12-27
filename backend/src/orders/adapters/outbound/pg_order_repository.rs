use std::collections::HashMap;

use rust_decimal::Decimal;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::orders::{
    application::ports::OrderRepository,
    domain::{
        OrderAddressSnapshot, OrderDetail, OrderError, OrderEventRecord, OrderIncidentRecord,
        OrderItemSnapshot, OrderKitComponentSnapshot, OrderPaymentSummary, OrderReservationSummary,
        OrderShipmentSummary, OrderShippingSnapshot, OrderStatus, OrderSummary,
        OrderTrackingEventSummary,
    },
};

#[derive(Debug, Clone)]
pub struct PgOrderRepository {
    pool: PgPool,
}

impl PgOrderRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl OrderRepository for PgOrderRepository {
    async fn list_customer_orders(
        &self,
        customer_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<OrderSummary>, OrderError> {
        let rows = sqlx::query(
            "SELECT o.id, o.public_number, o.status::text AS status, o.currency,
                    o.items_subtotal, o.shipping_amount, o.total_amount,
                    o.created_at, o.paid_at, o.cancelled_at,
                    COALESCE(SUM(oi.quantity), 0)::bigint AS item_count
             FROM orders o
             LEFT JOIN order_items oi ON oi.order_id = o.id
             WHERE o.customer_id = $1
             GROUP BY o.id
             ORDER BY o.created_at DESC, o.id DESC
             LIMIT $2 OFFSET $3",
        )
        .bind(customer_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to list customer orders: {e}")))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let status_str: String = row
                .try_get("status")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            let currency: String = row
                .try_get("currency")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            out.push(OrderSummary {
                id: row
                    .try_get("id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                public_number: row
                    .try_get("public_number")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                status: OrderStatus::from_db_str(&status_str)?,
                currency: currency.trim().to_string(),
                items_subtotal: row
                    .try_get::<Decimal, _>("items_subtotal")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                shipping_amount: row
                    .try_get::<Decimal, _>("shipping_amount")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                total_amount: row
                    .try_get::<Decimal, _>("total_amount")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                item_count: row
                    .try_get("item_count")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                created_at: row
                    .try_get("created_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                paid_at: row
                    .try_get("paid_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                cancelled_at: row
                    .try_get("cancelled_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
            });
        }
        Ok(out)
    }

    async fn get_customer_order(
        &self,
        customer_id: Uuid,
        order_id: Uuid,
    ) -> Result<Option<OrderDetail>, OrderError> {
        let Some(row) = sqlx::query(
            "SELECT id, public_number, customer_id, cart_id, checkout_quote_id,
                    status::text AS status, version, currency,
                    items_subtotal, shipping_amount, total_amount,
                    address_snapshot, shipping_snapshot, terms_version, accepted_at,
                    paid_at, cancelled_at, cancellation_reason, created_at, updated_at
             FROM orders
             WHERE id = $1 AND customer_id = $2",
        )
        .bind(order_id)
        .bind(customer_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load order: {e}")))?
        else {
            return Ok(None);
        };

        let status_str: String = row
            .try_get("status")
            .map_err(|e| OrderError::Internal(e.to_string()))?;
        let status = OrderStatus::from_db_str(&status_str)?;
        let currency: String = row
            .try_get("currency")
            .map_err(|e| OrderError::Internal(e.to_string()))?;

        let address_json: serde_json::Value = row
            .try_get("address_snapshot")
            .map_err(|e| OrderError::Internal(e.to_string()))?;
        let shipping_json: serde_json::Value = row
            .try_get("shipping_snapshot")
            .map_err(|e| OrderError::Internal(e.to_string()))?;

        let address_snapshot: OrderAddressSnapshot = serde_json::from_value(address_json)
            .map_err(|e| OrderError::Internal(format!("invalid address_snapshot JSON: {e}")))?;
        let shipping_snapshot: OrderShippingSnapshot = serde_json::from_value(shipping_json)
            .map_err(|e| OrderError::Internal(format!("invalid shipping_snapshot JSON: {e}")))?;

        // Load immutable order items
        let item_rows = sqlx::query(
            "SELECT id, product_id, sku, product_name, modality::text AS modality,
                    quantity, unit_price, subtotal, promo_applied,
                    primary_image_storage_key, origin_stand_id, kit_composition_hash
             FROM order_items
             WHERE order_id = $1
             ORDER BY created_at ASC, id ASC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load order items: {e}")))?;

        let item_ids: Vec<Uuid> = item_rows
            .iter()
            .map(|r| r.try_get("id"))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| OrderError::Internal(e.to_string()))?;

        let mut comp_map: HashMap<Uuid, Vec<OrderKitComponentSnapshot>> = HashMap::new();
        if !item_ids.is_empty() {
            let comp_rows = sqlx::query(
                "SELECT order_item_id, component_product_id, component_sku, component_name,
                        component_modality::text AS component_modality,
                        quantity_per_kit, total_quantity
                 FROM order_kit_components
                 WHERE order_item_id = ANY($1)
                 ORDER BY component_sku ASC",
            )
            .bind(&item_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| {
                OrderError::Internal(format!("failed to load order kit components: {e}"))
            })?;

            for crow in comp_rows {
                let order_item_id: Uuid = crow
                    .try_get("order_item_id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?;
                comp_map
                    .entry(order_item_id)
                    .or_default()
                    .push(OrderKitComponentSnapshot {
                        component_product_id: crow
                            .try_get("component_product_id")
                            .map_err(|e| OrderError::Internal(e.to_string()))?,
                        component_sku: crow
                            .try_get("component_sku")
                            .map_err(|e| OrderError::Internal(e.to_string()))?,
                        component_name: crow
                            .try_get("component_name")
                            .map_err(|e| OrderError::Internal(e.to_string()))?,
                        component_modality: crow
                            .try_get("component_modality")
                            .map_err(|e| OrderError::Internal(e.to_string()))?,
                        quantity_per_kit: crow
                            .try_get("quantity_per_kit")
                            .map_err(|e| OrderError::Internal(e.to_string()))?,
                        total_quantity: crow
                            .try_get("total_quantity")
                            .map_err(|e| OrderError::Internal(e.to_string()))?,
                    });
            }
        }

        let mut items = Vec::with_capacity(item_rows.len());
        for irow in item_rows {
            let id: Uuid = irow
                .try_get("id")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            items.push(OrderItemSnapshot {
                id,
                product_id: irow
                    .try_get("product_id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                sku: irow
                    .try_get("sku")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                product_name: irow
                    .try_get("product_name")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                modality: irow
                    .try_get("modality")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                quantity: irow
                    .try_get("quantity")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                unit_price: irow
                    .try_get::<Decimal, _>("unit_price")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                subtotal: irow
                    .try_get::<Decimal, _>("subtotal")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                promo_applied: irow
                    .try_get("promo_applied")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                primary_image_storage_key: irow
                    .try_get("primary_image_storage_key")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                origin_stand_id: irow
                    .try_get("origin_stand_id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                kit_composition_hash: irow
                    .try_get("kit_composition_hash")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                kit_components: comp_map.remove(&id).unwrap_or_default(),
            });
        }

        // Load immutable timeline events
        let event_rows = sqlx::query(
            "SELECT id, event_type, from_status::text AS from_status, to_status::text AS to_status,
                    actor_type, note, created_at
             FROM order_events
             WHERE order_id = $1
             ORDER BY created_at ASC, id ASC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load order events: {e}")))?;

        let mut events = Vec::with_capacity(event_rows.len());
        for erow in event_rows {
            let from_opt: Option<String> = erow
                .try_get("from_status")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            let to_opt: Option<String> = erow
                .try_get("to_status")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            events.push(OrderEventRecord {
                id: erow
                    .try_get("id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                event_type: erow
                    .try_get("event_type")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                from_status: from_opt
                    .as_deref()
                    .map(OrderStatus::from_db_str)
                    .transpose()?,
                to_status: to_opt
                    .as_deref()
                    .map(OrderStatus::from_db_str)
                    .transpose()?,
                actor_type: erow
                    .try_get("actor_type")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                note: erow
                    .try_get("note")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                created_at: erow
                    .try_get("created_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
            });
        }

        // Load order incidents (safe customer-visible summary only)
        let incident_rows = sqlx::query(
            "SELECT id, incident_type, status, blocking, summary, created_at, resolved_at
             FROM order_incidents
             WHERE order_id = $1
             ORDER BY created_at DESC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load order incidents: {e}")))?;

        let mut incidents = Vec::with_capacity(incident_rows.len());
        for inc_row in incident_rows {
            incidents.push(OrderIncidentRecord {
                id: inc_row
                    .try_get("id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                incident_type: inc_row
                    .try_get("incident_type")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                status: inc_row
                    .try_get("status")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                blocking: inc_row
                    .try_get("blocking")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                summary: inc_row
                    .try_get("summary")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                created_at: inc_row
                    .try_get("created_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                resolved_at: inc_row
                    .try_get("resolved_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
            });
        }

        // Load 1:1 StockReservation summary
        let reservation = sqlx::query(
            "SELECT id, status::text AS status, expires_at
             FROM stock_reservations
             WHERE order_id = $1",
        )
        .bind(order_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load reservation summary: {e}")))?
        .map(|r| -> Result<OrderReservationSummary, OrderError> {
            Ok(OrderReservationSummary {
                id: r
                    .try_get("id")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                status: r
                    .try_get("status")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                expires_at: r
                    .try_get("expires_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
            })
        })
        .transpose()?;

        // Load safe payment intent / active attempt summary
        let payment = sqlx::query(
            "SELECT pi.status::text AS intent_status, pi.provider_code, pi.provider_mode,
                    pa.status::text AS active_attempt_status, pa.checkout_url, pa.expires_at
             FROM payment_intents pi
             LEFT JOIN payment_attempts pa ON pa.id = pi.active_attempt_id
             WHERE pi.order_id = $1",
        )
        .bind(order_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load payment summary: {e}")))?
        .map(|p| -> Result<OrderPaymentSummary, OrderError> {
            let intent_status: String = p
                .try_get("intent_status")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            let checkout_url: Option<String> = p
                .try_get("checkout_url")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            let res_active = reservation
                .as_ref()
                .map(|r| r.status == "ACTIVE")
                .unwrap_or(false);
            let can_retry_payment = status == OrderStatus::PendingPayment && res_active;
            Ok(OrderPaymentSummary {
                intent_status,
                provider_code: p
                    .try_get("provider_code")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                provider_mode: p
                    .try_get("provider_mode")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                active_attempt_status: p
                    .try_get("active_attempt_status")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                checkout_url: if status == OrderStatus::PendingPayment {
                    checkout_url
                } else {
                    None
                },
                expires_at: p
                    .try_get("expires_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                can_retry_payment,
            })
        })
        .transpose()?;

        // Load customer-safe active shipment + tracking events (LOG-05: NEVER exposes actual label cost or compliance docs!)
        let shipment = if let Some(srow) = sqlx::query(
            "SELECT id, status::text AS status, carrier, service_name, tracking_code,
                    shipped_at, delivered_at, last_tracking_sync_at
             FROM shipments
             WHERE order_id = $1 AND status <> 'CANCELLED'::shipment_status
             LIMIT 1",
        )
        .bind(order_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| OrderError::Internal(format!("failed to load shipment summary: {e}")))?
        {
            let ship_id: Uuid = srow
                .try_get("id")
                .map_err(|e| OrderError::Internal(e.to_string()))?;
            let ev_rows = sqlx::query(
                "SELECT id, status_code, description, location, occurred_at
                 FROM shipment_tracking_events
                 WHERE shipment_id = $1
                 ORDER BY occurred_at DESC, id DESC",
            )
            .bind(ship_id)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| OrderError::Internal(format!("failed to load tracking events: {e}")))?;

            let mut tracking_events = Vec::with_capacity(ev_rows.len());
            for er in ev_rows {
                tracking_events.push(OrderTrackingEventSummary {
                    id: er
                        .try_get("id")
                        .map_err(|e| OrderError::Internal(e.to_string()))?,
                    status_code: er
                        .try_get("status_code")
                        .map_err(|e| OrderError::Internal(e.to_string()))?,
                    description: er
                        .try_get("description")
                        .map_err(|e| OrderError::Internal(e.to_string()))?,
                    location: er
                        .try_get("location")
                        .map_err(|e| OrderError::Internal(e.to_string()))?,
                    occurred_at: er
                        .try_get("occurred_at")
                        .map_err(|e| OrderError::Internal(e.to_string()))?,
                });
            }

            Some(OrderShipmentSummary {
                id: ship_id,
                status: srow
                    .try_get("status")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                carrier: srow
                    .try_get("carrier")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                service_name: srow
                    .try_get("service_name")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                tracking_code: srow
                    .try_get("tracking_code")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                shipped_at: srow
                    .try_get("shipped_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                delivered_at: srow
                    .try_get("delivered_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                last_tracking_sync_at: srow
                    .try_get("last_tracking_sync_at")
                    .map_err(|e| OrderError::Internal(e.to_string()))?,
                tracking_events,
            })
        } else {
            None
        };

        Ok(Some(OrderDetail {
            id: row
                .try_get("id")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            public_number: row
                .try_get("public_number")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            customer_id: row
                .try_get("customer_id")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            cart_id: row
                .try_get("cart_id")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            checkout_quote_id: row
                .try_get("checkout_quote_id")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            status,
            version: row
                .try_get("version")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            currency: currency.trim().to_string(),
            items_subtotal: row
                .try_get::<Decimal, _>("items_subtotal")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            shipping_amount: row
                .try_get::<Decimal, _>("shipping_amount")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            total_amount: row
                .try_get::<Decimal, _>("total_amount")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            address_snapshot,
            shipping_snapshot,
            terms_version: row
                .try_get("terms_version")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            accepted_at: row
                .try_get("accepted_at")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            paid_at: row
                .try_get("paid_at")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            cancelled_at: row
                .try_get("cancelled_at")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            cancellation_reason: row
                .try_get("cancellation_reason")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            created_at: row
                .try_get("created_at")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            updated_at: row
                .try_get("updated_at")
                .map_err(|e| OrderError::Internal(e.to_string()))?,
            items,
            events,
            incidents,
            reservation,
            payment,
            shipment,
        }))
    }
}
