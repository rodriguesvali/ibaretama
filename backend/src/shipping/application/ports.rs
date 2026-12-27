use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::checkout::{application::ports::CartOwner, domain::cart::EvaluatedCart};
use crate::shipping::domain::{
    ShippingError,
    eligibility::{EligibleShippingOption, RawShippingOption, ShippingEligibilityRule},
    packaging::{BoxProfile, PackagePlan, PlantPhysicalSpec},
};

#[derive(Debug, Clone)]
pub struct ShippingQuoteProviderRequest {
    pub origin_postal_code: String,
    pub destination_postal_code: String,
    pub service_codes: Vec<String>,
    pub package: PackagePlan,
    pub declared_value: Decimal,
}

pub trait ShippingProvider: Send + Sync {
    fn provider_code(&self) -> &'static str;

    fn quote(
        &self,
        req: &ShippingQuoteProviderRequest,
    ) -> impl Future<Output = Result<Vec<RawShippingOption>, ShippingError>> + Send;
}

type BoxQuoteFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<RawShippingOption>, ShippingError>> + Send + 'a>>;

trait DynShippingProvider: Send + Sync {
    fn provider_code(&self) -> &'static str;
    fn quote_boxed<'a>(&'a self, req: &'a ShippingQuoteProviderRequest) -> BoxQuoteFuture<'a>;
}

impl<T: ShippingProvider> DynShippingProvider for T {
    fn provider_code(&self) -> &'static str {
        T::provider_code(self)
    }

    fn quote_boxed<'a>(&'a self, req: &'a ShippingQuoteProviderRequest) -> BoxQuoteFuture<'a> {
        Box::pin(self.quote(req))
    }
}

#[derive(Clone)]
pub struct SharedShippingProvider {
    inner: Arc<dyn DynShippingProvider>,
}

impl SharedShippingProvider {
    pub fn new<P: ShippingProvider + 'static>(provider: P) -> Self {
        Self {
            inner: Arc::new(provider),
        }
    }

    pub fn provider_code(&self) -> &'static str {
        self.inner.provider_code()
    }

    pub async fn quote(
        &self,
        req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        self.inner.quote_boxed(req).await
    }
}

#[derive(Debug, Clone)]
pub struct CartLogisticsContext {
    pub cart_id: Uuid,
    pub cart_version: i64,
    pub customer_id: Option<Uuid>,
    pub evaluated: EvaluatedCart,
    pub item_kit_hashes: Vec<(Uuid, Option<String>)>,
    pub physical_specs: Vec<PlantPhysicalSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomerAddressSnapshot {
    pub id: Uuid,
    pub recipient_name: String,
    pub postal_code: String,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: String,
}

#[derive(Debug, Clone)]
pub struct ShippingQuoteRecord {
    pub id: Uuid,
    pub cart_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub origin_postal_code: String,
    pub destination_postal_code: String,
    pub destination_state: Option<String>,
    pub box_profile_id: Uuid,
    pub packaging_rule_version: i32,
    pub package: PackagePlan,
    pub options: Vec<EligibleShippingOption>,
    pub provider_code: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct CheckoutQuoteRecord {
    pub id: Uuid,
    pub cart_id: Uuid,
    pub cart_version: i64,
    pub customer_id: Uuid,
    pub address: CustomerAddressSnapshot,
    pub shipping_quote_id: Uuid,
    pub selected_option: EligibleShippingOption,
    pub package: PackagePlan,
    pub items_subtotal: Decimal,
    pub shipping_amount: Decimal,
    pub total_amount: Decimal,
    pub quote_hash: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct NewShippingQuote {
    pub cart_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub origin_postal_code: String,
    pub destination_postal_code: String,
    pub destination_state: Option<String>,
    pub package: PackagePlan,
    pub options: Vec<EligibleShippingOption>,
    pub provider_code: String,
    pub expires_at: DateTime<Utc>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct NewCheckoutQuote {
    pub cart_id: Uuid,
    pub cart_version: i64,
    pub customer_id: Uuid,
    pub address: CustomerAddressSnapshot,
    pub shipping_quote_id: Uuid,
    pub selected_option: EligibleShippingOption,
    pub package: PackagePlan,
    pub items_subtotal: Decimal,
    pub shipping_amount: Decimal,
    pub total_amount: Decimal,
    pub quote_hash: String,
    pub commercial_snapshot: serde_json::Value,
    pub expires_at: DateTime<Utc>,
    pub now: DateTime<Utc>,
}

pub trait ShippingRepository: Send + Sync {
    fn list_active_box_profiles(
        &self,
    ) -> impl Future<Output = Result<Vec<BoxProfile>, ShippingError>> + Send;

    fn list_active_eligibility_rules(
        &self,
        provider_code: &str,
        origin_state: &str,
    ) -> impl Future<Output = Result<Vec<ShippingEligibilityRule>, ShippingError>> + Send;

    fn load_cart_logistics_context(
        &self,
        owner: &CartOwner,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Option<CartLogisticsContext>, ShippingError>> + Send;

    fn find_customer_address(
        &self,
        customer_id: Uuid,
        address_id: Uuid,
    ) -> impl Future<Output = Result<Option<CustomerAddressSnapshot>, ShippingError>> + Send;

    fn save_shipping_quote(
        &self,
        quote: &NewShippingQuote,
    ) -> impl Future<Output = Result<ShippingQuoteRecord, ShippingError>> + Send;

    fn find_shipping_quote_by_id(
        &self,
        quote_id: Uuid,
    ) -> impl Future<Output = Result<Option<ShippingQuoteRecord>, ShippingError>> + Send;

    fn save_checkout_quote(
        &self,
        quote: &NewCheckoutQuote,
    ) -> impl Future<Output = Result<CheckoutQuoteRecord, ShippingError>> + Send;
}

/// Server-side persisted OAuth 2.0 token pair for a shipping provider (e.g. Melhor Envio).
/// NEVER expose `access_token` or `refresh_token` in REST responses, logs, or audit metadata.
#[derive(Debug, Clone)]
pub struct ProviderOAuthTokenRecord {
    pub provider_code: String,
    pub access_token: String,
    pub refresh_token: String,
    pub token_type: String,
    pub scopes: String,
    pub expires_at: DateTime<Utc>,
    pub refresh_expires_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Safe public/admin metadata view of an OAuth 2.0 shipping connection (zero secret material).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderOAuthStatus {
    pub provider_code: String,
    pub configured: bool,
    pub connected: bool,
    pub base_url: Option<String>,
    pub scopes: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub refresh_expires_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

pub trait ShippingOAuthTokenStore: Send + Sync {
    fn load_oauth_token(
        &self,
        provider_code: &str,
    ) -> impl Future<Output = Result<Option<ProviderOAuthTokenRecord>, ShippingError>> + Send;

    fn save_oauth_token(
        &self,
        token: &ProviderOAuthTokenRecord,
        actor_id: Option<Uuid>,
        request_id: Option<String>,
        audit_operation: &str,
    ) -> impl Future<Output = Result<(), ShippingError>> + Send;
}
