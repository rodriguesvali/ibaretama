use std::collections::HashMap;
use std::future::Future;

use uuid::Uuid;

use crate::inventory::domain::{
    InitialEntryResult, InventoryError, ProductAvailabilitySnapshot, StockBalance,
};

pub trait InventoryRepository: Send + Sync {
    fn register_initial_entry(
        &self,
        product_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        reason: &str,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<InitialEntryResult, InventoryError>> + Send;

    fn get_single_balance(
        &self,
        product_id: Uuid,
    ) -> impl Future<Output = Result<Option<StockBalance>, InventoryError>> + Send;

    fn get_product_availability(
        &self,
        product_id: Uuid,
    ) -> impl Future<Output = Result<Option<ProductAvailabilitySnapshot>, InventoryError>> + Send;

    fn list_availabilities(
        &self,
        product_ids: &[Uuid],
    ) -> impl Future<Output = Result<HashMap<Uuid, ProductAvailabilitySnapshot>, InventoryError>> + Send;
}
