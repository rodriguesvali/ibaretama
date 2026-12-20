use std::future::Future;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Utc};
use tokio::sync::watch;
use uuid::Uuid;

use crate::inventory::{
    application::reservation_service::{
        ReservationActor, ReservationRepository, ReservationService,
    },
    domain::{InventoryError, reservation::ReleaseTarget},
};

/// DOM-08: Default PostgreSQL reconciliation worker polling interval (60 seconds).
pub const DEFAULT_WORKER_INTERVAL: StdDuration = StdDuration::from_secs(60);
pub const DEFAULT_WORKER_BATCH_SIZE: i64 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconciliationOutcome {
    PaymentApproved {
        reason: String,
    },
    ConfirmedNoPaymentPossible {
        reason: String,
    },
    UncertainOrPending {
        reason: String,
        retry_after_seconds: Option<u64>,
    },
}

/// Outbound port queried strictly OUTSIDE database transactions/locks to verify official payment state (DOM-08 / COM-08).
pub trait ReservationPaymentReconciler: Send + Sync {
    fn check_payment_status(
        &self,
        reservation_id: Uuid,
        order_id: Uuid,
    ) -> impl Future<Output = ReconciliationOutcome> + Send;
}

/// Safe fail-closed reconciler used until Onda 4 connects the verified payment provider adapter.
/// Never releases stock on local timeout alone (DOM-08).
#[derive(Debug, Clone, Copy, Default)]
pub struct FailClosedUnconfiguredReconciler;

impl ReservationPaymentReconciler for FailClosedUnconfiguredReconciler {
    async fn check_payment_status(
        &self,
        _reservation_id: Uuid,
        _order_id: Uuid,
    ) -> ReconciliationOutcome {
        ReconciliationOutcome::UncertainOrPending {
            reason: "payment provider reconciler not configured; preserving reservation safely"
                .into(),
            retry_after_seconds: None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkerTickSummary {
    pub promoted_to_reconciling: usize,
    pub consumed: usize,
    pub expired: usize,
    pub rescheduled: usize,
    pub alerts_15m: usize,
    pub escalations_60m: usize,
}

#[derive(Debug, Clone)]
pub struct ReservationReconciliationWorker<R, P> {
    service: ReservationService<R>,
    reconciler: P,
    batch_size: i64,
}

impl<R: ReservationRepository, P: ReservationPaymentReconciler>
    ReservationReconciliationWorker<R, P>
{
    pub fn new(service: ReservationService<R>, reconciler: P) -> Self {
        Self {
            service,
            reconciler,
            batch_size: DEFAULT_WORKER_BATCH_SIZE,
        }
    }

    pub fn with_batch_size(mut self, batch_size: i64) -> Self {
        self.batch_size = batch_size.max(1);
        self
    }

    /// Executes one recoverable reconciliation pass against persisted PostgreSQL reservations (DOM-08 / DAT-04).
    pub async fn run_tick(&self, now: DateTime<Utc>) -> Result<WorkerTickSummary, InventoryError> {
        let mut summary = WorkerTickSummary::default();

        // 1. Move overdue ACTIVE reservations into RECONCILING without releasing stock.
        let promoted = self
            .service
            .promote_expired_active_to_reconciling(now, self.batch_size)
            .await?;
        summary.promoted_to_reconciling = promoted.len();

        // 2. Fetch due RECONCILING reservations.
        let due = self
            .service
            .list_due_reconciling_reservations(now, self.batch_size)
            .await?;

        for res in due {
            // 3. Query external payment truth STRICTLY outside any DB transaction/lock.
            let outcome = self
                .reconciler
                .check_payment_status(res.id, res.order_id)
                .await;

            // 4. Revalidate & apply idempotent transactional effect.
            match outcome {
                ReconciliationOutcome::PaymentApproved { reason } => {
                    match self
                        .service
                        .consume_on_verified_payment(
                            res.id,
                            ReservationActor::System,
                            &reason,
                            None,
                            now,
                        )
                        .await
                    {
                        Ok(_) => summary.consumed += 1,
                        Err(InventoryError::Conflict(msg)) => {
                            tracing::info!(
                                reservation_id = %res.id,
                                detail = %msg,
                                "reservation transitioned concurrently before worker consumption"
                            );
                        }
                        Err(err) => return Err(err),
                    }
                }
                ReconciliationOutcome::ConfirmedNoPaymentPossible { reason } => {
                    match self
                        .service
                        .release_reservation(
                            res.id,
                            ReleaseTarget::Expired,
                            ReservationActor::System,
                            &reason,
                            None,
                            now,
                        )
                        .await
                    {
                        Ok(_) => summary.expired += 1,
                        Err(InventoryError::Conflict(msg)) => {
                            tracing::info!(
                                reservation_id = %res.id,
                                detail = %msg,
                                "reservation transitioned concurrently before worker expiration"
                            );
                        }
                        Err(err) => return Err(err),
                    }
                }
                ReconciliationOutcome::UncertainOrPending {
                    reason,
                    retry_after_seconds,
                } => {
                    let (updated, alerts) = self
                        .service
                        .record_reconciliation_retry(res.id, now, &reason, retry_after_seconds)
                        .await?;
                    summary.rescheduled += 1;

                    if alerts.emit_15m_alert {
                        summary.alerts_15m += 1;
                        tracing::warn!(
                            reservation_id = %updated.id,
                            order_id = %updated.order_id,
                            attempts = updated.reconcile_attempts,
                            "reservation reconciliation uncertain for >= 15 minutes (COM-08)"
                        );
                    }
                    if alerts.emit_60m_escalation {
                        summary.escalations_60m += 1;
                        tracing::error!(
                            reservation_id = %updated.id,
                            order_id = %updated.order_id,
                            attempts = updated.reconcile_attempts,
                            "reservation reconciliation uncertain for >= 60 minutes; operator attention required (COM-08)"
                        );
                    }
                }
            }
        }

        Ok(summary)
    }

    pub async fn run_loop(self, interval: StdDuration, mut shutdown_rx: watch::Receiver<bool>) {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if let Err(err) = self.run_tick(Utc::now()).await {
                        tracing::error!(error = %err, "reservation reconciliation worker tick failed");
                    }
                }
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        tracing::info!("reservation reconciliation worker shutting down gracefully");
                        break;
                    }
                }
            }
        }
    }
}
