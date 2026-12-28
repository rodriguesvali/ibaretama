use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::orders::domain::OrderStatus;
use crate::payments::{
    adapters::outbound::{
        pg_payment_repository::{PgPaymentRepository, VerdictApplyOutcome},
        pg_refund_repository::{
            CancelOrderOutcome, CancelOrderPreDispatchInput, CancelStockDestinationInput,
            OrderPostSaleSummary, PgRefundRepository, RecordReturnInspectionInput,
            RecordReturnInspectionOutcome,
        },
    },
    application::ports::{
        CreateProviderRefundRequest, ProviderRefundVerdict, SharedPaymentProvider,
    },
    domain::{
        OfficialPaymentVerdict, PaymentError,
        refund::{PaymentDisputeRecord, RefundRequestRecord, ReturnInspectionDisposition},
    },
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CustomerCancelRequestOutcome {
    pub order_id: Uuid,
    pub order_status: OrderStatus,
    pub immediate_cancellation: bool,
    pub incident_id: Option<Uuid>,
    pub message: String,
}

#[derive(Clone)]
pub struct RefundService {
    refund_repo: PgRefundRepository,
    payment_repo: PgPaymentRepository,
    provider: SharedPaymentProvider,
}

impl RefundService {
    pub fn new(
        refund_repo: PgRefundRepository,
        payment_repo: PgPaymentRepository,
        provider: SharedPaymentProvider,
    ) -> Self {
        Self {
            refund_repo,
            payment_repo,
            provider,
        }
    }

    /// COM-09: Customer-initiated cancellation or post-dispatch return request.
    /// - If PENDING_PAYMENT: reconciles with Mercado Pago outside DB locks first!
    ///   - Approved -> applies payment (order becomes PAID, returns message without releasing stock!)
    ///   - No attempt yet -> safely expires & releases reservation
    ///   - ClosedCheckout (matching known session) -> safely cancels & releases reservation
    ///   - DefinitivelyFailed/Pending/Uncertain -> opens blocking CANCELLATION_REQUESTED incident without releasing stock!
    /// - If PAID/PREPARING: opens blocking CANCELLATION_REQUESTED incident to halt dispatch until staff resolves.
    /// - If SHIPPED/DELIVERED: opens POST_DISPATCH_RETURN incident for reverse logistics & inspection.
    pub async fn customer_request_cancellation(
        &self,
        customer_id: Uuid,
        order_id: Uuid,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<CustomerCancelRequestOutcome, PaymentError> {
        let clean_reason = reason.trim();
        if clean_reason.is_empty() {
            return Err(PaymentError::InvalidInput(
                "Motivo da solicitacao e obrigatorio.".into(),
            ));
        }

        let Some((status, owner_id, created_at)) = self
            .refund_repo
            .load_order_status_and_owner(order_id)
            .await?
        else {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        };
        if owner_id != customer_id {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        if status == OrderStatus::PendingPayment {
            // Reconcile with provider strictly outside DB locks before ever releasing a reservation (COM-08 / COM-09)
            let maybe_ctx = self
                .payment_repo
                .load_order_payment_context(order_id)
                .await?;
            if let Some(ctx) = &maybe_ctx
                && ctx.next_attempt_number == 1
                && ctx.intent_status == "PENDING_INIT"
                && self
                    .payment_repo
                    .expire_before_payment_attempt(order_id, now)
                    .await?
                    == VerdictApplyOutcome::AppliedOrderCancelledAndReleased
            {
                return Ok(CustomerCancelRequestOutcome {
                    order_id,
                    order_status: OrderStatus::Cancelled,
                    immediate_cancellation: true,
                    incident_id: None,
                    message: "Pedido cancelado e reserva liberada antes da abertura de tentativa de pagamento."
                        .to_string(),
                });
            }

            let known_order = maybe_ctx.as_ref().and_then(|ctx| {
                (ctx.next_attempt_number == 2
                    && ctx.provider_mode == crate::payments::domain::MercadoPagoMode::Orders)
                    .then_some(ctx.active_attempt_provider_reference.as_deref())
                    .flatten()
            });
            let verdict_res = match known_order {
                Some(reference) => {
                    let queried = self.provider.query_by_resource("order", reference).await;
                    match queried {
                        Ok(OfficialPaymentVerdict::Pending {
                            ref provider_status,
                            ..
                        }) if provider_status == "created" => {
                            let cancel_key = format!("ibaretama:cancel:{order_id}:{reference}");
                            match self
                                .provider
                                .cancel_checkout_session(reference, &cancel_key)
                                .await
                            {
                                Ok(closed @ OfficialPaymentVerdict::ClosedCheckout { .. }) => {
                                    Ok(closed)
                                }
                                _ => queried,
                            }
                        }
                        other => other,
                    }
                }
                None => {
                    self.provider
                        .query_by_external_reference(order_id, created_at, now)
                        .await
                }
            };

            if let Ok(verdict) = verdict_res {
                match verdict {
                    OfficialPaymentVerdict::Approved { .. } => {
                        let _ = self
                            .payment_repo
                            .apply_official_verdict(
                                &verdict,
                                None,
                                false,
                                "Pagamento aprovado detectado durante solicitacao de cancelamento do cliente",
                                now,
                            )
                            .await?;
                        // Now order is PAID -> record blocking cancellation request incident!
                        let (new_status, incident_id) = self
                            .refund_repo
                            .record_customer_cancel_request(
                                order_id,
                                customer_id,
                                clean_reason,
                                now,
                            )
                            .await?;
                        return Ok(CustomerCancelRequestOutcome {
                            order_id,
                            order_status: new_status,
                            immediate_cancellation: false,
                            incident_id: Some(incident_id),
                            message: "Pagamento ja havia sido aprovado no provedor. Expedicao bloqueada e solicitacao registrada para estorno."
                                .to_string(),
                        });
                    }
                    OfficialPaymentVerdict::ClosedCheckout {
                        ref provider_order_id,
                        ref external_reference,
                        ..
                    } if known_order == Some(provider_order_id.as_str())
                        && external_reference == &order_id.to_string() =>
                    {
                        let outcome = self
                            .payment_repo
                            .apply_official_verdict(
                                &verdict,
                                None,
                                true,
                                &format!("Cancelamento solicitado pelo cliente apos encerramento oficial da sessao: {clean_reason}"),
                                now,
                            )
                            .await?;
                        if outcome == VerdictApplyOutcome::AppliedOrderCancelledAndReleased {
                            return Ok(CustomerCancelRequestOutcome {
                                order_id,
                                order_status: OrderStatus::Cancelled,
                                immediate_cancellation: true,
                                incident_id: None,
                                message: "Pedido cancelado e reserva liberada apos confirmacao de encerramento da sessao de pagamento."
                                    .to_string(),
                            });
                        }
                    }
                    OfficialPaymentVerdict::DefinitivelyFailed { .. }
                    | OfficialPaymentVerdict::ClosedCheckout { .. }
                    | OfficialPaymentVerdict::Pending { .. }
                    | OfficialPaymentVerdict::Uncertain { .. } => {
                        // A rejected attempt alone does NOT prove the Checkout Pro session is closed (COM-08).
                        // Fall through to open blocking CANCELLATION_REQUESTED incident WITHOUT releasing reservation!
                    }
                }
            }
        }

        let (current_status, incident_id) = self
            .refund_repo
            .record_customer_cancel_request(order_id, customer_id, clean_reason, now)
            .await?;

        let msg = match current_status {
            OrderStatus::PendingPayment => {
                "Solicitacao registrada. Aguardando conciliacao segura do pagamento antes de liberar a reserva."
            }
            OrderStatus::Paid | OrderStatus::Preparing => {
                "Solicitacao de cancelamento registrada e expedicao bloqueada ate a resolucao pela equipe."
            }
            OrderStatus::Shipped | OrderStatus::Delivered => {
                "Solicitacao de devolucao pos-envio registrada. A equipe orientara a logistica reversa e inspecao."
            }
            OrderStatus::Cancelled => "Pedido ja cancelado.",
        };

        Ok(CustomerCancelRequestOutcome {
            order_id,
            order_status: current_status,
            immediate_cancellation: false,
            incident_id: Some(incident_id),
            message: msg.to_string(),
        })
    }

    /// COM-05 / COM-09: Staff (MANAGER/ADMIN) pre-dispatch cancellation.
    /// - PENDING_PAYMENT: reconciles with Mercado Pago outside locks first; rejects if provider confirms Approved!
    /// - PAID / PREPARING: atomic local cancellation + stock destination + optional RefundRequest (REQUESTED).
    #[allow(clippy::too_many_arguments)]
    pub async fn staff_cancel_order_pre_dispatch(
        &self,
        order_id: Uuid,
        actor_id: Uuid,
        reason: &str,
        open_refund_request: bool,
        stock_destinations: Vec<CancelStockDestinationInput>,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<CancelOrderOutcome, PaymentError> {
        let Some((status, _, created_at)) = self
            .refund_repo
            .load_order_status_and_owner(order_id)
            .await?
        else {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        };

        if status == OrderStatus::PendingPayment {
            let maybe_ctx = self
                .payment_repo
                .load_order_payment_context(order_id)
                .await?;
            if let Some(ctx) = &maybe_ctx
                && ctx.next_attempt_number == 1
                && ctx.intent_status == "PENDING_INIT"
                && self
                    .payment_repo
                    .expire_before_payment_attempt(order_id, now)
                    .await?
                    == VerdictApplyOutcome::AppliedOrderCancelledAndReleased
            {
                return Ok(CancelOrderOutcome {
                    order_id,
                    order_status: OrderStatus::Cancelled,
                    cancelled_shipment_id: None,
                    provider_label_requires_manual_cancel: false,
                    created_refund_request: None,
                });
            }

            let known_order = maybe_ctx.as_ref().and_then(|ctx| {
                (ctx.next_attempt_number == 2
                    && ctx.provider_mode == crate::payments::domain::MercadoPagoMode::Orders)
                    .then_some(ctx.active_attempt_provider_reference.as_deref())
                    .flatten()
            });
            let verdict = match known_order {
                Some(reference) => {
                    let queried = self.provider.query_by_resource("order", reference).await?;
                    match queried {
                        OfficialPaymentVerdict::Pending {
                            ref provider_status,
                            ..
                        } if provider_status == "created" => {
                            let cancel_key = format!("ibaretama:cancel:{order_id}:{reference}");
                            match self
                                .provider
                                .cancel_checkout_session(reference, &cancel_key)
                                .await
                            {
                                Ok(closed @ OfficialPaymentVerdict::ClosedCheckout { .. }) => {
                                    closed
                                }
                                _ => queried,
                            }
                        }
                        other => other,
                    }
                }
                None => {
                    self.provider
                        .query_by_external_reference(order_id, created_at, now)
                        .await?
                }
            };
            match verdict {
                OfficialPaymentVerdict::Approved { .. } => {
                    let _ = self
                        .payment_repo
                        .apply_official_verdict(
                            &verdict,
                            None,
                            false,
                            "Pagamento aprovado detectado durante cancelamento administrativo",
                            now,
                        )
                        .await?;
                    return Err(PaymentError::Conflict(
                        "Pagamento foi aprovado no provedor durante a conciliacao; pedido atualizado para PAID. Execute o cancelamento pago com estorno."
                            .into(),
                    ));
                }
                OfficialPaymentVerdict::ClosedCheckout {
                    ref provider_order_id,
                    ref external_reference,
                    ..
                } if known_order == Some(provider_order_id.as_str())
                    && external_reference == &order_id.to_string() =>
                {
                    let outcome = self
                        .payment_repo
                        .apply_official_verdict(
                            &verdict,
                            None,
                            true,
                            &format!(
                                "Cancelamento administrativo pre-pagamento: {}",
                                reason.trim()
                            ),
                            now,
                        )
                        .await?;
                    if outcome == VerdictApplyOutcome::AppliedOrderCancelledAndReleased {
                        return Ok(CancelOrderOutcome {
                            order_id,
                            order_status: OrderStatus::Cancelled,
                            cancelled_shipment_id: None,
                            provider_label_requires_manual_cancel: false,
                            created_refund_request: None,
                        });
                    }
                    return Err(PaymentError::Conflict(
                        "Nao foi possivel cancelar e liberar reserva do pedido pendente.".into(),
                    ));
                }
                OfficialPaymentVerdict::DefinitivelyFailed { .. } => {
                    return Err(PaymentError::Conflict(
                        "A tentativa rejeitada nao comprova o encerramento de todas as tentativas na sessao de pagamento; nao e seguro liberar estoque (COM-08)."
                            .into(),
                    ));
                }
                OfficialPaymentVerdict::Pending {
                    provider_status, ..
                } => {
                    return Err(PaymentError::Conflict(format!(
                        "Pagamento ainda esta em andamento no provedor ({provider_status}); nao e seguro cancelar/liberar estoque."
                    )));
                }
                OfficialPaymentVerdict::ClosedCheckout { .. } => {
                    return Err(PaymentError::Conflict(
                        "A sessão encontrada ainda precisa ser conciliada com a tentativa do pedido.".into(),
                    ));
                }
                OfficialPaymentVerdict::Uncertain { reason } => {
                    return Err(PaymentError::Conflict(format!(
                        "Conciliacao do pagamento incerta ({reason}); nao e seguro cancelar/liberar estoque."
                    )));
                }
            }
        }

        self.refund_repo
            .cancel_paid_order_pre_dispatch(CancelOrderPreDispatchInput {
                order_id,
                actor_id,
                reason: reason.to_string(),
                open_refund_request,
                stock_destinations,
                request_id,
                now,
            })
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_return_inspection(
        &self,
        order_id: Uuid,
        product_id: Uuid,
        quantity: i32,
        disposition: ReturnInspectionDisposition,
        is_same_unique_specimen: bool,
        condition_notes: String,
        refund_amount: Option<Decimal>,
        refund_reason: Option<String>,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RecordReturnInspectionOutcome, PaymentError> {
        self.refund_repo
            .record_return_inspection(RecordReturnInspectionInput {
                order_id,
                product_id,
                quantity,
                disposition,
                is_same_unique_specimen,
                condition_notes,
                refund_amount,
                refund_reason,
                actor_id,
                request_id,
                now,
            })
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_payment_dispute(
        &self,
        order_id: Uuid,
        provider_dispute_id: &str,
        disputed_amount: Decimal,
        reason: &str,
        evidence_summary: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<PaymentDisputeRecord, PaymentError> {
        self.refund_repo
            .record_payment_dispute(
                order_id,
                provider_dispute_id,
                disputed_amount,
                reason,
                evidence_summary,
                actor_id,
                request_id,
                now,
            )
            .await
    }

    pub async fn get_order_post_sale_summary(
        &self,
        order_id: Uuid,
    ) -> Result<OrderPostSaleSummary, PaymentError> {
        self.refund_repo.get_order_post_sale_summary(order_id).await
    }

    pub async fn create_refund_request(
        &self,
        order_id: Uuid,
        requested_amount: Decimal,
        reason: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        self.refund_repo
            .create_refund_request(
                order_id,
                requested_amount,
                reason,
                actor_id,
                request_id,
                now,
            )
            .await
    }

    pub async fn authorize_refund_request(
        &self,
        refund_id: Uuid,
        admin_actor_id: Uuid,
        authorization_note: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        self.refund_repo
            .authorize_refund_request(
                refund_id,
                admin_actor_id,
                authorization_note,
                request_id,
                now,
            )
            .await
    }

    /// Strictly ADMIN-only execution of an AUTHORIZED (or UNKNOWN/FAILED reconciliation) RefundRequest.
    /// Runs provider calls strictly outside DB locks; reconciles existing provider refunds BEFORE
    /// re-submitting on UNKNOWN/FAILED retries so a timeout never causes a duplicate refund!
    pub async fn execute_refund_request(
        &self,
        refund_id: Uuid,
        admin_actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<RefundRequestRecord, PaymentError> {
        let claimed = self
            .refund_repo
            .claim_refund_for_execution(refund_id, now)
            .await?;

        // Step 1: On retry from UNKNOWN/FAILED, reconcile with Mercado Pago BEFORE re-submitting!
        if claimed.was_reconciliation_retry {
            match self
                .provider
                .list_refunds(
                    &claimed.refund.provider_payment_id,
                    claimed.provider_order_id.as_deref(),
                )
                .await
            {
                Ok(provider_refunds) => {
                    let known_ids = self
                        .refund_repo
                        .list_confirmed_provider_refund_ids_for_payment(
                            &claimed.refund.provider_payment_id,
                        )
                        .await?;
                    let mut matches = provider_refunds.into_iter().filter(|refund| {
                        matches!(
                            refund.status.as_str(),
                            "approved" | "refunded" | "processed"
                        ) && refund.amount == claimed.requested_amount_dec
                            && !known_ids.contains(&refund.provider_refund_id)
                    });
                    let first = matches.next();
                    let ambiguous = matches.next().is_some();
                    if let Some(matched) = first
                        && !ambiguous
                    {
                        return self
                            .refund_repo
                            .mark_refund_confirmed(
                                claimed.execution,
                                &matched.provider_refund_id,
                                &matched.status,
                                admin_actor_id,
                                request_id,
                                now,
                            )
                            .await;
                    }
                    if ambiguous || claimed.prior_outcome_uncertain {
                        return self
                            .refund_repo
                            .mark_refund_unknown(
                                claimed.execution,
                                "A consulta não confirmou o resultado da tentativa anterior de estorno.",
                                now,
                            )
                            .await;
                    }
                }
                Err(err) => {
                    return self
                        .refund_repo
                        .mark_refund_unknown(
                            claimed.execution,
                            &format!(
                                "Falha ao conciliar estornos existentes no provedor antes de reenviar: {err}"
                            ),
                            now,
                        )
                        .await;
                }
            }
        }

        // Step 2: Execute refund with unique X-Idempotency-Key per RefundRequest
        let is_full_refund =
            claimed.requested_amount_dec.normalize() == claimed.captured_amount_dec.normalize();
        let req = CreateProviderRefundRequest {
            provider_payment_id: claimed.refund.provider_payment_id.clone(),
            provider_order_id: claimed.provider_order_id.clone(),
            idempotency_key: claimed.refund.idempotency_key.clone(),
            amount: if is_full_refund {
                None
            } else {
                Some(claimed.requested_amount_dec)
            },
        };

        match self.provider.create_refund(&req).await {
            Ok(ProviderRefundVerdict::Confirmed {
                provider_refund_id,
                provider_status,
                ..
            }) => {
                self.refund_repo
                    .mark_refund_confirmed(
                        claimed.execution,
                        &provider_refund_id,
                        &provider_status,
                        admin_actor_id,
                        request_id,
                        now,
                    )
                    .await
            }
            Ok(ProviderRefundVerdict::Failed { reason }) => {
                self.refund_repo
                    .mark_refund_failed(claimed.execution, &reason, now)
                    .await
            }
            Ok(ProviderRefundVerdict::Uncertain { reason }) => {
                self.refund_repo
                    .mark_refund_unknown(claimed.execution, &reason, now)
                    .await
            }
            Err(err) => {
                self.refund_repo
                    .mark_refund_unknown(claimed.execution, &err.to_string(), now)
                    .await
            }
        }
    }
}
