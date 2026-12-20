use std::future::Future;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::checkout::domain::{
    CheckoutError,
    cart::{CartStatus, EvaluatedCart},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CartOwner {
    Customer(Uuid),
    AnonymousTokenHash(String),
    AnonymousNew,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartView {
    pub cart_id: Option<Uuid>,
    pub status: CartStatus,
    pub version: i64,
    pub expires_at: Option<DateTime<Utc>>,
    pub evaluated: EvaluatedCart,
    /// Populated ONLY when a brand-new anonymous cart is created on demand.
    pub new_anonymous_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AddCartItemCommand {
    pub owner: CartOwner,
    pub product_id: Uuid,
    pub quantity: i32,
    pub origin_stand_id: Option<Uuid>,
    pub expected_version: Option<i64>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct UpdateCartItemCommand {
    pub owner: CartOwner,
    pub product_id: Uuid,
    pub quantity: i32,
    pub expected_version: Option<i64>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CartMergeOutcome {
    NoAnonymousCart,
    LinkedAnonymousToCustomer {
        cart_id: Uuid,
    },
    MergedIntoCustomerCart {
        customer_cart_id: Uuid,
        expired_anonymous_cart_id: Uuid,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartMaintenanceOutcome {
    pub expired_inactive_count: u64,
    pub purged_expired_count: u64,
}

pub trait CartRepository: Send + Sync {
    fn get_active_cart(
        &self,
        owner: &CartOwner,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<CartView, CheckoutError>> + Send;

    fn add_item(
        &self,
        cmd: &AddCartItemCommand,
        generated_token: Option<(&str, &str)>,
    ) -> impl Future<Output = Result<CartView, CheckoutError>> + Send;

    fn update_item_quantity(
        &self,
        cmd: &UpdateCartItemCommand,
    ) -> impl Future<Output = Result<CartView, CheckoutError>> + Send;

    fn remove_item(
        &self,
        owner: &CartOwner,
        product_id: Uuid,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<CartView, CheckoutError>> + Send;

    fn clear_cart(
        &self,
        owner: &CartOwner,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<CartView, CheckoutError>> + Send;

    fn accept_divergences(
        &self,
        owner: &CartOwner,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<CartView, CheckoutError>> + Send;

    fn merge_anonymous_cart_on_login(
        &self,
        anonymous_token_hash: &str,
        customer_id: Uuid,
        now: DateTime<Utc>,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<CartMergeOutcome, CheckoutError>> + Send;

    fn expire_and_purge_inactive_carts(
        &self,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<CartMaintenanceOutcome, CheckoutError>> + Send;
}
