pub mod confirm_checkout;
pub mod ports;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::checkout::{
    application::ports::{
        AddCartItemCommand, CartMaintenanceOutcome, CartMergeOutcome, CartOwner, CartRepository,
        CartView, UpdateCartItemCommand,
    },
    domain::{
        CheckoutError,
        cart::{generate_anonymous_token, hash_anonymous_token},
    },
};

#[derive(Debug, Clone)]
pub struct CartService<R> {
    repository: R,
}

impl<R: CartRepository> CartService<R> {
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub async fn get_cart(
        &self,
        owner: &CartOwner,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        self.repository.get_active_cart(owner, now).await
    }

    pub async fn add_item(&self, cmd: AddCartItemCommand) -> Result<CartView, CheckoutError> {
        if cmd.quantity <= 0 {
            return Err(CheckoutError::InvalidInput(
                "item quantity must be positive".into(),
            ));
        }

        // Prepare a CSPRNG opaque token in case an anonymous visitor is adding their first item (COM-02).
        let generated = match cmd.owner {
            CartOwner::AnonymousNew | CartOwner::AnonymousTokenHash(_) => {
                let raw = generate_anonymous_token();
                let hash = hash_anonymous_token(&raw);
                Some((raw, hash))
            }
            CartOwner::Customer(_) => None,
        };

        let token_refs = generated
            .as_ref()
            .map(|(raw, hash)| (raw.as_str(), hash.as_str()));

        self.repository.add_item(&cmd, token_refs).await
    }

    pub async fn update_item_quantity(
        &self,
        cmd: UpdateCartItemCommand,
    ) -> Result<CartView, CheckoutError> {
        if cmd.quantity < 0 {
            return Err(CheckoutError::InvalidInput(
                "item quantity cannot be negative".into(),
            ));
        }
        if cmd.quantity == 0 {
            return self
                .repository
                .remove_item(&cmd.owner, cmd.product_id, cmd.expected_version, cmd.now)
                .await;
        }
        self.repository.update_item_quantity(&cmd).await
    }

    pub async fn remove_item(
        &self,
        owner: &CartOwner,
        product_id: Uuid,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        self.repository
            .remove_item(owner, product_id, expected_version, now)
            .await
    }

    pub async fn clear_cart(
        &self,
        owner: &CartOwner,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        self.repository
            .clear_cart(owner, expected_version, now)
            .await
    }

    pub async fn accept_divergences(
        &self,
        owner: &CartOwner,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        self.repository
            .accept_divergences(owner, expected_version, now)
            .await
    }

    pub async fn merge_anonymous_cart_on_login(
        &self,
        raw_anonymous_token: &str,
        customer_id: Uuid,
        now: DateTime<Utc>,
        request_id: Option<String>,
    ) -> Result<CartMergeOutcome, CheckoutError> {
        let trimmed = raw_anonymous_token.trim();
        if trimmed.is_empty() {
            return Ok(CartMergeOutcome::NoAnonymousCart);
        }
        let token_hash = hash_anonymous_token(trimmed);
        self.repository
            .merge_anonymous_cart_on_login(&token_hash, customer_id, now, request_id)
            .await
    }

    pub async fn expire_and_purge_inactive_carts(
        &self,
        now: DateTime<Utc>,
    ) -> Result<CartMaintenanceOutcome, CheckoutError> {
        self.repository.expire_and_purge_inactive_carts(now).await
    }
}
