use std::future::Future;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::inventory::domain::{
    InventoryError,
    reservation::{
        ReleaseTarget, RequestedProductLine, StockReservation, UncertaintyAlerts,
        canonical_reservation_request_hash,
    },
};

#[derive(Debug, Clone)]
pub struct ReserveForOrderCommand {
    pub customer_id: Uuid,
    pub order_id: Uuid,
    pub idempotency_key: String,
    pub requested_lines: Vec<RequestedProductLine>,
    pub now: DateTime<Utc>,
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationActor {
    System,
    User(Uuid),
}

impl ReservationActor {
    pub fn actor_type(self) -> &'static str {
        match self {
            Self::System => "SYSTEM",
            Self::User(_) => "USER",
        }
    }

    pub fn actor_id(self) -> Option<Uuid> {
        match self {
            Self::System => None,
            Self::User(id) => Some(id),
        }
    }
}

pub trait ReservationRepository: Send + Sync {
    fn reserve_for_order(
        &self,
        cmd: &ReserveForOrderCommand,
        request_hash: &str,
    ) -> impl Future<Output = Result<StockReservation, InventoryError>> + Send;

    fn mark_reconciling(
        &self,
        reservation_id: Uuid,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<StockReservation, InventoryError>> + Send;

    fn consume_on_verified_payment(
        &self,
        reservation_id: Uuid,
        actor: ReservationActor,
        reason: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<StockReservation, InventoryError>> + Send;

    fn release_reservation(
        &self,
        reservation_id: Uuid,
        target: ReleaseTarget,
        actor: ReservationActor,
        reason: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<StockReservation, InventoryError>> + Send;

    fn find_by_id(
        &self,
        reservation_id: Uuid,
    ) -> impl Future<Output = Result<Option<StockReservation>, InventoryError>> + Send;

    fn promote_expired_active_to_reconciling(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<Uuid>, InventoryError>> + Send;

    fn list_due_reconciling_reservations(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<StockReservation>, InventoryError>> + Send;

    fn record_reconciliation_retry(
        &self,
        reservation_id: Uuid,
        now: DateTime<Utc>,
        error_reason: &str,
        retry_after_seconds: Option<u64>,
    ) -> impl Future<Output = Result<(StockReservation, UncertaintyAlerts), InventoryError>> + Send;
}

/// Internal application service coordinating StockReservation lifecycle (DOM-08 / LOG-06).
/// Intentionally NOT exposed as a standalone public/admin HTTP creation endpoint per FIN-01;
/// integrated atomically with checkout/order confirmation in Onda 4.
#[derive(Debug, Clone)]
pub struct ReservationService<R> {
    repository: R,
}

impl<R: ReservationRepository> ReservationService<R> {
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub async fn reserve_for_order(
        &self,
        mut cmd: ReserveForOrderCommand,
    ) -> Result<StockReservation, InventoryError> {
        cmd.idempotency_key = cmd.idempotency_key.trim().to_string();
        if cmd.idempotency_key.is_empty() {
            return Err(InventoryError::InvalidInput(
                "idempotency_key is required for reservation".into(),
            ));
        }
        if cmd.requested_lines.is_empty() {
            return Err(InventoryError::InvalidInput(
                "reservation must contain at least one product".into(),
            ));
        }
        for line in &cmd.requested_lines {
            if line.quantity <= 0 {
                return Err(InventoryError::InvalidInput(
                    "reservation quantity must be positive".into(),
                ));
            }
        }

        let request_hash =
            canonical_reservation_request_hash(cmd.customer_id, cmd.order_id, &cmd.requested_lines);

        self.repository.reserve_for_order(&cmd, &request_hash).await
    }

    pub async fn mark_reconciling(
        &self,
        reservation_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<StockReservation, InventoryError> {
        self.repository.mark_reconciling(reservation_id, now).await
    }

    pub async fn consume_on_verified_payment(
        &self,
        reservation_id: Uuid,
        actor: ReservationActor,
        reason: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<StockReservation, InventoryError> {
        let trimmed = reason.trim();
        if trimmed.is_empty() {
            return Err(InventoryError::InvalidInput(
                "reason is required to consume reservation".into(),
            ));
        }
        self.repository
            .consume_on_verified_payment(reservation_id, actor, trimmed, request_id, now)
            .await
    }

    pub async fn release_reservation(
        &self,
        reservation_id: Uuid,
        target: ReleaseTarget,
        actor: ReservationActor,
        reason: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<StockReservation, InventoryError> {
        let trimmed = reason.trim();
        if trimmed.is_empty() {
            return Err(InventoryError::InvalidInput(
                "reason is required to release reservation".into(),
            ));
        }
        self.repository
            .release_reservation(reservation_id, target, actor, trimmed, request_id, now)
            .await
    }

    pub async fn find_by_id(
        &self,
        reservation_id: Uuid,
    ) -> Result<Option<StockReservation>, InventoryError> {
        self.repository.find_by_id(reservation_id).await
    }

    pub async fn promote_expired_active_to_reconciling(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<Uuid>, InventoryError> {
        self.repository
            .promote_expired_active_to_reconciling(now, limit)
            .await
    }

    pub async fn list_due_reconciling_reservations(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<StockReservation>, InventoryError> {
        self.repository
            .list_due_reconciling_reservations(now, limit)
            .await
    }

    pub async fn record_reconciliation_retry(
        &self,
        reservation_id: Uuid,
        now: DateTime<Utc>,
        error_reason: &str,
        retry_after_seconds: Option<u64>,
    ) -> Result<(StockReservation, UncertaintyAlerts), InventoryError> {
        self.repository
            .record_reconciliation_retry(reservation_id, now, error_reason, retry_after_seconds)
            .await
    }
}
