use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::orders::domain::OrderAddressSnapshot;
use crate::shipping::domain::ShippingError;

#[derive(Debug, Clone)]
pub struct LabelLineItem {
    pub name: String,
    pub quantity: i32,
    pub unitary_value: Decimal,
}

#[derive(Debug, Clone)]
pub struct CreateProviderLabelRequest {
    pub shipment_id: Uuid,
    pub order_public_number: String,
    pub service_code: String,
    pub origin_postal_code: String,
    pub destination: OrderAddressSnapshot,
    pub weight_grams: i32,
    pub length_cm: Decimal,
    pub width_cm: Decimal,
    pub height_cm: Decimal,
    pub declared_value: Decimal,
    pub invoice_key: Option<String>,
    pub items: Vec<LabelLineItem>,
}

#[derive(Debug, Clone)]
pub struct ProviderCartEntry {
    pub provider_cart_id: String,
    pub provider_protocol: Option<String>,
    pub actual_price: Option<Decimal>,
}

#[derive(Debug, Clone)]
pub struct ProviderLabelResult {
    pub provider_cart_id: String,
    pub provider_protocol: Option<String>,
    pub tracking_code: Option<String>,
    pub label_url: String,
    pub actual_price: Option<Decimal>,
}

#[derive(Debug, Clone)]
pub struct ProviderTrackingEvent {
    pub status_code: String,
    pub description: String,
    pub location: Option<String>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ProviderOrderStatus {
    pub provider_cart_id: String,
    pub provider_status: String,
    pub tracking_code: Option<String>,
    pub is_purchased_or_released: bool,
    pub is_posted: bool,
    pub is_delivered: bool,
    pub is_cancelled: bool,
    pub delivered_at: Option<DateTime<Utc>>,
    pub actual_price: Option<Decimal>,
    pub events: Vec<ProviderTrackingEvent>,
}

/// Outbound port for Melhor Envio label lifecycle (`cart -> checkout -> generate -> print -> tracking -> cancel`).
/// All calls execute strictly OUTSIDE PostgreSQL transactions/locks (DOM-10 / LOG-04 / LOG-05).
pub trait ShippingFulfillmentProvider: Send + Sync {
    fn provider_code(&self) -> &'static str;

    fn add_to_cart(
        &self,
        req: &CreateProviderLabelRequest,
    ) -> impl Future<Output = Result<ProviderCartEntry, ShippingError>> + Send;

    fn checkout_and_generate_label(
        &self,
        provider_cart_id: &str,
    ) -> impl Future<Output = Result<ProviderLabelResult, ShippingError>> + Send;

    fn print_existing_label(
        &self,
        provider_cart_id: &str,
    ) -> impl Future<Output = Result<String, ShippingError>> + Send;

    fn get_order_status(
        &self,
        provider_cart_id: &str,
    ) -> impl Future<Output = Result<ProviderOrderStatus, ShippingError>> + Send;

    fn cancel_label(
        &self,
        provider_cart_id: &str,
        reason: &str,
    ) -> impl Future<Output = Result<(), ShippingError>> + Send;
}

type BoxAddCartFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ProviderCartEntry, ShippingError>> + Send + 'a>>;
type BoxLabelFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ProviderLabelResult, ShippingError>> + Send + 'a>>;
type BoxPrintFuture<'a> = Pin<Box<dyn Future<Output = Result<String, ShippingError>> + Send + 'a>>;
type BoxStatusFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ProviderOrderStatus, ShippingError>> + Send + 'a>>;
type BoxCancelFuture<'a> = Pin<Box<dyn Future<Output = Result<(), ShippingError>> + Send + 'a>>;

trait DynFulfillmentProvider: Send + Sync {
    fn provider_code(&self) -> &'static str;
    fn add_to_cart_boxed<'a>(&'a self, req: &'a CreateProviderLabelRequest)
    -> BoxAddCartFuture<'a>;
    fn checkout_generate_boxed<'a>(&'a self, provider_cart_id: &'a str) -> BoxLabelFuture<'a>;
    fn print_boxed<'a>(&'a self, provider_cart_id: &'a str) -> BoxPrintFuture<'a>;
    fn status_boxed<'a>(&'a self, provider_cart_id: &'a str) -> BoxStatusFuture<'a>;
    fn cancel_boxed<'a>(
        &'a self,
        provider_cart_id: &'a str,
        reason: &'a str,
    ) -> BoxCancelFuture<'a>;
}

impl<T: ShippingFulfillmentProvider> DynFulfillmentProvider for T {
    fn provider_code(&self) -> &'static str {
        T::provider_code(self)
    }

    fn add_to_cart_boxed<'a>(
        &'a self,
        req: &'a CreateProviderLabelRequest,
    ) -> BoxAddCartFuture<'a> {
        Box::pin(self.add_to_cart(req))
    }

    fn checkout_generate_boxed<'a>(&'a self, provider_cart_id: &'a str) -> BoxLabelFuture<'a> {
        Box::pin(self.checkout_and_generate_label(provider_cart_id))
    }

    fn print_boxed<'a>(&'a self, provider_cart_id: &'a str) -> BoxPrintFuture<'a> {
        Box::pin(self.print_existing_label(provider_cart_id))
    }

    fn status_boxed<'a>(&'a self, provider_cart_id: &'a str) -> BoxStatusFuture<'a> {
        Box::pin(self.get_order_status(provider_cart_id))
    }

    fn cancel_boxed<'a>(
        &'a self,
        provider_cart_id: &'a str,
        reason: &'a str,
    ) -> BoxCancelFuture<'a> {
        Box::pin(self.cancel_label(provider_cart_id, reason))
    }
}

#[derive(Clone)]
pub struct SharedShippingFulfillmentProvider {
    inner: Arc<dyn DynFulfillmentProvider>,
}

impl SharedShippingFulfillmentProvider {
    pub fn new<P: ShippingFulfillmentProvider + 'static>(provider: P) -> Self {
        Self {
            inner: Arc::new(provider),
        }
    }

    pub fn provider_code(&self) -> &'static str {
        self.inner.provider_code()
    }

    pub async fn add_to_cart(
        &self,
        req: &CreateProviderLabelRequest,
    ) -> Result<ProviderCartEntry, ShippingError> {
        self.inner.add_to_cart_boxed(req).await
    }

    pub async fn checkout_and_generate_label(
        &self,
        provider_cart_id: &str,
    ) -> Result<ProviderLabelResult, ShippingError> {
        self.inner.checkout_generate_boxed(provider_cart_id).await
    }

    pub async fn print_existing_label(
        &self,
        provider_cart_id: &str,
    ) -> Result<String, ShippingError> {
        self.inner.print_boxed(provider_cart_id).await
    }

    pub async fn get_order_status(
        &self,
        provider_cart_id: &str,
    ) -> Result<ProviderOrderStatus, ShippingError> {
        self.inner.status_boxed(provider_cart_id).await
    }

    pub async fn cancel_label(
        &self,
        provider_cart_id: &str,
        reason: &str,
    ) -> Result<(), ShippingError> {
        self.inner.cancel_boxed(provider_cart_id, reason).await
    }
}
