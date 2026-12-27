use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::checkout::domain::CheckoutError;

#[derive(Debug, Clone)]
pub struct ConfirmCheckoutCommand {
    pub customer_id: Uuid,
    pub checkout_quote_id: Uuid,
    pub quote_hash: String,
    pub terms_version: String,
    pub terms_accepted: bool,
    pub bare_root_acknowledged: bool,
    pub idempotency_key: String,
    pub request_id: Option<String>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConfirmedOrderSummary {
    pub order_id: Uuid,
    pub public_number: String,
    pub status: String,
    pub currency: String,
    pub items_subtotal: String,
    pub shipping_amount: String,
    pub total_amount: String,
    pub reservation_id: Uuid,
    pub reservation_status: String,
    pub reservation_expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CheckoutPaymentSessionInfo {
    pub intent_status: String,
    pub provider_code: String,
    pub provider_mode: String,
    pub checkout_url: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub retry_available: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub enum LocalConfirmOutcome {
    Confirmed {
        order: ConfirmedOrderSummary,
        replayed: bool,
    },
    ExistingOpenReservation {
        order: ConfirmedOrderSummary,
        checkout_url: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub enum ConfirmCheckoutResult {
    Confirmed {
        order: ConfirmedOrderSummary,
        payment: CheckoutPaymentSessionInfo,
        replayed: bool,
    },
    ExistingOpenReservation {
        order: ConfirmedOrderSummary,
        payment: CheckoutPaymentSessionInfo,
    },
}

pub trait ConfirmCheckoutRepository: Send + Sync {
    fn confirm_checkout_atomically(
        &self,
        cmd: &ConfirmCheckoutCommand,
        request_hash: &str,
        default_provider_mode: &str,
    ) -> impl Future<Output = Result<LocalConfirmOutcome, CheckoutError>> + Send;
}

pub trait CheckoutPaymentStarter: Send + Sync {
    fn provider_mode(&self) -> &'static str;

    fn ensure_checkout_session(
        &self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<CheckoutPaymentSessionInfo, CheckoutError>> + Send;
}

type BoxStarterFuture<'a> =
    Pin<Box<dyn Future<Output = Result<CheckoutPaymentSessionInfo, CheckoutError>> + Send + 'a>>;

trait DynCheckoutPaymentStarter: Send + Sync {
    fn provider_mode(&self) -> &'static str;
    fn ensure_checkout_session_boxed<'a>(
        &'a self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> BoxStarterFuture<'a>;
}

impl<T: CheckoutPaymentStarter> DynCheckoutPaymentStarter for T {
    fn provider_mode(&self) -> &'static str {
        T::provider_mode(self)
    }

    fn ensure_checkout_session_boxed<'a>(
        &'a self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> BoxStarterFuture<'a> {
        Box::pin(self.ensure_checkout_session(order_id, now))
    }
}

#[derive(Clone)]
pub struct SharedCheckoutPaymentStarter {
    inner: Arc<dyn DynCheckoutPaymentStarter>,
}

impl SharedCheckoutPaymentStarter {
    pub fn new<S: CheckoutPaymentStarter + 'static>(starter: S) -> Self {
        Self {
            inner: Arc::new(starter),
        }
    }

    pub fn provider_mode(&self) -> &'static str {
        self.inner.provider_mode()
    }

    pub async fn ensure_checkout_session(
        &self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<CheckoutPaymentSessionInfo, CheckoutError> {
        self.inner
            .ensure_checkout_session_boxed(order_id, now)
            .await
    }
}

/// Safe fail-closed starter when no external payment provider is configured:
/// leaves the committed PENDING_PAYMENT order intact with retry_available = true.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeferredPaymentStarter;

impl CheckoutPaymentStarter for DeferredPaymentStarter {
    fn provider_mode(&self) -> &'static str {
        "orders"
    }

    async fn ensure_checkout_session(
        &self,
        _order_id: Uuid,
        _now: DateTime<Utc>,
    ) -> Result<CheckoutPaymentSessionInfo, CheckoutError> {
        Ok(CheckoutPaymentSessionInfo {
            intent_status: "PENDING_INIT".to_string(),
            provider_code: "MERCADO_PAGO".to_string(),
            provider_mode: "orders".to_string(),
            checkout_url: None,
            expires_at: None,
            retry_available: true,
            message: Some(
                "Pedido reservado com sucesso. Provedor de pagamento ainda nao configurado; retome o pagamento quando disponivel."
                    .to_string(),
            ),
        })
    }
}

pub fn compute_confirm_request_hash(
    customer_id: Uuid,
    checkout_quote_id: Uuid,
    quote_hash: &str,
    terms_version: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(customer_id.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(checkout_quote_id.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(quote_hash.trim().as_bytes());
    hasher.update(b"|");
    hasher.update(terms_version.trim().as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Clone)]
pub struct ConfirmCheckoutService<R> {
    repository: R,
    payment_starter: SharedCheckoutPaymentStarter,
}

impl<R: ConfirmCheckoutRepository> ConfirmCheckoutService<R> {
    pub fn new(repository: R, payment_starter: SharedCheckoutPaymentStarter) -> Self {
        Self {
            repository,
            payment_starter,
        }
    }

    /// COM-03 / DOM-08 / DAT-02:
    /// 1. Executes local PostgreSQL ACID transaction (zero network calls inside transaction!).
    /// 2. Strictly AFTER commit, invokes payment provider to create/retrieve Checkout Pro session.
    ///    If the provider fails/times out, the committed PENDING_PAYMENT order + StockReservation
    ///    are preserved safely with `retry_available = true`.
    pub async fn confirm(
        &self,
        mut cmd: ConfirmCheckoutCommand,
    ) -> Result<ConfirmCheckoutResult, CheckoutError> {
        cmd.idempotency_key = cmd.idempotency_key.trim().to_string();
        if cmd.idempotency_key.len() < 8 || cmd.idempotency_key.len() > 128 {
            return Err(CheckoutError::InvalidInput(
                "Idempotency-Key header is required (8 to 128 characters)".into(),
            ));
        }
        cmd.quote_hash = cmd.quote_hash.trim().to_ascii_lowercase();
        if cmd.quote_hash.len() != 64 || !cmd.quote_hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(CheckoutError::InvalidInput(
                "quote_hash must be a valid 64-character SHA-256 hex digest".into(),
            ));
        }
        cmd.terms_version = cmd.terms_version.trim().to_string();
        if cmd.terms_version.is_empty() || cmd.terms_version.len() > 64 {
            return Err(CheckoutError::InvalidInput(
                "terms_version is required".into(),
            ));
        }
        if !cmd.terms_accepted {
            return Err(CheckoutError::InvalidInput(
                "explicit acceptance of store terms is required before confirming order".into(),
            ));
        }
        if !cmd.bare_root_acknowledged {
            return Err(CheckoutError::InvalidInput(
                "explicit acknowledgement of bare-root shipping notice is required (LOG-01)".into(),
            ));
        }

        let request_hash = compute_confirm_request_hash(
            cmd.customer_id,
            cmd.checkout_quote_id,
            &cmd.quote_hash,
            &cmd.terms_version,
        );

        let local = self
            .repository
            .confirm_checkout_atomically(&cmd, &request_hash, self.payment_starter.provider_mode())
            .await?;

        match local {
            LocalConfirmOutcome::Confirmed { order, replayed } => {
                // Strictly post-commit external payment session initiation (zero DB locks held!).
                let payment = match self
                    .payment_starter
                    .ensure_checkout_session(order.order_id, cmd.now)
                    .await
                {
                    Ok(session) => session,
                    Err(err) => {
                        tracing::warn!(
                            order_id = %order.order_id,
                            error = %err,
                            "post-commit payment session creation failed; preserving PENDING_PAYMENT order for safe retry"
                        );
                        CheckoutPaymentSessionInfo {
                            intent_status: "FAILED_INIT".to_string(),
                            provider_code: "MERCADO_PAGO".to_string(),
                            provider_mode: self.payment_starter.provider_mode().to_string(),
                            checkout_url: None,
                            expires_at: None,
                            retry_available: true,
                            message: Some(
                                "Seu pedido e estoque foram reservados, mas o provedor de pagamento esta temporariamente indisponivel. Use 'Retomar pagamento' em Meus Pedidos."
                                    .to_string(),
                            ),
                        }
                    }
                };
                Ok(ConfirmCheckoutResult::Confirmed {
                    order,
                    payment,
                    replayed,
                })
            }
            LocalConfirmOutcome::ExistingOpenReservation {
                order,
                checkout_url,
            } => {
                let payment = match checkout_url {
                    Some(url) => CheckoutPaymentSessionInfo {
                        intent_status: "READY".to_string(),
                        provider_code: "MERCADO_PAGO".to_string(),
                        provider_mode: self.payment_starter.provider_mode().to_string(),
                        checkout_url: Some(url),
                        expires_at: Some(order.reservation_expires_at),
                        retry_available: order.reservation_status == "ACTIVE",
                        message: Some(
                            "Voce ja possui um pedido com reserva em aberto. Redirecionando para concluir o pagamento existente."
                                .to_string(),
                        ),
                    },
                    None => self
                        .payment_starter
                        .ensure_checkout_session(order.order_id, cmd.now)
                        .await
                        .unwrap_or_else(|_| CheckoutPaymentSessionInfo {
                            intent_status: "PENDING_INIT".to_string(),
                            provider_code: "MERCADO_PAGO".to_string(),
                            provider_mode: self.payment_starter.provider_mode().to_string(),
                            checkout_url: None,
                            expires_at: Some(order.reservation_expires_at),
                            retry_available: order.reservation_status == "ACTIVE",
                            message: Some(
                                "Voce ja possui um pedido com reserva em aberto. Acesse Meus Pedidos para retomar o pagamento."
                                    .to_string(),
                            ),
                        }),
                };
                Ok(ConfirmCheckoutResult::ExistingOpenReservation { order, payment })
            }
        }
    }
}

pub(crate) fn format_brl(value: Decimal) -> String {
    format!("{:.2}", value)
}
