use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::payments::domain::PaymentError;

/// COM-09: RefundRequest finite state machine.
/// REQUESTED -> AUTHORIZED (ADMIN-only) -> PROCESSING -> CONFIRMED | FAILED | UNKNOWN.
/// FAILED/UNKNOWN may re-enter PROCESSING ONLY after provider reconciliation confirms no duplicate refund.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RefundRequestStatus {
    Requested,
    Authorized,
    Processing,
    Confirmed,
    Failed,
    Unknown,
}

impl RefundRequestStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Requested => "REQUESTED",
            Self::Authorized => "AUTHORIZED",
            Self::Processing => "PROCESSING",
            Self::Confirmed => "CONFIRMED",
            Self::Failed => "FAILED",
            Self::Unknown => "UNKNOWN",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, PaymentError> {
        match raw {
            "REQUESTED" => Ok(Self::Requested),
            "AUTHORIZED" => Ok(Self::Authorized),
            "PROCESSING" => Ok(Self::Processing),
            "CONFIRMED" => Ok(Self::Confirmed),
            "FAILED" => Ok(Self::Failed),
            "UNKNOWN" => Ok(Self::Unknown),
            other => Err(PaymentError::Internal(format!(
                "unknown refund_request_status in database: {other}"
            ))),
        }
    }

    pub fn can_transition_to(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Requested, Self::Authorized)
                | (Self::Authorized, Self::Processing)
                | (Self::Processing, Self::Confirmed)
                | (Self::Processing, Self::Failed)
                | (Self::Processing, Self::Unknown)
                | (Self::Unknown, Self::Processing)
                | (Self::Unknown, Self::Confirmed)
                | (Self::Failed, Self::Processing)
        )
    }

    /// Whether this status counts toward the cumulative refundable ceiling (COM-09).
    /// FAILED refunds do not consume ceiling until re-submitted; CONFIRMED, PROCESSING, AUTHORIZED,
    /// UNKNOWN, and REQUESTED reserve capacity to prevent over-refunding.
    pub fn consumes_ceiling(self) -> bool {
        !matches!(self, Self::Failed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReturnInspectionDisposition {
    AptForReturn,
    Loss,
}

impl ReturnInspectionDisposition {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::AptForReturn => "APT_FOR_RETURN",
            Self::Loss => "LOSS",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, PaymentError> {
        match raw {
            "APT_FOR_RETURN" => Ok(Self::AptForReturn),
            "LOSS" => Ok(Self::Loss),
            other => Err(PaymentError::Internal(format!(
                "unknown return_inspection_disposition in database: {other}"
            ))),
        }
    }
}

/// Validates COM-09 cumulative refund ceiling:
/// `already_committed + open_disputed_amount + new_amount <= captured_amount`.
pub fn validate_refund_ceiling(
    captured_amount: Decimal,
    already_committed: Decimal,
    open_disputed_amount: Decimal,
    new_amount: Decimal,
) -> Result<(), PaymentError> {
    if new_amount <= Decimal::ZERO {
        return Err(PaymentError::InvalidInput(
            "refund amount must be strictly positive".into(),
        ));
    }
    let remaining = captured_amount - already_committed - open_disputed_amount;
    if new_amount > remaining {
        return Err(PaymentError::Conflict(format!(
            "Estorno solicitado ({new_amount:.2}) excede o teto estornavel restante ({remaining:.2}) sobre valor capturado ({captured_amount:.2}) (COM-09)."
        )));
    }
    Ok(())
}

/// Validates COM-09 return inspection invariant for UNIQUE specimens:
/// a returned UNIQUE specimen can only re-enter stock (`APT_FOR_RETURN`) if explicitly confirmed as the same specimen and quantity == 1.
pub fn validate_return_inspection(
    is_unique: bool,
    quantity: i32,
    disposition: ReturnInspectionDisposition,
    is_same_unique_specimen: bool,
    condition_notes: &str,
) -> Result<(), PaymentError> {
    if quantity <= 0 {
        return Err(PaymentError::InvalidInput(
            "return inspection quantity must be positive".into(),
        ));
    }
    if condition_notes.trim().is_empty() {
        return Err(PaymentError::InvalidInput(
            "condition_notes is mandatory for return inspection (COM-09)".into(),
        ));
    }
    if is_unique && disposition == ReturnInspectionDisposition::AptForReturn {
        if quantity != 1 {
            return Err(PaymentError::InvalidInput(
                "UNIQUE return inspection quantity must be 1".into(),
            ));
        }
        if !is_same_unique_specimen {
            return Err(PaymentError::Conflict(
                "Exemplar UNIQUE devolvido so pode reintegrar estoque se confirmado como o mesmo exemplar da venda (COM-09 / DOM-07)."
                    .into(),
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RefundRequestRecord {
    pub id: Uuid,
    pub order_id: Uuid,
    pub payment_effect_id: Uuid,
    pub provider_code: String,
    pub provider_payment_id: String,
    pub idempotency_key: String,
    pub currency: String,
    pub requested_amount: String,
    pub captured_amount: String,
    pub status: RefundRequestStatus,
    pub reason: String,
    pub requested_by: Uuid,
    pub authorized_by: Option<Uuid>,
    pub authorized_at: Option<DateTime<Utc>>,
    pub authorization_note: Option<String>,
    pub provider_refund_id: Option<String>,
    pub provider_status: Option<String>,
    pub last_error: Option<String>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReturnInspectionRecord {
    pub id: Uuid,
    pub order_id: Uuid,
    pub product_id: Uuid,
    pub quantity: i32,
    pub disposition: ReturnInspectionDisposition,
    pub is_same_unique_specimen: bool,
    pub condition_notes: String,
    pub inspected_by: Uuid,
    pub inventory_movement_id: Option<Uuid>,
    pub inspected_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PaymentDisputeRecord {
    pub id: Uuid,
    pub order_id: Uuid,
    pub provider_code: String,
    pub provider_dispute_id: String,
    pub provider_payment_id: Option<String>,
    pub disputed_amount: String,
    pub status: String,
    pub reason: String,
    pub evidence_summary: String,
    pub recorded_by: Uuid,
    pub resolved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_com09_refund_fsm() {
        assert!(RefundRequestStatus::Requested.can_transition_to(RefundRequestStatus::Authorized));
        assert!(!RefundRequestStatus::Requested.can_transition_to(RefundRequestStatus::Processing));
        assert!(!RefundRequestStatus::Requested.can_transition_to(RefundRequestStatus::Confirmed));

        assert!(RefundRequestStatus::Authorized.can_transition_to(RefundRequestStatus::Processing));
        assert!(RefundRequestStatus::Processing.can_transition_to(RefundRequestStatus::Confirmed));
        assert!(RefundRequestStatus::Processing.can_transition_to(RefundRequestStatus::Failed));
        assert!(RefundRequestStatus::Processing.can_transition_to(RefundRequestStatus::Unknown));

        assert!(RefundRequestStatus::Unknown.can_transition_to(RefundRequestStatus::Confirmed));
        assert!(RefundRequestStatus::Unknown.can_transition_to(RefundRequestStatus::Processing));
        assert!(RefundRequestStatus::Failed.can_transition_to(RefundRequestStatus::Processing));

        // Confirmed is strictly terminal
        for target in [
            RefundRequestStatus::Requested,
            RefundRequestStatus::Authorized,
            RefundRequestStatus::Processing,
            RefundRequestStatus::Failed,
            RefundRequestStatus::Unknown,
        ] {
            assert!(!RefundRequestStatus::Confirmed.can_transition_to(target));
        }
    }

    #[test]
    fn enforces_com09_cumulative_refund_ceiling_and_disputes() {
        let captured = Decimal::new(15000, 2); // 150.00
        assert!(
            validate_refund_ceiling(
                captured,
                Decimal::new(5000, 2),
                Decimal::ZERO,
                Decimal::new(10000, 2)
            )
            .is_ok()
        );
        // Over ceiling by 0.01 rejected
        assert!(
            validate_refund_ceiling(
                captured,
                Decimal::new(5000, 2),
                Decimal::ZERO,
                Decimal::new(10001, 2)
            )
            .is_err()
        );
        // Open dispute reduces refundable ceiling to prevent duplicate reimbursement
        assert!(
            validate_refund_ceiling(
                captured,
                Decimal::ZERO,
                Decimal::new(15000, 2),
                Decimal::new(100, 2)
            )
            .is_err()
        );
    }

    #[test]
    fn enforces_unique_return_same_specimen_rule() {
        assert!(
            validate_return_inspection(
                true,
                1,
                ReturnInspectionDisposition::AptForReturn,
                false,
                "Planta saudavel"
            )
            .is_err()
        );
        assert!(
            validate_return_inspection(
                true,
                1,
                ReturnInspectionDisposition::AptForReturn,
                true,
                "Mesmo exemplar confirmado por foto"
            )
            .is_ok()
        );
        // Loss never requires same-specimen return check because it does not re-enter stock
        assert!(
            validate_return_inspection(
                true,
                1,
                ReturnInspectionDisposition::Loss,
                false,
                "Chegou desidratada sem recuperacao"
            )
            .is_ok()
        );
    }
}
