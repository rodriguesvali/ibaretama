use chrono::{DateTime, Duration, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::orders::domain::OrderStatus;
use crate::shipping::domain::ShippingError;

/// LOG-05: Default periodic carrier tracking interval after physical dispatch (6 hours).
pub const TRACKING_SYNC_INTERVAL_HOURS: i64 = 6;

/// LOG-04: Default small label price tolerance absorbed by the store without blocking (R$ 5.00).
/// Material divergences above this threshold require explicit recorded approval (never silent customer charge).
pub const DEFAULT_ABSORBED_COST_TOLERANCE_CENTS: i64 = 500;

/// LOG-05: 7-state Shipment lifecycle FSM.
/// Purchase of label (`LABEL_READY`) is NOT physical dispatch (`SHIPPED`).
/// `CANCELLED` is only allowed BEFORE physical handoff (`SHIPPED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ShipmentStatus {
    Pending,
    Preparing,
    LabelPending,
    LabelReady,
    Shipped,
    Delivered,
    Cancelled,
}

impl ShipmentStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Preparing => "PREPARING",
            Self::LabelPending => "LABEL_PENDING",
            Self::LabelReady => "LABEL_READY",
            Self::Shipped => "SHIPPED",
            Self::Delivered => "DELIVERED",
            Self::Cancelled => "CANCELLED",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, ShippingError> {
        match raw {
            "PENDING" => Ok(Self::Pending),
            "PREPARING" => Ok(Self::Preparing),
            "LABEL_PENDING" => Ok(Self::LabelPending),
            "LABEL_READY" => Ok(Self::LabelReady),
            "SHIPPED" => Ok(Self::Shipped),
            "DELIVERED" => Ok(Self::Delivered),
            "CANCELLED" => Ok(Self::Cancelled),
            other => Err(ShippingError::Internal(format!(
                "unknown shipment_status in database: {other}"
            ))),
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Delivered | Self::Cancelled)
    }

    pub fn can_transition_to(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Pending, Self::Preparing)
                | (Self::Pending, Self::Cancelled)
                | (Self::Preparing, Self::LabelPending)
                | (Self::Preparing, Self::Cancelled)
                | (Self::LabelPending, Self::LabelReady)
                | (Self::LabelPending, Self::Cancelled)
                | (Self::LabelReady, Self::Shipped)
                | (Self::LabelReady, Self::Cancelled)
                | (Self::Shipped, Self::Delivered)
        )
    }

    /// LOG-04: Cancelled labels can NEVER be printed or dispatched.
    pub fn allows_label_print(self) -> bool {
        matches!(self, Self::LabelReady | Self::Shipped | Self::Delivered)
    }
}

/// LOG-10: Fiscal & phytosanitary document categories (external reference only; never auto-issued).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ComplianceDocumentType {
    NfeAccessKey,
    ContentDeclaration,
    RenasemProof,
    PtvTransitPermit,
    OtherCompliance,
}

impl ComplianceDocumentType {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::NfeAccessKey => "NFE_ACCESS_KEY",
            Self::ContentDeclaration => "CONTENT_DECLARATION",
            Self::RenasemProof => "RENASEM_PROOF",
            Self::PtvTransitPermit => "PTV_TRANSIT_PERMIT",
            Self::OtherCompliance => "OTHER_COMPLIANCE",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, ShippingError> {
        match raw {
            "NFE_ACCESS_KEY" => Ok(Self::NfeAccessKey),
            "CONTENT_DECLARATION" => Ok(Self::ContentDeclaration),
            "RENASEM_PROOF" => Ok(Self::RenasemProof),
            "PTV_TRANSIT_PERMIT" => Ok(Self::PtvTransitPermit),
            "OTHER_COMPLIANCE" => Ok(Self::OtherCompliance),
            other => Err(ShippingError::InvalidInput(format!(
                "invalid compliance document type '{other}'"
            ))),
        }
    }

    /// Primary shipping fiscal/content document required before dispatching any package (LOG-10).
    pub fn satisfies_primary_shipping_doc(self) -> bool {
        matches!(self, Self::NfeAccessKey | Self::ContentDeclaration)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ShipmentIncidentType {
    Delay,
    AgencyHold,
    Lost,
    Damaged,
    ReturnToSender,
    PriceDivergence,
    LabelUncertain,
}

impl ShipmentIncidentType {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Delay => "DELAY",
            Self::AgencyHold => "AGENCY_HOLD",
            Self::Lost => "LOST",
            Self::Damaged => "DAMAGED",
            Self::ReturnToSender => "RETURN_TO_SENDER",
            Self::PriceDivergence => "PRICE_DIVERGENCE",
            Self::LabelUncertain => "LABEL_UNCERTAIN",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, ShippingError> {
        match raw {
            "DELAY" => Ok(Self::Delay),
            "AGENCY_HOLD" => Ok(Self::AgencyHold),
            "LOST" => Ok(Self::Lost),
            "DAMAGED" => Ok(Self::Damaged),
            "RETURN_TO_SENDER" => Ok(Self::ReturnToSender),
            "PRICE_DIVERGENCE" => Ok(Self::PriceDivergence),
            "LABEL_UNCERTAIN" => Ok(Self::LabelUncertain),
            other => Err(ShippingError::InvalidInput(format!(
                "invalid shipment incident type '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DispatchGateInput {
    pub order_status: OrderStatus,
    pub bare_root_inspected: bool,
    pub open_blocking_order_incidents: i64,
    pub open_blocking_stock_incidents: i64,
    pub open_blocking_shipment_incidents: i64,
    pub compliance_document_types: Vec<ComplianceDocumentType>,
    pub quoted_shipping_amount: Decimal,
    pub actual_label_cost: Option<Decimal>,
    pub cost_divergence_approved: bool,
}

/// Validates all mandatory LOG-01 / LOG-04 / LOG-06 / LOG-10 gates before label purchase or physical dispatch.
pub fn validate_dispatch_gates(input: &DispatchGateInput) -> Result<(), ShippingError> {
    if !matches!(
        input.order_status,
        OrderStatus::Paid | OrderStatus::Preparing
    ) {
        return Err(ShippingError::Conflict(format!(
            "Pedido em estado {} nao pode ser expedido (exige PAID ou PREPARING).",
            input.order_status.as_db_str()
        )));
    }
    if input.open_blocking_order_incidents > 0 {
        return Err(ShippingError::Conflict(
            "Expedicao bloqueada: existem ocorrencias bloqueantes abertas no pedido.".into(),
        ));
    }
    if input.open_blocking_stock_incidents > 0 {
        return Err(ShippingError::Conflict(
            "Expedicao bloqueada: existe deficit de estoque comprometido em aberto (LOG-06). Resolva ou estorne antes de despachar.".into(),
        ));
    }
    if input.open_blocking_shipment_incidents > 0 {
        return Err(ShippingError::Conflict(
            "Expedicao bloqueada: existem ocorrencias logisticas bloqueantes abertas.".into(),
        ));
    }
    if !input.bare_root_inspected {
        return Err(ShippingError::Conflict(
            "Inspecao obrigatoria em raiz nua (LOG-01) nao confirmada para esta expedicao.".into(),
        ));
    }
    let has_primary_doc = input
        .compliance_document_types
        .iter()
        .any(|d| d.satisfies_primary_shipping_doc());
    if !has_primary_doc {
        return Err(ShippingError::Conflict(
            "Documentacao obrigatoria ausente (LOG-10): registre ao menos NF-e ou Declaracao de Conteudo antes de contratar/despachar.".into(),
        ));
    }
    if let Some(actual) = input.actual_label_cost {
        let tolerance = Decimal::new(DEFAULT_ABSORBED_COST_TOLERANCE_CENTS, 2);
        if actual > input.quoted_shipping_amount + tolerance && !input.cost_divergence_approved {
            return Err(ShippingError::Conflict(format!(
                "Divergencia material no custo da etiqueta (cotado R$ {:.2}, real R$ {:.2}) exige resolucao explicita sem cobranca silenciosa ao cliente (LOG-04).",
                input.quoted_shipping_amount, actual
            )));
        }
    }
    Ok(())
}

/// LOG-05: Computes next periodic tracking sync timestamp (6h on success, exponential backoff on failure).
pub fn compute_next_tracking_sync(now: DateTime<Utc>, failed_attempts: i32) -> DateTime<Utc> {
    if failed_attempts <= 0 {
        return now + Duration::hours(TRACKING_SYNC_INTERVAL_HOURS);
    }
    let minutes = match failed_attempts {
        1 => 15,
        2 => 30,
        3 => 60,
        4 => 180,
        _ => 360,
    };
    now + Duration::minutes(minutes)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TrackingEventRecord {
    pub id: Uuid,
    pub status_code: String,
    pub description: String,
    pub location: Option<String>,
    pub occurred_at: DateTime<Utc>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ComplianceDocumentRecord {
    pub id: Uuid,
    pub order_id: Uuid,
    pub document_type: ComplianceDocumentType,
    pub reference_code: String,
    pub external_uri: Option<String>,
    pub notes: String,
    pub recorded_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ShipmentIncidentRecord {
    pub id: Uuid,
    pub shipment_id: Uuid,
    pub incident_type: ShipmentIncidentType,
    pub status: String,
    pub blocking: bool,
    pub summary: String,
    pub evidence_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_log05_shipment_fsm_and_blocks_cancel_after_shipped() {
        assert!(ShipmentStatus::Pending.can_transition_to(ShipmentStatus::Preparing));
        assert!(ShipmentStatus::Preparing.can_transition_to(ShipmentStatus::LabelPending));
        assert!(ShipmentStatus::LabelPending.can_transition_to(ShipmentStatus::LabelReady));
        assert!(ShipmentStatus::LabelReady.can_transition_to(ShipmentStatus::Shipped));
        assert!(ShipmentStatus::Shipped.can_transition_to(ShipmentStatus::Delivered));

        // Pre-dispatch cancellation is allowed
        assert!(ShipmentStatus::Pending.can_transition_to(ShipmentStatus::Cancelled));
        assert!(ShipmentStatus::Preparing.can_transition_to(ShipmentStatus::Cancelled));
        assert!(ShipmentStatus::LabelPending.can_transition_to(ShipmentStatus::Cancelled));
        assert!(ShipmentStatus::LabelReady.can_transition_to(ShipmentStatus::Cancelled));

        // Post-dispatch cancellation & terminal transitions are strictly forbidden
        assert!(!ShipmentStatus::Shipped.can_transition_to(ShipmentStatus::Cancelled));
        assert!(!ShipmentStatus::Delivered.can_transition_to(ShipmentStatus::Cancelled));
        assert!(!ShipmentStatus::Cancelled.can_transition_to(ShipmentStatus::Preparing));

        assert!(!ShipmentStatus::Cancelled.allows_label_print());
        assert!(ShipmentStatus::LabelReady.allows_label_print());
    }

    #[test]
    fn enforces_dispatch_gates_for_log01_log04_log06_and_log10() {
        let base = DispatchGateInput {
            order_status: OrderStatus::Preparing,
            bare_root_inspected: true,
            open_blocking_order_incidents: 0,
            open_blocking_stock_incidents: 0,
            open_blocking_shipment_incidents: 0,
            compliance_document_types: vec![ComplianceDocumentType::NfeAccessKey],
            quoted_shipping_amount: Decimal::new(2200, 2),
            actual_label_cost: Some(Decimal::new(2400, 2)), // +2.00 within 5.00 absorbed tolerance
            cost_divergence_approved: false,
        };
        assert!(validate_dispatch_gates(&base).is_ok());

        // Missing compliance document blocked (LOG-10)
        let mut no_doc = base.clone();
        no_doc.compliance_document_types.clear();
        assert!(validate_dispatch_gates(&no_doc).is_err());

        // Blocking stock deficit incident blocked (LOG-06)
        let mut stock_deficit = base.clone();
        stock_deficit.open_blocking_stock_incidents = 1;
        assert!(validate_dispatch_gates(&stock_deficit).is_err());

        // Unpaid or cancelled order blocked
        let mut unpaid = base.clone();
        unpaid.order_status = OrderStatus::PendingPayment;
        assert!(validate_dispatch_gates(&unpaid).is_err());

        // Material shipping cost divergence (> R$ 5.00) blocked unless explicitly approved (LOG-04)
        let mut cost_div = base.clone();
        cost_div.actual_label_cost = Some(Decimal::new(3500, 2));
        assert!(validate_dispatch_gates(&cost_div).is_err());
        cost_div.cost_divergence_approved = true;
        assert!(validate_dispatch_gates(&cost_div).is_ok());
    }

    #[test]
    fn computes_6h_tracking_schedule_and_failure_backoff() {
        let now = Utc::now();
        assert_eq!(compute_next_tracking_sync(now, 0), now + Duration::hours(6));
        assert_eq!(
            compute_next_tracking_sync(now, 1),
            now + Duration::minutes(15)
        );
        assert_eq!(
            compute_next_tracking_sync(now, 3),
            now + Duration::minutes(60)
        );
    }
}
