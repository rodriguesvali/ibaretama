use chrono::{DateTime, Duration, Utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::inventory::{
    adapters::outbound::pg_repository::insert_movement_in_tx,
    domain::{
        InventoryError,
        operations::{InventoryBalances, MovementType},
    },
};
use crate::orders::domain::OrderStatus;
use crate::payments::{
    application::ports::{CheckoutSessionLineItem, CreatedCheckoutSession},
    domain::{
        MERCADO_PAGO_PROVIDER_CODE, MercadoPagoMode, OfficialPaymentVerdict, PaymentError,
        validate_approved_payment_integrity,
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct OrderPaymentContext {
    pub order_id: Uuid,
    pub public_number: String,
    pub customer_id: Uuid,
    pub order_status: OrderStatus,
    pub order_created_at: DateTime<Utc>,
    pub currency: String,
    pub shipping_amount: Decimal,
    pub total_amount: Decimal,
    pub payer_email: Option<String>,
    pub items: Vec<CheckoutSessionLineItem>,
    pub reservation_id: Uuid,
    pub reservation_status: String,
    pub reservation_expires_at: DateTime<Utc>,
    pub payment_intent_id: Uuid,
    pub intent_status: String,
    pub provider_mode: MercadoPagoMode,
    pub active_attempt_checkout_url: Option<String>,
    pub active_attempt_provider_reference: Option<String>,
    pub active_attempt_expires_at: Option<DateTime<Utc>>,
    pub next_attempt_number: i32,
}

#[derive(Debug, Clone)]
pub struct PaymentInboxRow {
    pub id: Uuid,
    pub provider_code: String,
    pub dedup_key: String,
    pub event_type: String,
    pub provider_resource_id: String,
    pub attempts: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerdictApplyOutcome {
    AlreadyProcessedIdempotent,
    AppliedOrderPaid,
    RecordedLatePaymentException,
    RecordedDuplicatePaymentException,
    RecordedMismatchException,
    AppliedOrderCancelledAndReleased,
    StillPendingNoChange,
    OrderNotFound,
}

#[derive(Debug, Clone)]
pub struct PgPaymentRepository {
    pool: PgPool,
    expected_collector_id: Option<String>,
}

impl PgPaymentRepository {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            expected_collector_id: None,
        }
    }

    pub fn with_expected_collector_id(mut self, collector_id: Option<String>) -> Self {
        self.expected_collector_id = collector_id
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        self
    }

    pub async fn load_order_payment_context(
        &self,
        order_id: Uuid,
    ) -> Result<Option<OrderPaymentContext>, PaymentError> {
        let Some(row) = sqlx::query(
            "SELECT o.id, o.public_number, o.customer_id, o.status::text AS order_status,
                    o.created_at AS order_created_at, o.currency, o.shipping_amount, o.total_amount,
                    cp.contact_email,
                    sr.id AS reservation_id, sr.status::text AS reservation_status,
                    sr.expires_at AS reservation_expires_at,
                    pi.id AS payment_intent_id, pi.status::text AS intent_status,
                    pi.provider_mode,
                    pa.checkout_url AS active_checkout_url, pa.expires_at AS active_expires_at,
                    pa.provider_reference AS active_provider_reference,
                    COALESCE((SELECT MAX(attempt_number) FROM payment_attempts WHERE payment_intent_id = pi.id), 0)::int + 1 AS next_attempt_number
             FROM orders o
             INNER JOIN stock_reservations sr ON sr.order_id = o.id
             INNER JOIN payment_intents pi ON pi.order_id = o.id
             LEFT JOIN customer_profiles cp ON cp.user_id = o.customer_id
             LEFT JOIN payment_attempts pa ON pa.id = pi.active_attempt_id
             WHERE o.id = $1",
        )
        .bind(order_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| PaymentError::Internal(format!("failed to load payment context: {e}")))?
        else {
            return Ok(None);
        };

        let item_rows = sqlx::query(
            "SELECT sku, product_name, quantity, unit_price
             FROM order_items
             WHERE order_id = $1
             ORDER BY created_at ASC, id ASC",
        )
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| PaymentError::Internal(format!("failed to load order items: {e}")))?;

        let mut items = Vec::with_capacity(item_rows.len());
        for ir in item_rows {
            items.push(CheckoutSessionLineItem {
                sku: ir
                    .try_get("sku")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                title: ir
                    .try_get("product_name")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                quantity: ir
                    .try_get("quantity")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                unit_price: ir
                    .try_get("unit_price")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
            });
        }

        let order_status_str: String = row
            .try_get("order_status")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let order_status = OrderStatus::from_db_str(&order_status_str)
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let mode_str: String = row
            .try_get("provider_mode")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let provider_mode = MercadoPagoMode::parse(&mode_str).unwrap_or(MercadoPagoMode::Orders);
        let currency: String = row
            .try_get("currency")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        Ok(Some(OrderPaymentContext {
            order_id: row
                .try_get("id")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            public_number: row
                .try_get("public_number")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            customer_id: row
                .try_get("customer_id")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            order_status,
            order_created_at: row
                .try_get("order_created_at")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            currency: currency.trim().to_string(),
            shipping_amount: row
                .try_get("shipping_amount")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            total_amount: row
                .try_get("total_amount")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            payer_email: row
                .try_get("contact_email")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            items,
            reservation_id: row
                .try_get("reservation_id")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            reservation_status: row
                .try_get("reservation_status")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            reservation_expires_at: row
                .try_get("reservation_expires_at")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            payment_intent_id: row
                .try_get("payment_intent_id")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            intent_status: row
                .try_get("intent_status")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            provider_mode,
            active_attempt_checkout_url: row
                .try_get("active_checkout_url")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            active_attempt_provider_reference: row
                .try_get("active_provider_reference")
                .map_err(|err| PaymentError::Internal(err.to_string()))?,
            active_attempt_expires_at: row
                .try_get("active_expires_at")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            next_attempt_number: row
                .try_get("next_attempt_number")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
        }))
    }

    pub async fn is_order_paid(&self, order_id: Uuid) -> Result<bool, PaymentError> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM orders WHERE id = $1 AND status = 'PAID')")
            .bind(order_id)
            .fetch_one(&self.pool)
            .await
            .map_err(|err| PaymentError::Internal(err.to_string()))
    }

    pub async fn claim_initial_attempt(
        &self,
        ctx: &OrderPaymentContext,
        attempt_key: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, PaymentError> {
        // The unique attempt number gives exactly one caller ownership before any provider call.
        let claimed = sqlx::query(
            "WITH claimed AS (
             INSERT INTO payment_attempts (
                id, payment_intent_id, order_id, attempt_number, idempotency_key,
                provider_code, provider_mode, status, created_at, updated_at
             )
             SELECT $1, pi.id, o.id, 1, $3, pi.provider_code, pi.provider_mode, 'CREATED', $4, $4
             FROM payment_intents pi
             JOIN orders o ON o.id = pi.order_id
             JOIN stock_reservations sr ON sr.order_id = o.id
             WHERE pi.id = $2 AND pi.status = 'PENDING_INIT'
               AND o.status = 'PENDING_PAYMENT' AND sr.status = 'ACTIVE' AND sr.expires_at > $4
             FOR UPDATE OF sr
             ON CONFLICT DO NOTHING
             RETURNING id, payment_intent_id
             )
             UPDATE payment_intents pi
             SET active_attempt_id = claimed.id, updated_at = $4
             FROM claimed WHERE pi.id = claimed.payment_intent_id",
        )
        .bind(Uuid::new_v4())
        .bind(ctx.payment_intent_id)
        .bind(attempt_key)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|err| PaymentError::Internal(err.to_string()))?;

        Ok(claimed.rows_affected() == 1)
    }

    pub async fn record_created_attempt(
        &self,
        payment_intent_id: Uuid,
        idempotency_key: &str,
        session: &CreatedCheckoutSession,
        now: DateTime<Utc>,
    ) -> Result<(), PaymentError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|err| PaymentError::Internal(err.to_string()))?;
        sqlx::query(
            "UPDATE payment_intents SET status = 'READY', provider_mode = $2, updated_at = $3
             WHERE id = $1 AND status IN ('PENDING_INIT', 'FAILED_INIT', 'READY')",
        )
        .bind(payment_intent_id)
        .bind(session.provider_mode.as_str())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(format!("failed to update payment intent: {e}")))?;

        sqlx::query(
            "UPDATE payment_attempts
             SET provider_reference = $2, checkout_url = $3, expires_at = $4,
                 status = CASE WHEN status = 'CREATED' THEN 'PENDING' ELSE status END,
                 updated_at = $5
             WHERE idempotency_key = $1",
        )
        .bind(idempotency_key)
        .bind(&session.provider_reference)
        .bind(&session.checkout_url)
        .bind(session.expires_at)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(format!("failed to save payment session: {e}")))?;

        tx.commit()
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok(())
    }

    pub async fn record_failed_init(
        &self,
        payment_intent_id: Uuid,
        idempotency_key: &str,
        error_message: &str,
        now: DateTime<Utc>,
    ) -> Result<(), PaymentError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|err| PaymentError::Internal(err.to_string()))?;

        sqlx::query(
            "UPDATE payment_intents
             SET status = 'FAILED_INIT'::payment_intent_status, updated_at = $2
             WHERE id = $1 AND status IN ('PENDING_INIT', 'FAILED_INIT')",
        )
        .bind(payment_intent_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        sqlx::query(
            "UPDATE payment_attempts
             SET status = 'UNKNOWN', last_error = $2, updated_at = $3
             WHERE idempotency_key = $1 AND status = 'CREATED'",
        )
        .bind(idempotency_key)
        .bind(error_message)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok(())
    }

    /// COM-07 / DAT-02: Durable inbox persistence BEFORE HTTP 200 OK.
    /// Returns `(inbox_id, is_new)`.
    pub async fn persist_verified_webhook_inbox(
        &self,
        dedup_key: &str,
        x_request_id: Option<&str>,
        event_type: &str,
        provider_resource_id: &str,
        payload: &Value,
        now: DateTime<Utc>,
    ) -> Result<(Uuid, bool), PaymentError> {
        let new_id = Uuid::new_v4();
        let inserted = sqlx::query(
            "INSERT INTO payment_inbox (
                id, provider_code, dedup_key, x_request_id, event_type,
                provider_resource_id, signature_verified, payload, status,
                attempts, next_attempt_at, created_at, updated_at
             ) VALUES (
                $1, $2, $3, $4, $5,
                $6, TRUE, $7, 'RECEIVED'::payment_inbox_status,
                0, $8, $8, $8
             )
             ON CONFLICT (dedup_key) DO NOTHING
             RETURNING id",
        )
        .bind(new_id)
        .bind(MERCADO_PAGO_PROVIDER_CODE)
        .bind(dedup_key)
        .bind(x_request_id)
        .bind(event_type)
        .bind(provider_resource_id)
        .bind(payload)
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| PaymentError::Internal(format!("failed to persist payment_inbox: {e}")))?;

        if let Some(row) = inserted {
            let id: Uuid = row
                .try_get("id")
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok((id, true));
        }

        let existing_id: Uuid =
            sqlx::query_scalar("SELECT id FROM payment_inbox WHERE dedup_key = $1")
                .bind(dedup_key)
                .fetch_one(&self.pool)
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok((existing_id, false))
    }

    pub async fn list_due_inbox_items(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<PaymentInboxRow>, PaymentError> {
        let rows = sqlx::query(
            "WITH claimed AS (
                SELECT id
                FROM payment_inbox
                WHERE status IN ('RECEIVED', 'FAILED')
                  AND next_attempt_at <= $1
                  AND attempts < 20
                ORDER BY next_attempt_at ASC, created_at ASC
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             UPDATE payment_inbox pi
             SET next_attempt_at = $1 + INTERVAL '2 minutes',
                 updated_at = $1
             FROM claimed
             WHERE pi.id = claimed.id
             RETURNING pi.id, pi.provider_code, pi.dedup_key, pi.event_type, pi.provider_resource_id, pi.attempts",
        )
        .bind(now)
        .bind(limit.max(1))
        .fetch_all(&self.pool)
        .await
        .map_err(|e| PaymentError::Internal(format!("failed to query payment_inbox: {e}")))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(PaymentInboxRow {
                id: r
                    .try_get("id")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                provider_code: r
                    .try_get("provider_code")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                dedup_key: r
                    .try_get("dedup_key")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                event_type: r
                    .try_get("event_type")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                provider_resource_id: r
                    .try_get("provider_resource_id")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
                attempts: r
                    .try_get("attempts")
                    .map_err(|e| PaymentError::Internal(e.to_string()))?,
            });
        }
        Ok(out)
    }

    pub async fn mark_inbox_processed(
        &self,
        inbox_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), PaymentError> {
        sqlx::query(
            "UPDATE payment_inbox
             SET status = 'PROCESSED'::payment_inbox_status,
                 attempts = attempts + 1,
                 processed_at = $2,
                 last_error = NULL,
                 updated_at = $2
             WHERE id = $1",
        )
        .bind(inbox_id)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok(())
    }

    pub async fn mark_inbox_failed_retry(
        &self,
        inbox_id: Uuid,
        error_msg: &str,
        now: DateTime<Utc>,
    ) -> Result<(), PaymentError> {
        // Exponential backoff capped at 10 minutes
        sqlx::query(
            "UPDATE payment_inbox
             SET status = 'FAILED'::payment_inbox_status,
                 attempts = attempts + 1,
                 last_error = $2,
                 next_attempt_at = $3 + (LEAST(600, 30 * POWER(2, LEAST(attempts, 5)))::int * INTERVAL '1 second'),
                 updated_at = $3
             WHERE id = $1 AND status <> 'PROCESSED'::payment_inbox_status",
        )
        .bind(inbox_id)
        .bind(error_msg)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok(())
    }

    /// Atomically applies an official Mercado Pago verdict to PaymentEffects, Order, StockReservation, and Inventory.
    /// Zero external HTTP calls happen inside this transaction (DOM-10 / COM-07 / COM-08 / LOG-06).
    pub async fn apply_official_verdict(
        &self,
        verdict: &OfficialPaymentVerdict,
        inbox_id: Option<Uuid>,
        allow_cancel_unpaid: bool,
        reason_label: &str,
        now: DateTime<Utc>,
    ) -> Result<VerdictApplyOutcome, PaymentError> {
        match verdict {
            OfficialPaymentVerdict::Pending { .. } | OfficialPaymentVerdict::Uncertain { .. } => {
                Ok(VerdictApplyOutcome::StillPendingNoChange)
            }
            OfficialPaymentVerdict::Approved {
                provider_payment_id,
                external_reference,
                collector_id,
                currency,
                amount,
                provider_status,
                provider_status_detail,
            } => {
                let Ok(order_id) = Uuid::parse_str(external_reference.trim()) else {
                    return Ok(VerdictApplyOutcome::OrderNotFound);
                };
                self.apply_approved_in_tx(
                    order_id,
                    provider_payment_id,
                    external_reference,
                    collector_id.as_deref(),
                    currency,
                    *amount,
                    provider_status,
                    provider_status_detail.as_deref(),
                    inbox_id,
                    reason_label,
                    now,
                )
                .await
            }
            OfficialPaymentVerdict::DefinitivelyFailed {
                external_reference,
                provider_status,
                provider_status_detail,
                ..
            }
            | OfficialPaymentVerdict::ClosedCheckout {
                external_reference,
                provider_status,
                provider_status_detail,
                ..
            } => {
                if !allow_cancel_unpaid {
                    return Ok(VerdictApplyOutcome::StillPendingNoChange);
                }
                let Ok(order_id) = Uuid::parse_str(external_reference.trim()) else {
                    return Ok(VerdictApplyOutcome::OrderNotFound);
                };
                self.apply_definitively_failed_in_tx(
                    order_id,
                    provider_status,
                    provider_status_detail.as_deref(),
                    reason_label,
                    now,
                )
                .await
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn apply_approved_in_tx(
        &self,
        order_id: Uuid,
        provider_payment_id: &str,
        external_reference: &str,
        received_collector_id: Option<&str>,
        currency: &str,
        amount: Decimal,
        provider_status: &str,
        provider_status_detail: Option<&str>,
        inbox_id: Option<Uuid>,
        reason_label: &str,
        now: DateTime<Utc>,
    ) -> Result<VerdictApplyOutcome, PaymentError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        // 1. Canonical lock order: stock_reservations -> orders -> inventories (prevents deadlocks with Onda 3!)
        // Checking payment_effects AFTER acquiring the reservation lock prevents concurrent inline webhook
        // and drain-worker calls from both passing the check and racing into a 23505 duplicate insert.
        let Some(res_row) = sqlx::query(
            "SELECT id, status::text AS res_status, version
             FROM stock_reservations
             WHERE order_id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?
        else {
            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::OrderNotFound);
        };

        // 2. Strict idempotency by (provider_code, provider_payment_id) under reservation lock
        let already_applied: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM payment_effects
             WHERE provider_code = $1 AND provider_payment_id = $2",
        )
        .bind(MERCADO_PAGO_PROVIDER_CODE)
        .bind(provider_payment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        if already_applied.is_some() {
            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::AlreadyProcessedIdempotent);
        }

        let reservation_id: Uuid = res_row
            .try_get("id")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let res_status: String = res_row
            .try_get("res_status")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let order_row = sqlx::query(
            "SELECT public_number, status::text AS order_status, currency, total_amount
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let public_number: String = order_row
            .try_get("public_number")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let order_status_str: String = order_row
            .try_get("order_status")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let order_status = OrderStatus::from_db_str(&order_status_str)
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let expected_currency: String = order_row
            .try_get("currency")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let expected_amount: Decimal = order_row
            .try_get("total_amount")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        // 3. Validate monetary integrity, currency, collector account (COM-06), and external_reference (COM-07)
        if let Err(mismatch_msg) = validate_approved_payment_integrity(
            order_id,
            &expected_currency,
            expected_amount,
            self.expected_collector_id.as_deref(),
            external_reference,
            received_collector_id,
            currency,
            amount,
        ) {
            record_payment_effect_in_tx(
                &mut tx,
                order_id,
                provider_payment_id,
                "MISMATCH_REJECTED",
                currency,
                amount,
                provider_status,
                provider_status_detail,
                inbox_id,
                now,
            )
            .await?;

            insert_order_incident_in_tx(
                &mut tx,
                order_id,
                "AMOUNT_OR_CURRENCY_MISMATCH",
                Some(provider_payment_id),
                &format!("Pagamento rejeitado por divergencia financeira: {mismatch_msg}"),
                json!({
                    "expected_amount": format!("{:.2}", expected_amount),
                    "received_amount": format!("{:.2}", amount),
                    "received_currency": currency,
                }),
                now,
            )
            .await?;

            insert_order_event_in_tx(
                &mut tx,
                order_id,
                "PAYMENT_MISMATCH_REJECTED",
                Some(order_status),
                Some(order_status),
                "WEBHOOK",
                &mismatch_msg,
                now,
            )
            .await?;

            record_payment_audit_in_tx(
                &mut tx,
                "PAYMENT_MISMATCH_REJECTED",
                order_id,
                json!({ "public_number": public_number, "reason": mismatch_msg }),
            )
            .await?;

            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::RecordedMismatchException);
        }

        // 4. Duplicate distinct approved payment on already-PAID order (COM-07)
        let existing_applied: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM payment_effects
             WHERE order_id = $1 AND effect_type = 'APPLIED_TO_ORDER'::payment_effect_type",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        if existing_applied.is_some()
            || matches!(
                order_status,
                OrderStatus::Paid
                    | OrderStatus::Preparing
                    | OrderStatus::Shipped
                    | OrderStatus::Delivered
            )
        {
            record_payment_effect_in_tx(
                &mut tx,
                order_id,
                provider_payment_id,
                "DUPLICATE_PAYMENT_EXCEPTION",
                currency,
                amount,
                provider_status,
                provider_status_detail,
                inbox_id,
                now,
            )
            .await?;

            insert_order_incident_in_tx(
                &mut tx,
                order_id,
                "DUPLICATE_PAYMENT_APPROVED",
                Some(provider_payment_id),
                "Segunda cobranca aprovada recebida para pedido ja pago; estorno autorizado necessario sem nova baixa de estoque.",
                json!({ "amount": format!("{:.2}", amount), "currency": currency }),
                now,
            )
            .await?;

            insert_order_event_in_tx(
                &mut tx,
                order_id,
                "DUPLICATE_PAYMENT_EXCEPTION",
                Some(order_status),
                Some(order_status),
                "WEBHOOK",
                "Segunda cobranca aprovada registrada como excecao financeira",
                now,
            )
            .await?;

            record_payment_audit_in_tx(
                &mut tx,
                "PAYMENT_DUPLICATE_EXCEPTION",
                order_id,
                json!({ "public_number": public_number }),
            )
            .await?;

            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::RecordedDuplicatePaymentException);
        }

        // 5. Late payment arriving AFTER reservation EXPIRED/CANCELLED or order CANCELLED (DOM-08 / COM-07)
        if order_status == OrderStatus::Cancelled
            || res_status == "EXPIRED"
            || res_status == "CANCELLED"
        {
            record_payment_effect_in_tx(
                &mut tx,
                order_id,
                provider_payment_id,
                "LATE_PAYMENT_EXCEPTION",
                currency,
                amount,
                provider_status,
                provider_status_detail,
                inbox_id,
                now,
            )
            .await?;

            insert_order_incident_in_tx(
                &mut tx,
                order_id,
                "LATE_PAYMENT_AFTER_EXPIRATION",
                Some(provider_payment_id),
                "Pagamento aprovado apos expiracao/cancelamento da reserva; estoque NAO rebaixado. Tratar estorno ou reprocessamento manual.",
                json!({
                    "reservation_status": res_status,
                    "amount": format!("{:.2}", amount),
                }),
                now,
            )
            .await?;

            insert_order_event_in_tx(
                &mut tx,
                order_id,
                "LATE_PAYMENT_EXCEPTION",
                Some(order_status),
                Some(order_status),
                "WEBHOOK",
                "Pagamento tardio apos expiracao registrado como excecao financeira",
                now,
            )
            .await?;

            record_payment_audit_in_tx(
                &mut tx,
                "PAYMENT_LATE_EXCEPTION",
                order_id,
                json!({ "public_number": public_number, "reservation_status": res_status }),
            )
            .await?;

            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::RecordedLatePaymentException);
        }

        // 6. Happy path: consume StockReservation (if still ACTIVE/RECONCILING) + transition Order -> PAID!
        if res_status == "ACTIVE" || res_status == "RECONCILING" {
            consume_reservation_in_tx(&mut tx, reservation_id, order_id, reason_label, now).await?;
        }

        sqlx::query(
            "UPDATE orders
             SET status = 'PAID'::order_status,
                 version = version + 1,
                 paid_at = $2,
                 updated_at = $2
             WHERE id = $1 AND status = 'PENDING_PAYMENT'::order_status",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        record_payment_effect_in_tx(
            &mut tx,
            order_id,
            provider_payment_id,
            "APPLIED_TO_ORDER",
            currency,
            amount,
            provider_status,
            provider_status_detail,
            inbox_id,
            now,
        )
        .await?;

        sqlx::query(
            "UPDATE payment_intents
             SET status = 'APPROVED'::payment_intent_status, updated_at = $2
             WHERE order_id = $1",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        sqlx::query(
            "UPDATE payment_attempts
             SET status = 'APPROVED'::payment_attempt_status,
                 provider_payment_id = $2,
                 provider_status = $3,
                 provider_status_detail = $4,
                 updated_at = $5
             WHERE id = (SELECT active_attempt_id FROM payment_intents WHERE order_id = $1)",
        )
        .bind(order_id)
        .bind(provider_payment_id)
        .bind(provider_status)
        .bind(provider_status_detail)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        insert_order_event_in_tx(
            &mut tx,
            order_id,
            "ORDER_PAID",
            Some(OrderStatus::PendingPayment),
            Some(OrderStatus::Paid),
            "WEBHOOK",
            reason_label,
            now,
        )
        .await?;

        record_payment_audit_in_tx(
            &mut tx,
            "ORDER_PAID_VERIFIED",
            order_id,
            json!({
                "public_number": public_number,
                "amount": format!("{:.2}", amount),
                "currency": currency,
            }),
        )
        .await?;

        tx.commit()
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok(VerdictApplyOutcome::AppliedOrderPaid)
    }

    pub async fn expire_before_payment_attempt(
        &self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<VerdictApplyOutcome, PaymentError> {
        self.apply_definitively_failed_in_tx(
            order_id,
            "no_local_attempt",
            None,
            "Prazo da reserva terminou antes de iniciar o pagamento",
            now,
        )
        .await
    }

    async fn apply_definitively_failed_in_tx(
        &self,
        order_id: Uuid,
        provider_status: &str,
        provider_status_detail: Option<&str>,
        reason_label: &str,
        now: DateTime<Utc>,
    ) -> Result<VerdictApplyOutcome, PaymentError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let Some(res_row) = sqlx::query(
            "SELECT id, status::text AS res_status
             FROM stock_reservations
             WHERE order_id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?
        else {
            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::OrderNotFound);
        };

        let reservation_id: Uuid = res_row
            .try_get("id")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let res_status: String = res_row
            .try_get("res_status")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let order_row = sqlx::query(
            "SELECT public_number, status::text AS order_status
             FROM orders
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let public_number: String = order_row
            .try_get("public_number")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let order_status_str: String = order_row
            .try_get("order_status")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let order_status = OrderStatus::from_db_str(&order_status_str)
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        if order_status != OrderStatus::PendingPayment {
            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::AlreadyProcessedIdempotent);
        }

        if res_status == "RECONCILING" {
            release_reservation_expired_in_tx(&mut tx, reservation_id, order_id, reason_label, now)
                .await?;
        } else if res_status != "EXPIRED" && res_status != "CANCELLED" {
            // Never release ACTIVE reservations prematurely unless reconciled after expiry!
            tx.commit()
                .await
                .map_err(|e| PaymentError::Internal(e.to_string()))?;
            return Ok(VerdictApplyOutcome::StillPendingNoChange);
        }

        let cancel_note = format!(
            "Pedido cancelado apos conciliacao oficial ({provider_status}{})",
            provider_status_detail
                .map(|d| format!(": {d}"))
                .unwrap_or_default()
        );

        sqlx::query(
            "UPDATE orders
             SET status = 'CANCELLED'::order_status,
                 version = version + 1,
                 cancelled_at = $2,
                 cancellation_reason = $3,
                 updated_at = $2
             WHERE id = $1 AND status = 'PENDING_PAYMENT'::order_status",
        )
        .bind(order_id)
        .bind(now)
        .bind(&cancel_note)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        sqlx::query(
            "UPDATE payment_intents
             SET status = 'CANCELLED'::payment_intent_status, updated_at = $2
             WHERE order_id = $1 AND status <> 'APPROVED'::payment_intent_status",
        )
        .bind(order_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        insert_order_event_in_tx(
            &mut tx,
            order_id,
            "ORDER_CANCELLED",
            Some(OrderStatus::PendingPayment),
            Some(OrderStatus::Cancelled),
            "SYSTEM",
            &cancel_note,
            now,
        )
        .await?;

        record_payment_audit_in_tx(
            &mut tx,
            "ORDER_CANCELLED_UNPAID",
            order_id,
            json!({ "public_number": public_number, "provider_status": provider_status }),
        )
        .await?;

        tx.commit()
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        Ok(VerdictApplyOutcome::AppliedOrderCancelledAndReleased)
    }
}

/// Consumes an already-locked ACTIVE/RECONCILING StockReservation inside the caller's ACID tx,
/// locking inventories in global ascending product_id order and preserving LOG-06 deficit invariants.
async fn consume_reservation_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    reservation_id: Uuid,
    order_id: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), PaymentError> {
    let items = sqlx::query(
        "SELECT product_id, quantity, deficit_qty
         FROM reservation_items
         WHERE reservation_id = $1
         ORDER BY product_id ASC",
    )
    .bind(reservation_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(e.to_string()))?;

    for item in items {
        let product_id: Uuid = item
            .try_get("product_id")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let quantity: i32 = item
            .try_get("quantity")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let deficit_qty: i32 = item
            .try_get("deficit_qty")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let inv_row = sqlx::query(
            "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
             FROM inventories
             WHERE product_id = $1
             FOR UPDATE",
        )
        .bind(product_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let before = InventoryBalances::new(
            inv_row
                .try_get("physical_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("reserved_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("sold_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("reserved_deficit_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("sold_deficit_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
        )
        .map_err(map_inv_err)?;

        let after = before
            .apply_sale(quantity, deficit_qty)
            .map_err(map_inv_err)?;

        sqlx::query(
            "UPDATE inventories
             SET reserved_qty = $2,
                 sold_qty = $3,
                 reserved_deficit_qty = $4,
                 sold_deficit_qty = $5,
                 updated_at = $6
             WHERE product_id = $1",
        )
        .bind(product_id)
        .bind(after.reserved)
        .bind(after.sold)
        .bind(after.reserved_deficit)
        .bind(after.sold_deficit)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        if deficit_qty > 0 {
            sqlx::query(
                "UPDATE stock_incidents
                 SET incident_type = 'COMMITTED_SOLD_DEFICIT'::stock_incident_type,
                     updated_at = $2
                 WHERE reservation_id = $1
                   AND product_id = $3
                   AND incident_type = 'COMMITTED_RESERVED_DEFICIT'::stock_incident_type
                   AND status = 'OPEN'::stock_incident_status",
            )
            .bind(reservation_id)
            .bind(now)
            .bind(product_id)
            .execute(&mut **tx)
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        }

        insert_movement_in_tx(
            tx,
            product_id,
            MovementType::Sale,
            quantity,
            before,
            after,
            "SYSTEM",
            None,
            reason,
            Some(reservation_id),
            Some(order_id),
        )
        .await
        .map_err(map_inv_err)?;
    }

    sqlx::query(
        "UPDATE stock_reservations
         SET status = 'CONSUMED'::reservation_status,
             version = version + 1,
             finalized_at = $2,
             updated_at = $2
         WHERE id = $1",
    )
    .bind(reservation_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(e.to_string()))?;

    Ok(())
}

/// Releases an already-locked RECONCILING StockReservation to EXPIRED inside the caller's ACID tx,
/// clearing any reserved_deficit without inventing fictitious available stock (LOG-06).
async fn release_reservation_expired_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    reservation_id: Uuid,
    order_id: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), PaymentError> {
    let items = sqlx::query(
        "SELECT product_id, quantity, deficit_qty
         FROM reservation_items
         WHERE reservation_id = $1
         ORDER BY product_id ASC",
    )
    .bind(reservation_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(e.to_string()))?;

    for item in items {
        let product_id: Uuid = item
            .try_get("product_id")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let quantity: i32 = item
            .try_get("quantity")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        let deficit_qty: i32 = item
            .try_get("deficit_qty")
            .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let inv_row = sqlx::query(
            "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
             FROM inventories
             WHERE product_id = $1
             FOR UPDATE",
        )
        .bind(product_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        let before = InventoryBalances::new(
            inv_row
                .try_get("physical_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("reserved_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("sold_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("reserved_deficit_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
            inv_row
                .try_get("sold_deficit_qty")
                .map_err(|e| PaymentError::Internal(e.to_string()))?,
        )
        .map_err(map_inv_err)?;

        let after = before
            .apply_release(quantity, deficit_qty)
            .map_err(map_inv_err)?;

        sqlx::query(
            "UPDATE inventories
             SET reserved_qty = $2,
                 reserved_deficit_qty = $3,
                 updated_at = $4
             WHERE product_id = $1",
        )
        .bind(product_id)
        .bind(after.reserved)
        .bind(after.reserved_deficit)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

        if deficit_qty > 0 {
            sqlx::query(
                "UPDATE stock_incidents
                 SET status = 'RESOLVED'::stock_incident_status,
                     remaining_qty = 0,
                     blocking = FALSE,
                     resolution_note = 'Reserva expirada sem pagamento; deficit de reserva encerrado sem criar estoque ficticio',
                     resolved_at = $2,
                     updated_at = $2
                 WHERE reservation_id = $1
                   AND product_id = $3
                   AND incident_type = 'COMMITTED_RESERVED_DEFICIT'::stock_incident_type
                   AND status = 'OPEN'::stock_incident_status",
            )
            .bind(reservation_id)
            .bind(now)
            .bind(product_id)
            .execute(&mut **tx)
            .await
            .map_err(|e| PaymentError::Internal(e.to_string()))?;
        }

        insert_movement_in_tx(
            tx,
            product_id,
            MovementType::Release,
            quantity,
            before,
            after,
            "SYSTEM",
            None,
            reason,
            Some(reservation_id),
            Some(order_id),
        )
        .await
        .map_err(map_inv_err)?;
    }

    sqlx::query(
        "UPDATE stock_reservations
         SET status = 'EXPIRED'::reservation_status,
             version = version + 1,
             finalized_at = $2,
             updated_at = $2
         WHERE id = $1",
    )
    .bind(reservation_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(e.to_string()))?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn record_payment_effect_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
    provider_payment_id: &str,
    effect_type: &str,
    currency: &str,
    amount: Decimal,
    provider_status: &str,
    provider_status_detail: Option<&str>,
    inbox_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<(), PaymentError> {
    sqlx::query(
        "INSERT INTO payment_effects (
            id, order_id, provider_code, provider_payment_id, effect_type,
            currency, amount, provider_status, provider_status_detail, inbox_id, created_at
         ) VALUES (
            $1, $2, $3, $4, $5::payment_effect_type,
            $6, $7, $8, $9, $10, $11
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(MERCADO_PAGO_PROVIDER_CODE)
    .bind(provider_payment_id)
    .bind(effect_type)
    .bind(currency)
    .bind(amount)
    .bind(provider_status)
    .bind(provider_status_detail)
    .bind(inbox_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(format!("failed to insert payment_effect: {e}")))?;
    Ok(())
}

async fn insert_order_incident_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
    incident_type: &str,
    provider_payment_id: Option<&str>,
    summary: &str,
    metadata: Value,
    now: DateTime<Utc>,
) -> Result<(), PaymentError> {
    sqlx::query(
        "INSERT INTO order_incidents (
            id, order_id, incident_type, status, blocking,
            provider_payment_id, summary, metadata, created_at
         ) VALUES (
            $1, $2, $3, 'OPEN', TRUE, $4, $5, $6, $7
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(incident_type)
    .bind(provider_payment_id)
    .bind(summary)
    .bind(metadata)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(format!("failed to insert order_incident: {e}")))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_order_event_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
    event_type: &str,
    from_status: Option<OrderStatus>,
    to_status: Option<OrderStatus>,
    actor_type: &str,
    note: &str,
    now: DateTime<Utc>,
) -> Result<(), PaymentError> {
    sqlx::query(
        "INSERT INTO order_events (
            id, order_id, event_type, from_status, to_status,
            actor_type, note, metadata, created_at
         ) VALUES (
            $1, $2, $3, $4::order_status, $5::order_status,
            $6, $7, '{}'::jsonb, $8
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(event_type)
    .bind(from_status.map(OrderStatus::as_db_str))
    .bind(to_status.map(OrderStatus::as_db_str))
    .bind(actor_type)
    .bind(note)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|e| PaymentError::Internal(format!("failed to insert order_event: {e}")))?;
    Ok(())
}

async fn record_payment_audit_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    operation: &str,
    order_id: Uuid,
    metadata: Value,
) -> Result<(), PaymentError> {
    let entry = AuditEntry::new(AuditActor::System, operation, "order", order_id.to_string())
        .and_then(|e| e.with_metadata(metadata))
        .map_err(|e| PaymentError::Internal(e.to_string()))?;

    PgBusinessAuditWriter::record_in_tx(tx, &entry)
        .await
        .map_err(|e| PaymentError::Internal(e.to_string()))?;
    Ok(())
}

fn map_inv_err(err: InventoryError) -> PaymentError {
    PaymentError::Internal(format!("inventory balance update failed: {err}"))
}

/// Ensures at least 5 minutes of session validity remains before reusing an existing checkout URL.
pub fn can_reuse_checkout_url(expires_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    expires_at
        .map(|exp| exp > now + Duration::minutes(2))
        .unwrap_or(false)
}
