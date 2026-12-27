pub mod support;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum OrderError {
    #[error("invalid order request: {0}")]
    InvalidInput(String),
    #[error("order not found: {0}")]
    NotFound(String),
    #[error("order conflict: {0}")]
    Conflict(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("internal order error: {0}")]
    Internal(String),
}

/// COM-05: 6-state Order lifecycle FSM.
/// Operational incidents (order_incidents) are tracked independently without polluting OrderStatus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OrderStatus {
    PendingPayment,
    Paid,
    Preparing,
    Shipped,
    Delivered,
    Cancelled,
}

impl OrderStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::PendingPayment => "PENDING_PAYMENT",
            Self::Paid => "PAID",
            Self::Preparing => "PREPARING",
            Self::Shipped => "SHIPPED",
            Self::Delivered => "DELIVERED",
            Self::Cancelled => "CANCELLED",
        }
    }

    pub fn from_db_str(s: &str) -> Result<Self, OrderError> {
        match s {
            "PENDING_PAYMENT" => Ok(Self::PendingPayment),
            "PAID" => Ok(Self::Paid),
            "PREPARING" => Ok(Self::Preparing),
            "SHIPPED" => Ok(Self::Shipped),
            "DELIVERED" => Ok(Self::Delivered),
            "CANCELLED" => Ok(Self::Cancelled),
            other => Err(OrderError::Internal(format!(
                "unknown order status in database: {other}"
            ))),
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Delivered | Self::Cancelled)
    }

    /// Strict COM-05 transition matrix.
    pub fn can_transition_to(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::PendingPayment, Self::Paid)
                | (Self::PendingPayment, Self::Cancelled)
                | (Self::Paid, Self::Preparing)
                | (Self::Paid, Self::Cancelled)
                | (Self::Preparing, Self::Shipped)
                | (Self::Preparing, Self::Cancelled)
                | (Self::Shipped, Self::Delivered)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OrderAddressSnapshot {
    pub recipient_name: String,
    pub postal_code: String,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OrderShippingSnapshot {
    pub provider_code: String,
    pub service_code: String,
    pub service_name: String,
    pub carrier: String,
    pub estimated_delivery_days: i32,
    pub box_profile_code: String,
    pub packaging_rule_version: i32,
    pub gross_weight_grams: i32,
    pub outer_length_cm: String,
    pub outer_width_cm: String,
    pub outer_height_cm: String,
    pub bare_root_notice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderKitComponentSnapshot {
    pub component_product_id: Uuid,
    pub component_sku: String,
    pub component_name: String,
    pub component_modality: String,
    pub quantity_per_kit: i32,
    pub total_quantity: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderItemSnapshot {
    pub id: Uuid,
    pub product_id: Uuid,
    pub sku: String,
    pub product_name: String,
    pub modality: String,
    pub quantity: i32,
    pub unit_price: Decimal,
    pub subtotal: Decimal,
    pub promo_applied: bool,
    pub primary_image_storage_key: Option<String>,
    pub origin_stand_id: Option<Uuid>,
    pub kit_composition_hash: Option<String>,
    pub kit_components: Vec<OrderKitComponentSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderEventRecord {
    pub id: Uuid,
    pub event_type: String,
    pub from_status: Option<OrderStatus>,
    pub to_status: Option<OrderStatus>,
    pub actor_type: String,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderIncidentRecord {
    pub id: Uuid,
    pub incident_type: String,
    pub status: String,
    pub blocking: bool,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderReservationSummary {
    pub id: Uuid,
    pub status: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderPaymentSummary {
    pub intent_status: String,
    pub provider_code: String,
    pub provider_mode: String,
    pub active_attempt_status: Option<String>,
    pub checkout_url: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub can_retry_payment: bool,
}

#[derive(Debug, Clone)]
pub struct OrderSummary {
    pub id: Uuid,
    pub public_number: String,
    pub status: OrderStatus,
    pub currency: String,
    pub items_subtotal: Decimal,
    pub shipping_amount: Decimal,
    pub total_amount: Decimal,
    pub item_count: i64,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OrderTrackingEventSummary {
    pub id: Uuid,
    pub status_code: String,
    pub description: String,
    pub location: Option<String>,
    pub occurred_at: DateTime<Utc>,
}

/// Customer-safe active shipment summary (LOG-05). Never exposes actual label cost or internal compliance docs.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OrderShipmentSummary {
    pub id: Uuid,
    pub status: String,
    pub carrier: String,
    pub service_name: String,
    pub tracking_code: Option<String>,
    pub shipped_at: Option<DateTime<Utc>>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub last_tracking_sync_at: Option<DateTime<Utc>>,
    pub tracking_events: Vec<OrderTrackingEventSummary>,
}

#[derive(Debug, Clone)]
pub struct OrderDetail {
    pub id: Uuid,
    pub public_number: String,
    pub customer_id: Uuid,
    pub cart_id: Option<Uuid>,
    pub checkout_quote_id: Option<Uuid>,
    pub status: OrderStatus,
    pub version: i64,
    pub currency: String,
    pub items_subtotal: Decimal,
    pub shipping_amount: Decimal,
    pub total_amount: Decimal,
    pub address_snapshot: OrderAddressSnapshot,
    pub shipping_snapshot: OrderShippingSnapshot,
    pub terms_version: String,
    pub accepted_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub cancellation_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub items: Vec<OrderItemSnapshot>,
    pub events: Vec<OrderEventRecord>,
    pub incidents: Vec<OrderIncidentRecord>,
    pub reservation: Option<OrderReservationSummary>,
    pub payment: Option<OrderPaymentSummary>,
    pub shipment: Option<OrderShipmentSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RecoveredCartItemSkip {
    pub product_id: Uuid,
    pub sku: String,
    pub product_name: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RecoverCartOutcome {
    pub added_items_count: usize,
    pub skipped_items: Vec<RecoveredCartItemSkip>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_com05_order_fsm_and_terminal_states() {
        assert!(OrderStatus::PendingPayment.can_transition_to(OrderStatus::Paid));
        assert!(OrderStatus::PendingPayment.can_transition_to(OrderStatus::Cancelled));
        assert!(!OrderStatus::PendingPayment.can_transition_to(OrderStatus::Preparing));
        assert!(!OrderStatus::PendingPayment.can_transition_to(OrderStatus::Shipped));
        assert!(!OrderStatus::PendingPayment.can_transition_to(OrderStatus::Delivered));

        assert!(OrderStatus::Paid.can_transition_to(OrderStatus::Preparing));
        assert!(OrderStatus::Paid.can_transition_to(OrderStatus::Cancelled));
        assert!(!OrderStatus::Paid.can_transition_to(OrderStatus::PendingPayment));
        assert!(!OrderStatus::Paid.can_transition_to(OrderStatus::Shipped));

        assert!(OrderStatus::Preparing.can_transition_to(OrderStatus::Shipped));
        assert!(OrderStatus::Preparing.can_transition_to(OrderStatus::Cancelled));
        assert!(!OrderStatus::Preparing.can_transition_to(OrderStatus::Paid));

        assert!(OrderStatus::Shipped.can_transition_to(OrderStatus::Delivered));
        assert!(!OrderStatus::Shipped.can_transition_to(OrderStatus::Cancelled));

        for terminal in [OrderStatus::Delivered, OrderStatus::Cancelled] {
            assert!(terminal.is_terminal());
            for target in [
                OrderStatus::PendingPayment,
                OrderStatus::Paid,
                OrderStatus::Preparing,
                OrderStatus::Shipped,
                OrderStatus::Delivered,
                OrderStatus::Cancelled,
            ] {
                assert!(
                    !terminal.can_transition_to(target),
                    "terminal state {terminal:?} must never transition to {target:?}"
                );
            }
        }
    }
}
