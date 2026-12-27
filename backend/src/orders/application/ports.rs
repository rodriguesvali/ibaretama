use std::future::Future;

use uuid::Uuid;

use crate::orders::domain::{OrderDetail, OrderError, OrderSummary};

pub trait OrderRepository: Send + Sync {
    fn list_customer_orders(
        &self,
        customer_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> impl Future<Output = Result<Vec<OrderSummary>, OrderError>> + Send;

    fn get_customer_order(
        &self,
        customer_id: Uuid,
        order_id: Uuid,
    ) -> impl Future<Output = Result<Option<OrderDetail>, OrderError>> + Send;
}
