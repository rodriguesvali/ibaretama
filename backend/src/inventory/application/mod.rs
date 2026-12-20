pub mod ports;

use std::collections::HashMap;

use uuid::Uuid;

use crate::inventory::{
    application::ports::InventoryRepository,
    domain::{InitialEntryResult, InventoryError, ProductAvailabilitySnapshot, StockBalance},
};

#[derive(Debug, Clone)]
pub struct InventoryService<R> {
    repository: R,
}

impl<R: InventoryRepository> InventoryService<R> {
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub async fn register_initial_entry(
        &self,
        product_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        reason: &str,
        request_id: Option<String>,
    ) -> Result<InitialEntryResult, InventoryError> {
        let trimmed_reason = reason.trim();
        if trimmed_reason.is_empty() {
            return Err(InventoryError::InvalidInput(
                "reason is required for initial stock entry".into(),
            ));
        }

        self.repository
            .register_initial_entry(product_id, quantity, actor_id, trimmed_reason, request_id)
            .await
    }

    pub async fn get_single_balance(
        &self,
        product_id: Uuid,
    ) -> Result<Option<StockBalance>, InventoryError> {
        self.repository.get_single_balance(product_id).await
    }

    pub async fn get_product_availability(
        &self,
        product_id: Uuid,
    ) -> Result<Option<ProductAvailabilitySnapshot>, InventoryError> {
        self.repository.get_product_availability(product_id).await
    }

    pub async fn list_availabilities(
        &self,
        product_ids: &[Uuid],
    ) -> Result<HashMap<Uuid, ProductAvailabilitySnapshot>, InventoryError> {
        self.repository.list_availabilities(product_ids).await
    }
}
