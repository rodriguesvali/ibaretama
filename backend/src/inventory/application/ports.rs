use std::collections::HashMap;
use std::future::Future;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::inventory::domain::{
    InitialEntryResult, InventoryError, ProductAvailabilitySnapshot, StockBalance,
    operations::{
        CommittedPool, InventoryBalances, MovementType, QuarantineResolutionAction,
        StockIncidentStatus, StockIncidentType,
    },
};

#[derive(Debug, Clone)]
pub enum AdminMovementCommand {
    Restock {
        product_id: Uuid,
        quantity: i32,
        reason: String,
    },
    FreeLoss {
        product_id: Uuid,
        quantity: i32,
        reason: String,
    },
    ReturnToStock {
        product_id: Uuid,
        quantity: i32,
        reason: String,
        reference_id: Option<Uuid>,
    },
    AdjustmentIn {
        product_id: Uuid,
        quantity: i32,
        reason: String,
    },
    AdjustmentOut {
        product_id: Uuid,
        quantity: i32,
        reason: String,
    },
    QuarantineOut {
        product_id: Uuid,
        quantity: i32,
        reason: String,
    },
    CommittedLoss {
        product_id: Uuid,
        quantity: i32,
        pool: CommittedPool,
        reservation_id: Option<Uuid>,
        order_id: Option<Uuid>,
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct ResolveQuarantineCommand {
    pub incident_id: Uuid,
    pub quantity: i32,
    pub action: QuarantineResolutionAction,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct TransferBetweenSkusCommand {
    pub source_product_id: Uuid,
    pub target_product_id: Uuid,
    pub quantity: i32,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementOutcome {
    pub product_id: Uuid,
    pub movement_id: Uuid,
    pub movement_type: MovementType,
    pub quantity: i32,
    pub balances: InventoryBalances,
    pub incident_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferOutcome {
    pub correlation_id: Uuid,
    pub source_movement_id: Uuid,
    pub target_movement_id: Uuid,
    pub source_product_id: Uuid,
    pub target_product_id: Uuid,
    pub quantity: i32,
    pub source_balances: InventoryBalances,
    pub target_balances: InventoryBalances,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminInventoryBalanceItem {
    pub product_id: Uuid,
    pub sku: String,
    pub commercial_name: String,
    pub modality: String,
    pub status: String,
    pub has_initial_entry: bool,
    pub balances: InventoryBalances,
    pub available_qty: i32,
    pub open_incidents_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryMovementRecord {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_sku: String,
    pub product_name: String,
    pub movement_type: MovementType,
    pub quantity: i32,
    pub balances_before: InventoryBalances,
    pub balances_after: InventoryBalances,
    pub actor_type: String,
    pub actor_id: Option<Uuid>,
    pub reason: String,
    pub reference_id: Option<Uuid>,
    pub correlation_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct MovementListFilter {
    pub product_id: Option<Uuid>,
    pub movement_type: Option<MovementType>,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginatedMovements {
    pub items: Vec<InventoryMovementRecord>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockIncidentRecord {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_sku: String,
    pub product_name: String,
    pub product_modality: String,
    pub incident_type: StockIncidentType,
    pub status: StockIncidentStatus,
    pub quantity: i32,
    pub remaining_qty: i32,
    pub blocking: bool,
    pub reservation_id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub reason: String,
    pub resolution_note: Option<String>,
    pub actor_id: Uuid,
    pub resolved_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventorySettings {
    pub reservation_ttl_minutes: i32,
    pub updated_by: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
}

pub trait InventoryRepository: Send + Sync {
    fn register_initial_entry(
        &self,
        product_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        reason: &str,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<InitialEntryResult, InventoryError>> + Send;

    fn register_admin_movement(
        &self,
        cmd: &AdminMovementCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<MovementOutcome, InventoryError>> + Send;

    fn transfer_between_skus(
        &self,
        cmd: &TransferBetweenSkusCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<TransferOutcome, InventoryError>> + Send;

    fn resolve_quarantine(
        &self,
        cmd: &ResolveQuarantineCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<(StockIncidentRecord, MovementOutcome), InventoryError>> + Send;

    fn reallocate_standard_deficit(
        &self,
        incident_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        note: &str,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<(StockIncidentRecord, MovementOutcome), InventoryError>> + Send;

    fn list_admin_balances(
        &self,
        query: Option<&str>,
    ) -> impl Future<Output = Result<Vec<AdminInventoryBalanceItem>, InventoryError>> + Send;

    fn list_movements(
        &self,
        filter: &MovementListFilter,
    ) -> impl Future<Output = Result<PaginatedMovements, InventoryError>> + Send;

    fn list_incidents(
        &self,
        status: Option<StockIncidentStatus>,
        product_id: Option<Uuid>,
    ) -> impl Future<Output = Result<Vec<StockIncidentRecord>, InventoryError>> + Send;

    fn get_settings(
        &self,
    ) -> impl Future<Output = Result<InventorySettings, InventoryError>> + Send;

    fn update_settings(
        &self,
        reservation_ttl_minutes: i32,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<InventorySettings, InventoryError>> + Send;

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
