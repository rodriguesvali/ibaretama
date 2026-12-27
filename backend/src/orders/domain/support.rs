use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::orders::domain::OrderError;

/// LOG-08: Support ticket lifecycle (OPEN / IN_PROGRESS / RESOLVED).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupportTicketStatus {
    Open,
    InProgress,
    Resolved,
}

impl SupportTicketStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Open => "OPEN",
            Self::InProgress => "IN_PROGRESS",
            Self::Resolved => "RESOLVED",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, OrderError> {
        match raw {
            "OPEN" => Ok(Self::Open),
            "IN_PROGRESS" => Ok(Self::InProgress),
            "RESOLVED" => Ok(Self::Resolved),
            other => Err(OrderError::Internal(format!(
                "unknown support_ticket_status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupportCategory {
    AddressCorrection,
    DeliveryIssue,
    StockUnavailability,
    AgencyPickup,
    CancellationReturn,
    AccessIssue,
    Other,
}

impl SupportCategory {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::AddressCorrection => "ADDRESS_CORRECTION",
            Self::DeliveryIssue => "DELIVERY_ISSUE",
            Self::StockUnavailability => "STOCK_UNAVAILABILITY",
            Self::AgencyPickup => "AGENCY_PICKUP",
            Self::CancellationReturn => "CANCELLATION_RETURN",
            Self::AccessIssue => "ACCESS_ISSUE",
            Self::Other => "OTHER",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, OrderError> {
        match raw {
            "ADDRESS_CORRECTION" => Ok(Self::AddressCorrection),
            "DELIVERY_ISSUE" => Ok(Self::DeliveryIssue),
            "STOCK_UNAVAILABILITY" => Ok(Self::StockUnavailability),
            "AGENCY_PICKUP" => Ok(Self::AgencyPickup),
            "CANCELLATION_RETURN" => Ok(Self::CancellationReturn),
            "ACCESS_ISSUE" => Ok(Self::AccessIssue),
            "OTHER" => Ok(Self::Other),
            other => Err(OrderError::Internal(format!(
                "unknown support category: {other}"
            ))),
        }
    }
}

/// LOG-08 / ADR-014: Selective email triggers ONLY.
/// Payment rejections, promotional emails, and routine status transitions are deliberately excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EmailNotificationTrigger {
    AddressCorrectionRequired,
    DeliveryIncidentAction,
    StockUnavailabilityDecision,
    AgencyPickupRequired,
    LegalOrderConfirmation,
}

impl EmailNotificationTrigger {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::AddressCorrectionRequired => "ADDRESS_CORRECTION_REQUIRED",
            Self::DeliveryIncidentAction => "DELIVERY_INCIDENT_ACTION",
            Self::StockUnavailabilityDecision => "STOCK_UNAVAILABILITY_DECISION",
            Self::AgencyPickupRequired => "AGENCY_PICKUP_REQUIRED",
            Self::LegalOrderConfirmation => "LEGAL_ORDER_CONFIRMATION",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, OrderError> {
        match raw {
            "ADDRESS_CORRECTION_REQUIRED" => Ok(Self::AddressCorrectionRequired),
            "DELIVERY_INCIDENT_ACTION" => Ok(Self::DeliveryIncidentAction),
            "STOCK_UNAVAILABILITY_DECISION" => Ok(Self::StockUnavailabilityDecision),
            "AGENCY_PICKUP_REQUIRED" => Ok(Self::AgencyPickupRequired),
            "LEGAL_ORDER_CONFIRMATION" => Ok(Self::LegalOrderConfirmation),
            other => Err(OrderError::InvalidInput(format!(
                "gatilho de notificacao nao permitido pela politica seletiva LOG-08: '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EmailOutboxStatus {
    Pending,
    Sent,
    FailedFinal,
}

impl EmailOutboxStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Sent => "SENT",
            Self::FailedFinal => "FAILED_FINAL",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, OrderError> {
        match raw {
            "PENDING" => Ok(Self::Pending),
            "SENT" => Ok(Self::Sent),
            "FAILED_FINAL" => Ok(Self::FailedFinal),
            other => Err(OrderError::Internal(format!(
                "unknown email_outbox_status: {other}"
            ))),
        }
    }
}

/// LOG-08 exact retry schedule after a failed send attempt:
/// - Attempt 1 fails -> retry in 5 minutes
/// - Attempt 2 fails -> retry in 30 minutes
/// - Attempt 3 fails -> retry in 2 hours (120 minutes)
/// - Attempt 4 fails (all 3 retries exhausted) -> None (transition to FAILED_FINAL, visible for manual resend)
pub fn compute_outbox_next_retry(
    failed_attempt_count: i32,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    match failed_attempt_count {
        1 => Some(now + Duration::minutes(5)),
        2 => Some(now + Duration::minutes(30)),
        3 => Some(now + Duration::hours(2)),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SupportTicketMessageRecord {
    pub id: Uuid,
    pub ticket_id: Uuid,
    pub actor_type: String,
    pub actor_id: Option<Uuid>,
    pub body: String,
    pub evidence_reference: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SupportTicketRecord {
    pub id: Uuid,
    pub public_protocol: String,
    pub order_id: Option<Uuid>,
    pub order_public_number: Option<String>,
    pub customer_id: Option<Uuid>,
    pub requester_email: Option<String>,
    pub category: SupportCategory,
    pub subject: String,
    pub status: SupportTicketStatus,
    pub assigned_to: Option<Uuid>,
    pub resolution_summary: Option<String>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub messages: Vec<SupportTicketMessageRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EmailOutboxRecord {
    pub id: Uuid,
    pub dedup_key: String,
    pub order_id: Option<Uuid>,
    pub ticket_id: Option<Uuid>,
    pub trigger_type: EmailNotificationTrigger,
    pub recipient_email: String,
    pub subject: String,
    pub status: EmailOutboxStatus,
    pub attempts: i32,
    pub next_attempt_at: DateTime<Utc>,
    pub provider_message_id: Option<String>,
    pub last_error: Option<String>,
    pub sent_at: Option<DateTime<Utc>>,
    pub last_resent_by: Option<Uuid>,
    pub last_resent_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_log08_retry_schedule_5m_30m_2h_then_final_failure() {
        let base = DateTime::parse_from_rfc3339("2026-12-27T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        assert_eq!(
            compute_outbox_next_retry(1, base),
            Some(base + Duration::minutes(5))
        );
        assert_eq!(
            compute_outbox_next_retry(2, base),
            Some(base + Duration::minutes(30))
        );
        assert_eq!(
            compute_outbox_next_retry(3, base),
            Some(base + Duration::hours(2))
        );
        assert_eq!(compute_outbox_next_retry(4, base), None);
    }

    #[test]
    fn selective_trigger_parser_rejects_payment_rejection_and_routine_status() {
        assert!(EmailNotificationTrigger::from_db_str("ADDRESS_CORRECTION_REQUIRED").is_ok());
        assert!(EmailNotificationTrigger::from_db_str("AGENCY_PICKUP_REQUIRED").is_ok());
        assert!(EmailNotificationTrigger::from_db_str("PAYMENT_REJECTED").is_err());
        assert!(EmailNotificationTrigger::from_db_str("ROUTINE_STATUS_UPDATE").is_err());
        assert!(EmailNotificationTrigger::from_db_str("MARKETING").is_err());
    }
}
