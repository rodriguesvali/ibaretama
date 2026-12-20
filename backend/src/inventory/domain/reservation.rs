use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::inventory::domain::InventoryError;

/// DOM-08: 5-state lifecycle for StockReservation.
/// ACTIVE and RECONCILING hold stock reserved; CONSUMED, EXPIRED, and CANCELLED are terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReservationStatus {
    Active,
    Reconciling,
    Consumed,
    Expired,
    Cancelled,
}

impl ReservationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "ACTIVE",
            Self::Reconciling => "RECONCILING",
            Self::Consumed => "CONSUMED",
            Self::Expired => "EXPIRED",
            Self::Cancelled => "CANCELLED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, InventoryError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "ACTIVE" => Ok(Self::Active),
            "RECONCILING" => Ok(Self::Reconciling),
            "CONSUMED" => Ok(Self::Consumed),
            "EXPIRED" => Ok(Self::Expired),
            "CANCELLED" => Ok(Self::Cancelled),
            other => Err(InventoryError::InvalidInput(format!(
                "invalid reservation_status: '{other}'"
            ))),
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Self::Active | Self::Reconciling)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Consumed | Self::Expired | Self::Cancelled)
    }

    /// DOM-08 normative transition matrix:
    /// - ACTIVE -> RECONCILING | CONSUMED | CANCELLED
    /// - RECONCILING -> CONSUMED | EXPIRED | CANCELLED
    /// - CONSUMED / EXPIRED / CANCELLED -> none (strictly terminal)
    pub fn can_transition_to(self, target: Self) -> bool {
        matches!(
            (self, target),
            (
                Self::Active,
                Self::Reconciling | Self::Consumed | Self::Cancelled
            ) | (
                Self::Reconciling,
                Self::Consumed | Self::Expired | Self::Cancelled
            )
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseTarget {
    Expired,
    Cancelled,
}

impl ReleaseTarget {
    pub fn status(self) -> ReservationStatus {
        match self {
            Self::Expired => ReservationStatus::Expired,
            Self::Cancelled => ReservationStatus::Cancelled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationItem {
    pub product_id: Uuid,
    pub quantity: i32,
    pub deficit_qty: i32,
}

impl ReservationItem {
    /// Non-deficit reserved units still backed by apt physical stock.
    pub fn normal_qty(&self) -> i32 {
        self.quantity - self.deficit_qty
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockReservation {
    pub id: Uuid,
    pub customer_id: Uuid,
    pub order_id: Uuid,
    pub idempotency_key: String,
    pub request_hash: String,
    pub status: ReservationStatus,
    pub version: i32,
    pub expires_at: DateTime<Utc>,
    pub reconciliation_started_at: Option<DateTime<Utc>>,
    pub next_reconcile_at: Option<DateTime<Utc>>,
    pub reconcile_attempts: i32,
    pub last_reconcile_error: Option<String>,
    pub alert_15m_emitted: bool,
    pub alert_60m_emitted: bool,
    pub items: Vec<ReservationItem>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finalized_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestedProductLine {
    pub product_id: Uuid,
    pub quantity: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedSkuDemand {
    pub product_id: Uuid,
    pub quantity: i32,
    pub is_unique: bool,
}

/// DOM-04 / DOM-07 / DOM-08 / DAT-02:
/// Consolidates single-SKU demands (including expanded KIT components), validates positive quantities
/// and UNIQUE 1-unit cap, and returns SKUs sorted strictly in ascending `Uuid` order for deadlock-free locking.
pub fn consolidate_sku_demand(
    expanded_lines: &[(Uuid, i32, bool)],
) -> Result<Vec<ResolvedSkuDemand>, InventoryError> {
    if expanded_lines.is_empty() {
        return Err(InventoryError::InvalidInput(
            "reservation must include at least one product".into(),
        ));
    }

    let mut totals: BTreeMap<Uuid, (i32, bool)> = BTreeMap::new();
    for &(product_id, qty, is_unique) in expanded_lines {
        if qty <= 0 {
            return Err(InventoryError::InvalidInput(
                "reservation item quantity must be positive".into(),
            ));
        }
        let entry = totals.entry(product_id).or_insert((0, is_unique));
        entry.0 = entry
            .0
            .checked_add(qty)
            .ok_or_else(|| InventoryError::InvalidInput("demand quantity overflow".into()))?;
        entry.1 |= is_unique;
    }

    let mut result = Vec::with_capacity(totals.len());
    for (product_id, (quantity, is_unique)) in totals {
        if is_unique && quantity > 1 {
            return Err(InventoryError::Conflict(format!(
                "UNIQUE product {product_id} cannot be reserved with consolidated quantity {quantity} > 1"
            )));
        }
        result.push(ResolvedSkuDemand {
            product_id,
            quantity,
            is_unique,
        });
    }

    Ok(result)
}

/// Canonical deterministic fingerprint used to detect conflicting reuse of an Idempotency-Key (DAT-03).
pub fn canonical_reservation_request_hash(
    customer_id: Uuid,
    order_id: Uuid,
    requested_lines: &[RequestedProductLine],
) -> String {
    let mut folded: BTreeMap<Uuid, i64> = BTreeMap::new();
    for line in requested_lines {
        *folded.entry(line.product_id).or_insert(0) += i64::from(line.quantity);
    }
    let items: Vec<String> = folded
        .into_iter()
        .map(|(pid, qty)| format!("{pid}:{qty}"))
        .collect();
    format!("c={customer_id}|o={order_id}|i={}", items.join(","))
}

/// COM-08 / DOM-08: Backoff schedule (1, 2, 5, 10, 30 min) with bounded deterministic jitter
/// and optional provider `Retry-After` override. Never abandons an uncertain reservation.
pub fn compute_next_reconcile_delay(
    reservation_id: Uuid,
    attempt_number: i32,
    retry_after_seconds: Option<u64>,
) -> Duration {
    const BASE_MINUTES: [i64; 5] = [1, 2, 5, 10, 30];
    let idx = usize::try_from(attempt_number.saturating_sub(1))
        .unwrap_or(0)
        .min(BASE_MINUTES.len() - 1);
    let base_secs = BASE_MINUTES[idx] * 60;

    // Deterministic jitter 0..=15s derived from reservation UUID bytes + attempt to spread load spikes.
    let bytes = reservation_id.as_bytes();
    let jitter_secs = i64::from((bytes[0] ^ bytes[15]).wrapping_add(attempt_number as u8) % 16);
    let scheduled_secs = base_secs + jitter_secs;

    let final_secs = match retry_after_seconds {
        Some(ra) => scheduled_secs.max(i64::try_from(ra).unwrap_or(scheduled_secs)),
        None => scheduled_secs,
    };

    Duration::seconds(final_secs)
}

/// COM-08: Uncertainty escalation thresholds: alert at >= 15 min, highlight/escalate at >= 60 min.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UncertaintyAlerts {
    pub emit_15m_alert: bool,
    pub emit_60m_escalation: bool,
}

pub fn evaluate_uncertainty_alerts(
    reconciliation_started_at: DateTime<Utc>,
    now: DateTime<Utc>,
    alert_15m_already_emitted: bool,
    alert_60m_already_emitted: bool,
) -> UncertaintyAlerts {
    let elapsed = now.signed_duration_since(reconciliation_started_at);
    UncertaintyAlerts {
        emit_15m_alert: !alert_15m_already_emitted && elapsed >= Duration::minutes(15),
        emit_60m_escalation: !alert_60m_already_emitted && elapsed >= Duration::minutes(60),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, Utc};
    use uuid::Uuid;

    use super::{
        RequestedProductLine, ReservationStatus, canonical_reservation_request_hash,
        compute_next_reconcile_delay, consolidate_sku_demand, evaluate_uncertainty_alerts,
    };

    #[test]
    fn enforces_dom_08_five_state_fsm_and_terminal_invariants() {
        assert!(ReservationStatus::Active.can_transition_to(ReservationStatus::Reconciling));
        assert!(ReservationStatus::Active.can_transition_to(ReservationStatus::Consumed));
        assert!(ReservationStatus::Active.can_transition_to(ReservationStatus::Cancelled));
        // Direct ACTIVE -> EXPIRED is forbidden; must pass through RECONCILING to prove no payment possible!
        assert!(!ReservationStatus::Active.can_transition_to(ReservationStatus::Expired));

        assert!(ReservationStatus::Reconciling.can_transition_to(ReservationStatus::Consumed));
        assert!(ReservationStatus::Reconciling.can_transition_to(ReservationStatus::Expired));
        assert!(ReservationStatus::Reconciling.can_transition_to(ReservationStatus::Cancelled));

        for terminal in [
            ReservationStatus::Consumed,
            ReservationStatus::Expired,
            ReservationStatus::Cancelled,
        ] {
            assert!(terminal.is_terminal());
            assert!(!terminal.is_open());
            for next in [
                ReservationStatus::Active,
                ReservationStatus::Reconciling,
                ReservationStatus::Consumed,
                ReservationStatus::Expired,
                ReservationStatus::Cancelled,
            ] {
                assert!(!terminal.can_transition_to(next));
            }
        }
    }

    #[test]
    fn consolidates_single_and_kit_component_demands_in_global_uuid_order() {
        let p_high = Uuid::parse_str("ffffffff-ffff-4fff-8fff-ffffffffffff").unwrap();
        let p_low = Uuid::parse_str("00000000-0000-4000-8000-000000000001").unwrap();

        let demands =
            consolidate_sku_demand(&[(p_high, 2, false), (p_low, 1, false), (p_high, 3, false)])
                .unwrap();

        assert_eq!(demands.len(), 2);
        assert_eq!(demands[0].product_id, p_low);
        assert_eq!(demands[0].quantity, 1);
        assert_eq!(demands[1].product_id, p_high);
        assert_eq!(demands[1].quantity, 5);

        // UNIQUE plant requested both standalone and inside a kit -> total 2 > 1 -> Conflict!
        assert!(consolidate_sku_demand(&[(p_low, 1, true), (p_low, 1, true)]).is_err());

        // Canonical hash is order-independent
        let c = Uuid::new_v4();
        let o = Uuid::new_v4();
        let h1 = canonical_reservation_request_hash(
            c,
            o,
            &[
                RequestedProductLine {
                    product_id: p_high,
                    quantity: 2,
                },
                RequestedProductLine {
                    product_id: p_low,
                    quantity: 1,
                },
            ],
        );
        let h2 = canonical_reservation_request_hash(
            c,
            o,
            &[
                RequestedProductLine {
                    product_id: p_low,
                    quantity: 1,
                },
                RequestedProductLine {
                    product_id: p_high,
                    quantity: 2,
                },
            ],
        );
        assert_eq!(h1, h2);
    }

    #[test]
    fn computes_com_08_backoff_schedule_and_uncertainty_alerts() {
        let id = Uuid::new_v4();
        let d1 = compute_next_reconcile_delay(id, 1, None);
        let d2 = compute_next_reconcile_delay(id, 2, None);
        let d5 = compute_next_reconcile_delay(id, 5, None);
        let d9 = compute_next_reconcile_delay(id, 9, None);

        assert!(d1 >= Duration::minutes(1) && d1 <= Duration::seconds(75));
        assert!(d2 >= Duration::minutes(2) && d2 <= Duration::seconds(135));
        assert!(d5 >= Duration::minutes(30) && d5 <= Duration::seconds(1815));
        assert!(d9 >= Duration::minutes(30) && d9 <= Duration::seconds(1815));

        let with_ra = compute_next_reconcile_delay(id, 1, Some(900));
        assert_eq!(with_ra, Duration::seconds(900));

        let started = Utc::now();
        let a10 =
            evaluate_uncertainty_alerts(started, started + Duration::minutes(10), false, false);
        assert!(!a10.emit_15m_alert && !a10.emit_60m_escalation);

        let a20 =
            evaluate_uncertainty_alerts(started, started + Duration::minutes(20), false, false);
        assert!(a20.emit_15m_alert && !a20.emit_60m_escalation);

        let a65 =
            evaluate_uncertainty_alerts(started, started + Duration::minutes(65), true, false);
        assert!(!a65.emit_15m_alert && a65.emit_60m_escalation);
    }
}
