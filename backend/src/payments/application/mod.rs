pub mod ports;
pub mod refund_service;

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::checkout::{
    application::confirm_checkout::{CheckoutPaymentSessionInfo, CheckoutPaymentStarter},
    domain::CheckoutError,
};
use crate::inventory::application::reservation_worker::{
    ReconciliationOutcome, ReservationPaymentReconciler,
};
use crate::orders::domain::OrderStatus;
use crate::payments::{
    adapters::outbound::pg_payment_repository::{
        PgPaymentRepository, VerdictApplyOutcome, can_reuse_checkout_url,
    },
    application::ports::{CreateCheckoutSessionRequest, SharedPaymentProvider},
    domain::{
        MERCADO_PAGO_PROVIDER_CODE, OfficialPaymentVerdict, PaymentError,
        verify_mercadopago_signature,
    },
};

#[derive(Clone)]
pub struct PaymentService {
    repository: PgPaymentRepository,
    provider: SharedPaymentProvider,
    public_base_url: String,
    notification_url: Option<String>,
    webhook_secret: Option<String>,
}

impl PaymentService {
    pub fn new(
        repository: PgPaymentRepository,
        provider: SharedPaymentProvider,
        public_base_url: impl Into<String>,
        notification_url: Option<String>,
        webhook_secret: Option<String>,
    ) -> Self {
        Self {
            repository,
            provider,
            public_base_url: public_base_url.into(),
            notification_url,
            webhook_secret,
        }
    }

    pub fn provider(&self) -> SharedPaymentProvider {
        self.provider.clone()
    }

    pub fn repository(&self) -> PgPaymentRepository {
        self.repository.clone()
    }

    /// Creates or retrieves an active Mercado Pago Checkout Pro session strictly OUTSIDE DB locks.
    /// Reconciles by `external_reference` before creating a new attempt after an ambiguous failure (COM-06 / COM-08).
    pub async fn ensure_checkout_session_for_order(
        &self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<CheckoutPaymentSessionInfo, PaymentError> {
        let ctx = self
            .repository
            .load_order_payment_context(order_id)
            .await?
            .ok_or_else(|| PaymentError::NotFound(format!("order {order_id} not found")))?;

        if ctx.order_status == OrderStatus::Paid {
            return Ok(self.approved_session());
        }

        if ctx.order_status != OrderStatus::PendingPayment
            || ctx.reservation_status != "ACTIVE"
            || ctx.reservation_expires_at <= now
        {
            return Err(PaymentError::Conflict(
                "Pedido nao esta elegivel para iniciar ou retomar pagamento.".into(),
            ));
        }

        // Reuse existing valid checkout_url if still active
        if let Some(existing_url) = ctx.active_attempt_checkout_url.clone()
            && can_reuse_checkout_url(ctx.active_attempt_expires_at, now)
        {
            return Ok(CheckoutPaymentSessionInfo {
                intent_status: "READY".to_string(),
                provider_code: MERCADO_PAGO_PROVIDER_CODE.to_string(),
                provider_mode: ctx.provider_mode.as_str().to_string(),
                checkout_url: Some(existing_url),
                expires_at: ctx.active_attempt_expires_at,
                retry_available: true,
                message: None,
            });
        }

        if ctx.next_attempt_number > 1 || ctx.intent_status == "FAILED_INIT" {
            let verdict = self
                .provider
                .query_by_external_reference(ctx.order_id, ctx.order_created_at, now)
                .await?;
            if matches!(&verdict, OfficialPaymentVerdict::Approved { external_reference, .. }
                if external_reference == &order_id.to_string())
            {
                self.repository
                    .apply_official_verdict(
                        &verdict,
                        None,
                        false,
                        "Conciliação da tentativa anterior de pagamento",
                        now,
                    )
                    .await?;
                if self.repository.is_order_paid(order_id).await? {
                    return Ok(self.approved_session());
                }
            }
            // A search result alone does not establish that the previous session cannot be used.
            return Err(PaymentError::Conflict(
                "Pagamento em conciliação. Aguarde a confirmação antes de tentar novamente.".into(),
            ));
        }

        let attempt_key = format!("ibaretama:{}:att:{}", ctx.order_id, ctx.next_attempt_number);
        let req = CreateCheckoutSessionRequest {
            order_id: ctx.order_id,
            public_number: ctx.public_number.clone(),
            idempotency_key: attempt_key.clone(),
            payer_email: ctx.payer_email.clone(),
            items: ctx.items.clone(),
            shipping_amount: ctx.shipping_amount,
            total_amount: ctx.total_amount,
            expires_at: ctx.reservation_expires_at,
            return_base_url: self.public_base_url.clone(),
            notification_url: self.notification_url.clone(),
        };

        if !self
            .repository
            .claim_initial_attempt(&ctx, &attempt_key, now)
            .await?
        {
            return Err(PaymentError::Conflict(
                "O pagamento já está em preparação ou o prazo da reserva terminou.".into(),
            ));
        }

        match self.provider.create_checkout_session(&req).await {
            Ok(session) => {
                self.repository
                    .record_created_attempt(ctx.payment_intent_id, &attempt_key, &session, now)
                    .await?;
                if self.repository.is_order_paid(order_id).await? {
                    return Ok(self.approved_session());
                }
                Ok(CheckoutPaymentSessionInfo {
                    intent_status: "READY".to_string(),
                    provider_code: session.provider_code,
                    provider_mode: session.provider_mode.as_str().to_string(),
                    checkout_url: Some(session.checkout_url),
                    expires_at: Some(session.expires_at),
                    retry_available: true,
                    message: None,
                })
            }
            Err(err) => {
                self.repository
                    .record_failed_init(ctx.payment_intent_id, &attempt_key, &err.to_string(), now)
                    .await?;
                Err(err)
            }
        }
    }

    fn approved_session(&self) -> CheckoutPaymentSessionInfo {
        CheckoutPaymentSessionInfo {
            intent_status: "APPROVED".to_string(),
            provider_code: MERCADO_PAGO_PROVIDER_CODE.to_string(),
            provider_mode: self.provider.mode().as_str().to_string(),
            checkout_url: None,
            expires_at: None,
            retry_available: false,
            message: Some("Pagamento ja confirmado para este pedido.".to_string()),
        }
    }

    /// Authenticated customer retry endpoint (`POST /api/v1/me/orders/{order_id}/retry-payment`).
    pub async fn retry_payment_for_customer(
        &self,
        customer_id: Uuid,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<CheckoutPaymentSessionInfo, PaymentError> {
        let ctx = self
            .repository
            .load_order_payment_context(order_id)
            .await?
            .ok_or_else(|| PaymentError::NotFound(format!("order {order_id} not found")))?;

        if ctx.customer_id != customer_id {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        self.ensure_checkout_session_for_order(order_id, now).await
    }

    /// COM-07: Verifies official Mercado Pago HMAC-SHA256 signature, persists event durably in
    /// `payment_inbox` BEFORE returning Ok (200 OK), then runs best-effort out-of-lock processing.
    #[allow(clippy::too_many_arguments)]
    pub async fn receive_mercadopago_webhook(
        &self,
        x_signature: Option<&str>,
        x_request_id: Option<&str>,
        query_data_id: Option<&str>,
        event_type: &str,
        body_data_id: Option<&str>,
        payload: &Value,
        now: DateTime<Utc>,
    ) -> Result<(Uuid, bool), PaymentError> {
        let secret = self.webhook_secret.as_deref().ok_or_else(|| {
            PaymentError::Unauthorized("Mercado Pago webhook secret is not configured".into())
        })?;

        let sig = x_signature.ok_or_else(|| {
            PaymentError::Unauthorized("missing x-signature header on Mercado Pago webhook".into())
        })?;

        let effective_data_id = query_data_id
            .or(body_data_id)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        verify_mercadopago_signature(sig, x_request_id, effective_data_id, secret)?;

        let resource_id = effective_data_id.ok_or_else(|| {
            PaymentError::InvalidInput("webhook missing data.id resource identifier".into())
        })?;

        let dedup_key = match x_request_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(req_id) => format!("mp:{event_type}:{resource_id}:{req_id}"),
            None => format!("mp:{event_type}:{resource_id}"),
        };

        // 1. Persist durably BEFORE returning 200 OK!
        let (inbox_id, is_new) = self
            .repository
            .persist_verified_webhook_inbox(
                &dedup_key,
                x_request_id,
                event_type,
                resource_id,
                payload,
                now,
            )
            .await?;

        // 2. Best-effort immediate out-of-lock processing (failures stay safely in payment_inbox for worker retry!)
        if is_new {
            let _ = self
                .process_single_inbox_item(inbox_id, event_type, resource_id, now)
                .await;
        }

        Ok((inbox_id, is_new))
    }

    pub async fn process_single_inbox_item(
        &self,
        inbox_id: Uuid,
        event_type: &str,
        resource_id: &str,
        now: DateTime<Utc>,
    ) -> Result<VerdictApplyOutcome, PaymentError> {
        match self
            .provider
            .query_by_resource(event_type, resource_id)
            .await
        {
            Ok(OfficialPaymentVerdict::Uncertain { reason }) => {
                self.repository
                    .mark_inbox_failed_retry(inbox_id, &reason, now)
                    .await?;
                Ok(VerdictApplyOutcome::StillPendingNoChange)
            }
            Ok(verdict) => {
                let outcome = self
                    .repository
                    .apply_official_verdict(
                        &verdict,
                        Some(inbox_id),
                        false,
                        "Pagamento verificado oficialmente via webhook Mercado Pago",
                        now,
                    )
                    .await?;
                self.repository.mark_inbox_processed(inbox_id, now).await?;
                Ok(outcome)
            }
            Err(err) => {
                self.repository
                    .mark_inbox_failed_retry(inbox_id, &err.to_string(), now)
                    .await?;
                Err(err)
            }
        }
    }

    /// Drains pending/failed durable `payment_inbox` events (called by the 60s Tokio worker & tests).
    pub async fn drain_pending_inbox(
        &self,
        now: DateTime<Utc>,
        batch_size: i64,
    ) -> Result<usize, PaymentError> {
        let due = self
            .repository
            .list_due_inbox_items(now, batch_size)
            .await?;
        let mut processed = 0usize;
        for row in due {
            if self
                .process_single_inbox_item(row.id, &row.event_type, &row.provider_resource_id, now)
                .await
                .is_ok()
            {
                processed += 1;
            }
        }
        Ok(processed)
    }
}

impl CheckoutPaymentStarter for PaymentService {
    fn provider_mode(&self) -> &'static str {
        self.provider.mode().as_str()
    }

    async fn ensure_checkout_session(
        &self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<CheckoutPaymentSessionInfo, CheckoutError> {
        self.ensure_checkout_session_for_order(order_id, now)
            .await
            .map_err(|err| match err {
                PaymentError::InvalidInput(m) => CheckoutError::InvalidInput(m),
                PaymentError::NotFound(m) => CheckoutError::NotFound(m),
                PaymentError::Conflict(m) => CheckoutError::Conflict(m),
                other => CheckoutError::Internal(other.to_string()),
            })
    }
}

/// Real Onda 4C payment reconciler replacing `FailClosedUnconfiguredReconciler` in `main.rs` (DOM-08 / COM-08).
/// Strictly runs HTTP queries outside DB locks, also drains pending `payment_inbox` items, and
/// synchronizes `orders.status` (`PAID` / `CANCELLED`) atomically with `StockReservation`!
#[derive(Clone)]
pub struct PaymentReservationReconciler {
    payment_service: PaymentService,
}

impl PaymentReservationReconciler {
    pub fn new(payment_service: PaymentService) -> Self {
        Self { payment_service }
    }
}

impl ReservationPaymentReconciler for PaymentReservationReconciler {
    async fn check_payment_status(
        &self,
        _reservation_id: Uuid,
        order_id: Uuid,
    ) -> ReconciliationOutcome {
        let now = Utc::now();

        let Ok(Some(ctx)) = self
            .payment_service
            .repository
            .load_order_payment_context(order_id)
            .await
        else {
            return ReconciliationOutcome::UncertainOrPending {
                reason: format!("order {order_id} payment context unavailable"),
                retry_after_seconds: None,
            };
        };

        if ctx.order_status == OrderStatus::Paid {
            return ReconciliationOutcome::PaymentApproved {
                reason: "Pedido ja pago via webhook oficial".into(),
            };
        }

        if ctx.next_attempt_number == 1 && ctx.intent_status == "PENDING_INIT" {
            return match self
                .payment_service
                .repository
                .expire_before_payment_attempt(order_id, now)
                .await
            {
                Ok(VerdictApplyOutcome::AppliedOrderCancelledAndReleased) => {
                    ReconciliationOutcome::ConfirmedNoPaymentPossible {
                        reason: "Reserva vencida antes de qualquer tentativa de pagamento".into(),
                    }
                }
                _ => ReconciliationOutcome::UncertainOrPending {
                    reason: "Não foi possível expirar o pedido sem tentativa de pagamento".into(),
                    retry_after_seconds: None,
                },
            };
        }

        // A terminal status must identify the original session, not an unrelated payment.
        let known_order = (ctx.next_attempt_number == 2
            && ctx.provider_mode == crate::payments::domain::MercadoPagoMode::Orders)
            .then_some(ctx.active_attempt_provider_reference.as_deref())
            .flatten();
        let verdict = match known_order {
            Some(reference) => {
                self.payment_service
                    .provider
                    .query_by_resource("order", reference)
                    .await
            }
            None => {
                self.payment_service
                    .provider
                    .query_by_external_reference(ctx.order_id, ctx.order_created_at, now)
                    .await
            }
        };
        match verdict {
            Ok(
                ref verdict @ OfficialPaymentVerdict::Approved {
                    ref external_reference,
                    ..
                },
            ) if external_reference == &order_id.to_string() => {
                match self
                    .payment_service
                    .repository
                    .apply_official_verdict(
                        verdict,
                        None,
                        false,
                        "Pagamento aprovado recuperado na conciliacao periodica (COM-08)",
                        now,
                    )
                    .await
                {
                    Ok(VerdictApplyOutcome::AppliedOrderPaid) => {
                        ReconciliationOutcome::PaymentApproved {
                            reason: "Pagamento aprovado na conciliacao oficial Mercado Pago".into(),
                        }
                    }
                    Ok(VerdictApplyOutcome::RecordedMismatchException) => {
                        ReconciliationOutcome::UncertainOrPending {
                            reason: "Pagamento aprovado com divergencia de valor/moeda; incidente bloqueante aberto".into(),
                            retry_after_seconds: Some(300),
                        }
                    }
                    Ok(_) => ReconciliationOutcome::UncertainOrPending {
                        reason: "Efeito financeiro de excecao registrado; preservando auditoria"
                            .into(),
                        retry_after_seconds: None,
                    },
                    Err(err) => ReconciliationOutcome::UncertainOrPending {
                        reason: format!("falha ao aplicar aprovacao na conciliacao: {err}"),
                        retry_after_seconds: None,
                    },
                }
            }
            Ok(
                ref verdict @ OfficialPaymentVerdict::DefinitivelyFailed {
                    provider_payment_id: Some(ref provider_id),
                    ref external_reference,
                    ref provider_status,
                    ..
                },
            ) if known_order == Some(provider_id.as_str())
                && external_reference == &order_id.to_string()
                && matches!(
                    provider_status.as_str(),
                    "canceled" | "cancelled" | "expired"
                ) =>
            {
                match self
                    .payment_service
                    .repository
                    .apply_official_verdict(
                        verdict,
                        None,
                        true,
                        "Conciliacao oficial confirmou ausencia de pagamento possivel (COM-08)",
                        now,
                    )
                    .await
                {
                    Ok(VerdictApplyOutcome::AppliedOrderCancelledAndReleased) => {
                        ReconciliationOutcome::ConfirmedNoPaymentPossible {
                            reason: "Conciliacao oficial confirmou pedido sem pagamento possivel"
                                .into(),
                        }
                    }
                    Ok(_) => ReconciliationOutcome::UncertainOrPending {
                        reason: "Reserva ainda nao liberavel com seguranca".into(),
                        retry_after_seconds: None,
                    },
                    Err(err) => ReconciliationOutcome::UncertainOrPending {
                        reason: format!("falha ao cancelar pedido na conciliacao: {err}"),
                        retry_after_seconds: None,
                    },
                }
            }
            Ok(OfficialPaymentVerdict::Approved { .. }) => {
                ReconciliationOutcome::UncertainOrPending {
                    reason: "A confirmação veio com referência de outro pedido".into(),
                    retry_after_seconds: None,
                }
            }
            Ok(OfficialPaymentVerdict::DefinitivelyFailed { .. }) => {
                ReconciliationOutcome::UncertainOrPending {
                    reason:
                        "A resposta não comprova o encerramento de todas as tentativas de pagamento"
                            .into(),
                    retry_after_seconds: None,
                }
            }
            Ok(OfficialPaymentVerdict::Pending {
                provider_status, ..
            }) => ReconciliationOutcome::UncertainOrPending {
                reason: format!("Pagamento ainda pendente no provedor ({provider_status})"),
                retry_after_seconds: None,
            },
            Ok(OfficialPaymentVerdict::Uncertain { reason }) => {
                ReconciliationOutcome::UncertainOrPending {
                    reason,
                    retry_after_seconds: None,
                }
            }
            Err(err) => ReconciliationOutcome::UncertainOrPending {
                reason: format!("Erro temporario ao consultar provedor na conciliacao: {err}"),
                retry_after_seconds: None,
            },
        }
    }
}
