pub mod ports;
pub mod reservation_service;
pub mod reservation_worker;

use std::collections::HashMap;

use uuid::Uuid;

use crate::identity::domain::Role;
use crate::inventory::{
    application::ports::{
        AdminInventoryBalanceItem, AdminMovementCommand, InventoryRepository, InventorySettings,
        MovementListFilter, MovementOutcome, PaginatedMovements, ResolveQuarantineCommand,
        StockIncidentRecord, TransferBetweenSkusCommand, TransferOutcome,
    },
    domain::{
        InitialEntryResult, InventoryError, ProductAvailabilitySnapshot, StockBalance,
        operations::{StockIncidentStatus, validate_reservation_ttl_minutes},
    },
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
        let trimmed_reason = require_non_empty_reason(reason, "initial stock entry")?;

        self.repository
            .register_initial_entry(product_id, quantity, actor_id, trimmed_reason, request_id)
            .await
    }

    pub async fn register_admin_movement(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        cmd: AdminMovementCommand,
        request_id: Option<String>,
    ) -> Result<MovementOutcome, InventoryError> {
        require_staff(actor_role)?;
        let clean_cmd = match cmd {
            AdminMovementCommand::Restock {
                product_id,
                quantity,
                reason,
            } => AdminMovementCommand::Restock {
                product_id,
                quantity,
                reason: require_non_empty_reason(&reason, "restock")?.to_string(),
            },
            AdminMovementCommand::FreeLoss {
                product_id,
                quantity,
                reason,
            } => AdminMovementCommand::FreeLoss {
                product_id,
                quantity,
                reason: require_non_empty_reason(&reason, "loss")?.to_string(),
            },
            AdminMovementCommand::ReturnToStock {
                product_id,
                quantity,
                reason,
                reference_id,
            } => AdminMovementCommand::ReturnToStock {
                product_id,
                quantity,
                reason: require_non_empty_reason(&reason, "return")?.to_string(),
                reference_id,
            },
            AdminMovementCommand::AdjustmentIn {
                product_id,
                quantity,
                reason,
            } => AdminMovementCommand::AdjustmentIn {
                product_id,
                quantity,
                reason: require_non_empty_reason(&reason, "adjustment_in")?.to_string(),
            },
            AdminMovementCommand::AdjustmentOut {
                product_id,
                quantity,
                reason,
            } => AdminMovementCommand::AdjustmentOut {
                product_id,
                quantity,
                reason: require_non_empty_reason(&reason, "adjustment_out")?.to_string(),
            },
            AdminMovementCommand::QuarantineOut {
                product_id,
                quantity,
                reason,
            } => AdminMovementCommand::QuarantineOut {
                product_id,
                quantity,
                reason: require_non_empty_reason(&reason, "quarantine_out")?.to_string(),
            },
            AdminMovementCommand::CommittedLoss {
                product_id,
                quantity,
                pool,
                reservation_id,
                order_id,
                reason,
            } => AdminMovementCommand::CommittedLoss {
                product_id,
                quantity,
                pool,
                reservation_id,
                order_id,
                reason: require_non_empty_reason(&reason, "committed_loss")?.to_string(),
            },
        };

        self.repository
            .register_admin_movement(&clean_cmd, actor_id, request_id)
            .await
    }

    pub async fn transfer_between_skus(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        mut cmd: TransferBetweenSkusCommand,
        request_id: Option<String>,
    ) -> Result<TransferOutcome, InventoryError> {
        require_staff(actor_role)?;
        if cmd.source_product_id == cmd.target_product_id {
            return Err(InventoryError::InvalidInput(
                "source and target SKUs must be different".into(),
            ));
        }
        if cmd.quantity <= 0 {
            return Err(InventoryError::InvalidInput(
                "transfer quantity must be positive".into(),
            ));
        }
        cmd.reason = require_non_empty_reason(&cmd.reason, "transfer")?.to_string();

        self.repository
            .transfer_between_skus(&cmd, actor_id, request_id)
            .await
    }

    pub async fn resolve_quarantine(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        mut cmd: ResolveQuarantineCommand,
        request_id: Option<String>,
    ) -> Result<(StockIncidentRecord, MovementOutcome), InventoryError> {
        require_staff(actor_role)?;
        if cmd.quantity <= 0 {
            return Err(InventoryError::InvalidInput(
                "quarantine resolution quantity must be positive".into(),
            ));
        }
        cmd.note = require_non_empty_reason(&cmd.note, "quarantine resolution")?.to_string();

        self.repository
            .resolve_quarantine(&cmd, actor_id, request_id)
            .await
    }

    pub async fn reallocate_standard_deficit(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        incident_id: Uuid,
        quantity: i32,
        note: &str,
        request_id: Option<String>,
    ) -> Result<(StockIncidentRecord, MovementOutcome), InventoryError> {
        require_staff(actor_role)?;
        if quantity <= 0 {
            return Err(InventoryError::InvalidInput(
                "reallocation quantity must be positive".into(),
            ));
        }
        let clean_note = require_non_empty_reason(note, "deficit reallocation")?;

        self.repository
            .reallocate_standard_deficit(incident_id, quantity, actor_id, clean_note, request_id)
            .await
    }

    pub async fn list_admin_balances(
        &self,
        actor_role: Role,
        query: Option<&str>,
    ) -> Result<Vec<AdminInventoryBalanceItem>, InventoryError> {
        require_staff(actor_role)?;
        self.repository.list_admin_balances(query).await
    }

    pub async fn list_movements(
        &self,
        actor_role: Role,
        filter: &MovementListFilter,
    ) -> Result<PaginatedMovements, InventoryError> {
        require_staff(actor_role)?;
        self.repository.list_movements(filter).await
    }

    pub async fn list_incidents(
        &self,
        actor_role: Role,
        status: Option<StockIncidentStatus>,
        product_id: Option<Uuid>,
    ) -> Result<Vec<StockIncidentRecord>, InventoryError> {
        require_staff(actor_role)?;
        self.repository.list_incidents(status, product_id).await
    }

    pub async fn get_settings(
        &self,
        actor_role: Role,
    ) -> Result<InventorySettings, InventoryError> {
        require_staff(actor_role)?;
        self.repository.get_settings().await
    }

    /// DOM-08 / ADR-006: Commercial reservation TTL setting is strictly ADMIN-only.
    pub async fn update_settings(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        reservation_ttl_minutes: i32,
        request_id: Option<String>,
    ) -> Result<InventorySettings, InventoryError> {
        if actor_role != Role::Admin {
            return Err(InventoryError::Forbidden(
                "only ADMIN can modify commercial inventory settings (ADR-006)".into(),
            ));
        }
        let validated = validate_reservation_ttl_minutes(reservation_ttl_minutes)?;
        self.repository
            .update_settings(validated, actor_id, request_id)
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

fn require_staff(role: Role) -> Result<(), InventoryError> {
    if !role.is_staff() {
        return Err(InventoryError::Forbidden(
            "only ADMIN or MANAGER can operate inventory".into(),
        ));
    }
    Ok(())
}

fn require_non_empty_reason<'a>(raw: &'a str, op: &str) -> Result<&'a str, InventoryError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(InventoryError::InvalidInput(format!(
            "reason is required for {op}"
        )));
    }
    Ok(trimmed)
}
