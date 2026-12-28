use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::payments::domain::{MercadoPagoMode, OfficialPaymentVerdict, PaymentError};

#[derive(Debug, Clone)]
pub struct CreateProviderRefundRequest {
    pub provider_payment_id: String,
    pub provider_order_id: Option<String>,
    pub idempotency_key: String,
    pub amount: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRefundRecord {
    pub provider_refund_id: String,
    pub amount: Decimal,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderRefundVerdict {
    Confirmed {
        provider_refund_id: String,
        amount: Decimal,
        provider_status: String,
    },
    Failed {
        reason: String,
    },
    Uncertain {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct CheckoutSessionLineItem {
    pub sku: String,
    pub title: String,
    pub quantity: i32,
    pub unit_price: Decimal,
}

#[derive(Debug, Clone)]
pub struct CreateCheckoutSessionRequest {
    pub order_id: Uuid,
    pub public_number: String,
    pub idempotency_key: String,
    pub payer_email: Option<String>,
    pub items: Vec<CheckoutSessionLineItem>,
    pub shipping_amount: Decimal,
    pub total_amount: Decimal,
    pub expires_at: DateTime<Utc>,
    pub return_base_url: String,
    pub notification_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CreatedCheckoutSession {
    pub provider_code: String,
    pub provider_mode: MercadoPagoMode,
    pub provider_reference: String,
    pub checkout_url: String,
    pub expires_at: DateTime<Utc>,
}

pub trait PaymentProvider: Send + Sync {
    fn provider_code(&self) -> &'static str;
    fn mode(&self) -> MercadoPagoMode;

    fn create_checkout_session(
        &self,
        req: &CreateCheckoutSessionRequest,
    ) -> impl Future<Output = Result<CreatedCheckoutSession, PaymentError>> + Send;

    fn query_by_resource(
        &self,
        event_type: &str,
        resource_id: &str,
    ) -> impl Future<Output = Result<OfficialPaymentVerdict, PaymentError>> + Send;

    fn query_by_external_reference(
        &self,
        order_id: Uuid,
        order_created_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<OfficialPaymentVerdict, PaymentError>> + Send;

    fn cancel_checkout_session(
        &self,
        provider_reference: &str,
        idempotency_key: &str,
    ) -> impl Future<Output = Result<OfficialPaymentVerdict, PaymentError>> + Send;

    fn create_refund(
        &self,
        req: &CreateProviderRefundRequest,
    ) -> impl Future<Output = Result<ProviderRefundVerdict, PaymentError>> + Send;

    fn list_refunds(
        &self,
        provider_payment_id: &str,
        provider_order_id: Option<&str>,
    ) -> impl Future<Output = Result<Vec<ProviderRefundRecord>, PaymentError>> + Send;
}

type BoxCreateFuture<'a> =
    Pin<Box<dyn Future<Output = Result<CreatedCheckoutSession, PaymentError>> + Send + 'a>>;
type BoxVerdictFuture<'a> =
    Pin<Box<dyn Future<Output = Result<OfficialPaymentVerdict, PaymentError>> + Send + 'a>>;
type BoxRefundFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ProviderRefundVerdict, PaymentError>> + Send + 'a>>;
type BoxListRefundsFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<ProviderRefundRecord>, PaymentError>> + Send + 'a>>;

trait DynPaymentProvider: Send + Sync {
    fn provider_code(&self) -> &'static str;
    fn mode(&self) -> MercadoPagoMode;
    fn create_boxed<'a>(&'a self, req: &'a CreateCheckoutSessionRequest) -> BoxCreateFuture<'a>;
    fn query_resource_boxed<'a>(
        &'a self,
        event_type: &'a str,
        resource_id: &'a str,
    ) -> BoxVerdictFuture<'a>;
    fn query_ext_ref_boxed<'a>(
        &'a self,
        order_id: Uuid,
        order_created_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> BoxVerdictFuture<'a>;
    fn cancel_session_boxed<'a>(
        &'a self,
        provider_reference: &'a str,
        idempotency_key: &'a str,
    ) -> BoxVerdictFuture<'a>;
    fn create_refund_boxed<'a>(
        &'a self,
        req: &'a CreateProviderRefundRequest,
    ) -> BoxRefundFuture<'a>;
    fn list_refunds_boxed<'a>(
        &'a self,
        provider_payment_id: &'a str,
        provider_order_id: Option<&'a str>,
    ) -> BoxListRefundsFuture<'a>;
}

impl<T: PaymentProvider> DynPaymentProvider for T {
    fn provider_code(&self) -> &'static str {
        T::provider_code(self)
    }

    fn mode(&self) -> MercadoPagoMode {
        T::mode(self)
    }

    fn create_boxed<'a>(&'a self, req: &'a CreateCheckoutSessionRequest) -> BoxCreateFuture<'a> {
        Box::pin(self.create_checkout_session(req))
    }

    fn query_resource_boxed<'a>(
        &'a self,
        event_type: &'a str,
        resource_id: &'a str,
    ) -> BoxVerdictFuture<'a> {
        Box::pin(self.query_by_resource(event_type, resource_id))
    }

    fn query_ext_ref_boxed<'a>(
        &'a self,
        order_id: Uuid,
        order_created_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> BoxVerdictFuture<'a> {
        Box::pin(self.query_by_external_reference(order_id, order_created_at, now))
    }

    fn cancel_session_boxed<'a>(
        &'a self,
        provider_reference: &'a str,
        idempotency_key: &'a str,
    ) -> BoxVerdictFuture<'a> {
        Box::pin(self.cancel_checkout_session(provider_reference, idempotency_key))
    }

    fn create_refund_boxed<'a>(
        &'a self,
        req: &'a CreateProviderRefundRequest,
    ) -> BoxRefundFuture<'a> {
        Box::pin(self.create_refund(req))
    }

    fn list_refunds_boxed<'a>(
        &'a self,
        provider_payment_id: &'a str,
        provider_order_id: Option<&'a str>,
    ) -> BoxListRefundsFuture<'a> {
        Box::pin(self.list_refunds(provider_payment_id, provider_order_id))
    }
}

#[derive(Clone)]
pub struct SharedPaymentProvider {
    inner: Arc<dyn DynPaymentProvider>,
}

impl SharedPaymentProvider {
    pub fn new<P: PaymentProvider + 'static>(provider: P) -> Self {
        Self {
            inner: Arc::new(provider),
        }
    }

    pub fn provider_code(&self) -> &'static str {
        self.inner.provider_code()
    }

    pub fn mode(&self) -> MercadoPagoMode {
        self.inner.mode()
    }

    pub async fn create_checkout_session(
        &self,
        req: &CreateCheckoutSessionRequest,
    ) -> Result<CreatedCheckoutSession, PaymentError> {
        self.inner.create_boxed(req).await
    }

    pub async fn query_by_resource(
        &self,
        event_type: &str,
        resource_id: &str,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        self.inner
            .query_resource_boxed(event_type, resource_id)
            .await
    }

    pub async fn query_by_external_reference(
        &self,
        order_id: Uuid,
        order_created_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        self.inner
            .query_ext_ref_boxed(order_id, order_created_at, now)
            .await
    }

    pub async fn cancel_checkout_session(
        &self,
        provider_reference: &str,
        idempotency_key: &str,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        self.inner
            .cancel_session_boxed(provider_reference, idempotency_key)
            .await
    }

    pub async fn create_refund(
        &self,
        req: &CreateProviderRefundRequest,
    ) -> Result<ProviderRefundVerdict, PaymentError> {
        self.inner.create_refund_boxed(req).await
    }

    pub async fn list_refunds(
        &self,
        provider_payment_id: &str,
        provider_order_id: Option<&str>,
    ) -> Result<Vec<ProviderRefundRecord>, PaymentError> {
        self.inner
            .list_refunds_boxed(provider_payment_id, provider_order_id)
            .await
    }
}
