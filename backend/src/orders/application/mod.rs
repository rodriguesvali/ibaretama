pub mod ports;
pub mod support_service;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::checkout::application::{
    CartService,
    ports::{AddCartItemCommand, CartOwner, CartRepository},
};
use crate::orders::{
    application::ports::OrderRepository,
    domain::{
        OrderDetail, OrderError, OrderStatus, OrderSummary, RecoverCartOutcome,
        RecoveredCartItemSkip,
    },
};

#[derive(Debug, Clone)]
pub struct OrderService<R> {
    repository: R,
}

impl<R: OrderRepository> OrderService<R> {
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub async fn list_my_orders(
        &self,
        customer_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<OrderSummary>, OrderError> {
        let clamped_limit = limit.clamp(1, 50);
        let clamped_offset = offset.max(0);
        self.repository
            .list_customer_orders(customer_id, clamped_limit, clamped_offset)
            .await
    }

    pub async fn get_my_order(
        &self,
        customer_id: Uuid,
        order_id: Uuid,
    ) -> Result<OrderDetail, OrderError> {
        self.repository
            .get_customer_order(customer_id, order_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("order {order_id} not found")))
    }

    /// COM-01 / COM-02: Recovers items from a CANCELLED (unpaid/expired) order into a new/active cart,
    /// revalidating current catalog/stock availability without ever reopening the terminal reservation.
    pub async fn recover_cart_from_cancelled_order<C: CartRepository>(
        &self,
        cart_service: &CartService<C>,
        customer_id: Uuid,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<RecoverCartOutcome, OrderError> {
        let order = self.get_my_order(customer_id, order_id).await?;
        if order.status != OrderStatus::Cancelled {
            return Err(OrderError::Conflict(
                "only CANCELLED orders can have their items recovered into a cart".into(),
            ));
        }

        let mut added_items_count = 0usize;
        let mut skipped_items = Vec::new();

        for item in &order.items {
            match cart_service
                .add_item(AddCartItemCommand {
                    owner: CartOwner::Customer(customer_id),
                    product_id: item.product_id,
                    quantity: item.quantity,
                    origin_stand_id: item.origin_stand_id,
                    expected_version: None,
                    now,
                })
                .await
            {
                Ok(_) => added_items_count += 1,
                Err(err) => skipped_items.push(RecoveredCartItemSkip {
                    product_id: item.product_id,
                    sku: item.sku.clone(),
                    product_name: item.product_name.clone(),
                    reason: err.to_string(),
                }),
            }
        }

        Ok(RecoverCartOutcome {
            added_items_count,
            skipped_items,
        })
    }
}
