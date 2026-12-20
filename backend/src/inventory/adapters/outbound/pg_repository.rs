use std::collections::HashMap;

use serde_json::json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::inventory::{
    application::ports::InventoryRepository,
    domain::{
        InitialEntryResult, InventoryError, ProductAvailabilitySnapshot, PublicAvailability,
        StockBalance, derive_kit_availability,
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct PgInventoryRepository {
    pool: PgPool,
}

impl PgInventoryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl InventoryRepository for PgInventoryRepository {
    async fn register_initial_entry(
        &self,
        product_id: Uuid,
        quantity: i32,
        actor_id: Uuid,
        reason: &str,
        request_id: Option<String>,
    ) -> Result<InitialEntryResult, InventoryError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let product_row = sqlx::query(
            "SELECT modality::text AS modality, status::text AS status
             FROM products
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| InventoryError::NotFound("product not found".into()))?;

        let modality: String = product_row.try_get("modality").map_err(db_err)?;
        let status: String = product_row.try_get("status").map_err(db_err)?;

        if modality == "KIT" {
            return Err(InventoryError::KitHasNoOwnStock);
        }
        if status == "ARCHIVED" {
            return Err(InventoryError::Conflict(
                "cannot register initial entry for an archived product".into(),
            ));
        }

        let is_unique = modality == "UNIQUE";
        let new_balance = StockBalance::apply_initial_entry(quantity, is_unique)?;

        let existing_inv: Option<Uuid> = sqlx::query_scalar(
            "SELECT product_id FROM inventories WHERE product_id = $1 FOR UPDATE",
        )
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        if existing_inv.is_some() {
            return Err(InventoryError::Conflict(
                "initial stock entry has already been registered for this product".into(),
            ));
        }

        sqlx::query(
            "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty)
             VALUES ($1, $2, 0, 0)",
        )
        .bind(product_id)
        .bind(new_balance.physical)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let movement_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO inventory_movements (
                id, product_id, movement_type, quantity,
                physical_before, physical_after,
                reserved_before, reserved_after,
                sold_before, sold_after,
                actor_type, actor_id, reason
             ) VALUES (
                $1, $2, 'INITIAL_ENTRY'::inventory_movement_type, $3,
                0, $4, 0, 0, 0, 0,
                'USER', $5, $6
             )",
        )
        .bind(movement_id)
        .bind(product_id)
        .bind(quantity)
        .bind(new_balance.physical)
        .bind(actor_id)
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "INVENTORY_INITIAL_ENTRY",
            "inventory",
            product_id.to_string(),
        )
        .map_err(|e| InventoryError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "movement_id": movement_id,
            "quantity": quantity,
            "physical_after": new_balance.physical,
            "reason": reason,
        }))
        .map_err(|e| InventoryError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| InventoryError::Internal(e.to_string()))?;

        tx.commit().await.map_err(db_err)?;

        Ok(InitialEntryResult {
            product_id,
            movement_id,
            balance: new_balance,
        })
    }

    async fn get_single_balance(
        &self,
        product_id: Uuid,
    ) -> Result<Option<StockBalance>, InventoryError> {
        let row = sqlx::query(
            "SELECT physical_qty, reserved_qty, sold_qty
             FROM inventories
             WHERE product_id = $1",
        )
        .bind(product_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;

        row.map(|r| {
            StockBalance::new(
                r.try_get("physical_qty").map_err(db_err)?,
                r.try_get("reserved_qty").map_err(db_err)?,
                r.try_get("sold_qty").map_err(db_err)?,
            )
        })
        .transpose()
    }

    async fn get_product_availability(
        &self,
        product_id: Uuid,
    ) -> Result<Option<ProductAvailabilitySnapshot>, InventoryError> {
        let mut map = self.list_availabilities(&[product_id]).await?;
        Ok(map.remove(&product_id))
    }

    async fn list_availabilities(
        &self,
        product_ids: &[Uuid],
    ) -> Result<HashMap<Uuid, ProductAvailabilitySnapshot>, InventoryError> {
        if product_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let product_rows = sqlx::query(
            "SELECT p.id, p.modality::text AS modality, p.status::text AS status,
                    COALESCE(i.physical_qty, 0) AS physical_qty,
                    COALESCE(i.reserved_qty, 0) AS reserved_qty,
                    COALESCE(i.sold_qty, 0) AS sold_qty
             FROM products p
             LEFT JOIN inventories i ON i.product_id = p.id
             WHERE p.id = ANY($1)",
        )
        .bind(product_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let mut kit_ids = Vec::new();
        let mut result = HashMap::with_capacity(product_rows.len());

        for row in &product_rows {
            let id: Uuid = row.try_get("id").map_err(db_err)?;
            let modality: String = row.try_get("modality").map_err(db_err)?;
            let status: String = row.try_get("status").map_err(db_err)?;

            if modality == "KIT" {
                if status == "ACTIVE" {
                    kit_ids.push(id);
                } else {
                    result.insert(
                        id,
                        ProductAvailabilitySnapshot {
                            product_id: id,
                            available_qty: 0,
                            public_availability: PublicAvailability::OutOfStock,
                        },
                    );
                }
                continue;
            }

            let balance = StockBalance::new(
                row.try_get("physical_qty").map_err(db_err)?,
                row.try_get("reserved_qty").map_err(db_err)?,
                row.try_get("sold_qty").map_err(db_err)?,
            )?;

            let available_qty = if status == "ACTIVE" {
                balance.available()
            } else {
                0
            };

            result.insert(
                id,
                ProductAvailabilitySnapshot {
                    product_id: id,
                    available_qty,
                    public_availability: PublicAvailability::from_single(
                        available_qty,
                        modality == "UNIQUE",
                    ),
                },
            );
        }

        if !kit_ids.is_empty() {
            let component_rows = sqlx::query(
                "SELECT kc.kit_id, kc.quantity,
                        c.status::text AS component_status,
                        COALESCE(i.physical_qty - i.reserved_qty - i.sold_qty, 0) AS component_available
                 FROM kit_components kc
                 INNER JOIN products c ON c.id = kc.component_id
                 LEFT JOIN inventories i ON i.product_id = c.id
                 WHERE kc.kit_id = ANY($1)",
            )
            .bind(&kit_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;

            let mut by_kit: HashMap<Uuid, Vec<(i32, i32, bool)>> = HashMap::new();
            for row in component_rows {
                let kit_id: Uuid = row.try_get("kit_id").map_err(db_err)?;
                let required_qty: i32 = row.try_get("quantity").map_err(db_err)?;
                let comp_status: String = row.try_get("component_status").map_err(db_err)?;
                let comp_available: i32 = row.try_get("component_available").map_err(db_err)?;
                by_kit.entry(kit_id).or_default().push((
                    comp_available,
                    required_qty,
                    comp_status == "ACTIVE",
                ));
            }

            for kit_id in kit_ids {
                let comps = by_kit.get(&kit_id).map(Vec::as_slice).unwrap_or(&[]);
                let available_qty = derive_kit_availability(comps);
                result.insert(
                    kit_id,
                    ProductAvailabilitySnapshot {
                        product_id: kit_id,
                        available_qty,
                        public_availability: PublicAvailability::from_kit(available_qty),
                    },
                );
            }
        }

        Ok(result)
    }
}

fn db_err(err: sqlx::Error) -> InventoryError {
    InventoryError::Internal(err.to_string())
}
