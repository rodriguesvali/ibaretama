use std::collections::HashMap;

use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::catalog::{
    application::stand_service::{
        CreateStandCommand, DuplicateStandCommand, StandRepository, UpdateStandCommand,
    },
    domain::{
        CatalogError,
        product::{ProductStatus, Slug},
        stand::{Stand, StandItem, StandStatus},
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct PgStandRepository {
    pool: PgPool,
}

impl PgStandRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl StandRepository for PgStandRepository {
    async fn create_stand(&self, cmd: &CreateStandCommand) -> Result<Stand, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let stand_id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO stands (id, title, description, slug, status, has_ever_been_published, youtube_url)
             VALUES ($1, $2, $3, $4, 'DRAFT'::stand_status, FALSE, $5)",
        )
        .bind(stand_id)
        .bind(&cmd.title)
        .bind(&cmd.description)
        .bind(cmd.slug.as_str())
        .bind(&cmd.youtube_url)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let created = fetch_stand_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("created stand missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(created)
    }

    async fn update_stand(
        &self,
        stand_id: Uuid,
        cmd: &UpdateStandCommand,
    ) -> Result<Stand, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_stand_for_update_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("stand not found".into()))?;

        if current.status == StandStatus::Closed {
            return Err(CatalogError::Conflict(
                "CLOSED stand cannot be modified (DOM-06)".into(),
            ));
        }

        current.validate_slug_change(&cmd.slug)?;

        sqlx::query(
            "UPDATE stands
             SET title = $1,
                 description = $2,
                 slug = $3,
                 youtube_url = $4,
                 updated_at = NOW()
             WHERE id = $5",
        )
        .bind(&cmd.title)
        .bind(&cmd.description)
        .bind(cmd.slug.as_str())
        .bind(&cmd.youtube_url)
        .bind(stand_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let updated = fetch_stand_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("updated stand missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn set_stand_cover(
        &self,
        stand_id: Uuid,
        cover_storage_key: Uuid,
    ) -> Result<(Stand, Option<Uuid>), CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_stand_for_update_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("stand not found".into()))?;

        if current.status == StandStatus::Closed {
            return Err(CatalogError::Conflict(
                "CLOSED stand cover cannot be modified (DOM-06)".into(),
            ));
        }

        let previous_key = current.cover_storage_key;

        sqlx::query(
            "UPDATE stands
             SET cover_storage_key = $1, updated_at = NOW()
             WHERE id = $2",
        )
        .bind(cover_storage_key)
        .bind(stand_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let unreferenced_old_key = match previous_key {
            Some(old_key) if old_key != cover_storage_key => {
                let still_used: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM stands WHERE cover_storage_key = $1)",
                )
                .bind(old_key)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_db_err)?;
                if still_used { None } else { Some(old_key) }
            }
            _ => None,
        };

        let updated = fetch_stand_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("updated stand missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok((updated, unreferenced_old_key))
    }

    async fn set_stand_items(
        &self,
        stand_id: Uuid,
        product_ids: &[Uuid],
    ) -> Result<Stand, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_stand_for_update_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("stand not found".into()))?;

        if current.status == StandStatus::Closed {
            return Err(CatalogError::Conflict(
                "CLOSED stand items cannot be modified (DOM-06)".into(),
            ));
        }

        if !product_ids.is_empty() {
            let rows = sqlx::query(
                "SELECT id, status::text AS status
                 FROM products
                 WHERE id = ANY($1)",
            )
            .bind(product_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(map_db_err)?;

            let mut statuses: HashMap<Uuid, ProductStatus> = HashMap::new();
            for row in rows {
                let id: Uuid = row.try_get("id").map_err(map_db_err)?;
                let status_raw: String = row.try_get("status").map_err(map_db_err)?;
                statuses.insert(id, ProductStatus::parse(&status_raw)?);
            }

            for pid in product_ids {
                let Some(&st) = statuses.get(pid) else {
                    return Err(CatalogError::NotFound(format!("product {pid} not found")));
                };
                if st == ProductStatus::Archived {
                    return Err(CatalogError::Conflict(
                        "ARCHIVED product cannot be associated with a stand".into(),
                    ));
                }
            }
        }

        sqlx::query("DELETE FROM stand_items WHERE stand_id = $1")
            .bind(stand_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        for (idx, pid) in product_ids.iter().enumerate() {
            let pos = i32::try_from(idx)
                .map_err(|_| CatalogError::Internal("stand item position overflow".into()))?;
            sqlx::query(
                "INSERT INTO stand_items (stand_id, product_id, position)
                 VALUES ($1, $2, $3)",
            )
            .bind(stand_id)
            .bind(pid)
            .bind(pos)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        sqlx::query("UPDATE stands SET updated_at = NOW() WHERE id = $1")
            .bind(stand_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        let updated = fetch_stand_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("updated stand missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn transition_stand_status(
        &self,
        stand_id: Uuid,
        target: StandStatus,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Stand, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_stand_for_update_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("stand not found".into()))?;

        if !current.status.can_transition_to(target) {
            return Err(CatalogError::Conflict(format!(
                "invalid stand transition from {} to {} (DOM-06)",
                current.status.as_str(),
                target.as_str()
            )));
        }

        if target == StandStatus::Published {
            current.validate_publish_prerequisites()?;
            // Concurrency safety: re-verify positive available stock under the stand row lock.
            let has_available_stock: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1
                    FROM stand_items si
                    INNER JOIN products p ON p.id = si.product_id
                    WHERE si.stand_id = $1
                      AND p.status = 'ACTIVE'::product_status
                      AND (
                        (p.modality <> 'KIT'::product_modality AND EXISTS (
                            SELECT 1 FROM inventories i
                            WHERE i.product_id = p.id
                              AND (i.physical_qty - i.reserved_qty - i.sold_qty) > 0
                        ))
                        OR
                        (p.modality = 'KIT'::product_modality
                         AND EXISTS (SELECT 1 FROM kit_components kc WHERE kc.kit_id = p.id)
                         AND NOT EXISTS (
                            SELECT 1
                            FROM kit_components kc
                            INNER JOIN products cp ON cp.id = kc.component_id
                            LEFT JOIN inventories ci ON ci.product_id = cp.id
                            WHERE kc.kit_id = p.id
                              AND (
                                cp.status <> 'ACTIVE'::product_status
                                OR COALESCE(ci.physical_qty - ci.reserved_qty - ci.sold_qty, 0) < kc.quantity
                              )
                        ))
                      )
                )",
            )
            .bind(stand_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_err)?;

            if !has_available_stock {
                return Err(CatalogError::Conflict(
                    "stand requires at least one ACTIVE product with positive available stock to publish (DOM-06)"
                        .into(),
                ));
            }
        }

        let mark_published = current.has_ever_been_published || target == StandStatus::Published;

        if target == StandStatus::Published {
            sqlx::query(
                "UPDATE stands
                 SET status = $1::stand_status,
                     has_ever_been_published = $2,
                     published_at = COALESCE(published_at, NOW()),
                     updated_at = NOW()
                 WHERE id = $3",
            )
            .bind(target.as_str())
            .bind(mark_published)
            .bind(stand_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        } else {
            sqlx::query(
                "UPDATE stands
                 SET status = $1::stand_status,
                     has_ever_been_published = $2,
                     updated_at = NOW()
                 WHERE id = $3",
            )
            .bind(target.as_str())
            .bind(mark_published)
            .bind(stand_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        let operation = match (current.status, target) {
            (StandStatus::Draft, StandStatus::Published) => "STAND_PUBLISHED",
            (StandStatus::Suspended, StandStatus::Published) => "STAND_REACTIVATED",
            (_, StandStatus::Suspended) => "STAND_SUSPENDED",
            (_, StandStatus::Closed) => "STAND_CLOSED",
            _ => "STAND_STATUS_CHANGED",
        };

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            operation,
            "stand",
            stand_id.to_string(),
        )
        .map_err(|e| CatalogError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "previous_status": current.status.as_str(),
            "new_status": target.as_str(),
            "slug": current.slug.as_str(),
        }))
        .map_err(|e| CatalogError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| CatalogError::Internal(e.to_string()))?;

        let updated = fetch_stand_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("updated stand missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn delete_draft_stand(&self, stand_id: Uuid) -> Result<Option<Uuid>, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_stand_for_update_in_tx(&mut tx, stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("stand not found".into()))?;

        if !current.can_be_deleted() {
            return Err(CatalogError::Conflict(
                "only never-published DRAFT stands can be physically deleted (DOM-06)".into(),
            ));
        }

        sqlx::query("DELETE FROM stands WHERE id = $1")
            .bind(stand_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        let unreferenced_cover = match current.cover_storage_key {
            Some(key) => {
                let still_used: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM stands WHERE cover_storage_key = $1)",
                )
                .bind(key)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_db_err)?;
                if still_used { None } else { Some(key) }
            }
            None => None,
        };

        tx.commit().await.map_err(map_db_err)?;
        Ok(unreferenced_cover)
    }

    async fn duplicate_stand(
        &self,
        source_stand_id: Uuid,
        cmd: &DuplicateStandCommand,
    ) -> Result<Stand, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let source = fetch_stand_in_tx(&mut tx, source_stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("source stand not found".into()))?;

        let new_id = Uuid::new_v4();
        let new_title = cmd
            .title
            .clone()
            .unwrap_or_else(|| format!("{} (Cópia)", source.title));

        sqlx::query(
            "INSERT INTO stands (
                id, title, description, slug, status, has_ever_been_published,
                cover_storage_key, youtube_url
             )
             VALUES ($1, $2, $3, $4, 'DRAFT'::stand_status, FALSE, $5, $6)",
        )
        .bind(new_id)
        .bind(&new_title)
        .bind(&source.description)
        .bind(cmd.slug.as_str())
        .bind(source.cover_storage_key)
        .bind(&source.youtube_url)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        // Copy non-archived associated products preserving manual order, without duplicating products or stock.
        let mut pos = 0i32;
        for item in &source.items {
            if item.product_status == ProductStatus::Archived {
                continue;
            }
            sqlx::query(
                "INSERT INTO stand_items (stand_id, product_id, position)
                 VALUES ($1, $2, $3)",
            )
            .bind(new_id)
            .bind(item.product_id)
            .bind(pos)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
            pos += 1;
        }

        let duplicated = fetch_stand_in_tx(&mut tx, new_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("duplicated stand missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(duplicated)
    }

    async fn find_stand_by_id(&self, stand_id: Uuid) -> Result<Option<Stand>, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let res = fetch_stand_in_tx(&mut tx, stand_id).await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(res)
    }

    async fn find_public_stand_by_slug(&self, slug: &str) -> Result<Option<Stand>, CatalogError> {
        let id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM stands
             WHERE slug = $1 AND status <> 'DRAFT'::stand_status",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        match id {
            Some(stand_id) => self.find_stand_by_id(stand_id).await,
            None => Ok(None),
        }
    }

    async fn list_admin_stands(
        &self,
        status: Option<StandStatus>,
    ) -> Result<Vec<Stand>, CatalogError> {
        let rows = if let Some(st) = status {
            sqlx::query(
                "SELECT id, title, description, slug, status::text AS status,
                        has_ever_been_published, cover_storage_key, youtube_url,
                        published_at, created_at, updated_at
                 FROM stands
                 WHERE status = $1::stand_status
                 ORDER BY updated_at DESC, id DESC
                 LIMIT 100",
            )
            .bind(st.as_str())
            .fetch_all(&self.pool)
            .await
            .map_err(map_db_err)?
        } else {
            sqlx::query(
                "SELECT id, title, description, slug, status::text AS status,
                        has_ever_been_published, cover_storage_key, youtube_url,
                        published_at, created_at, updated_at
                 FROM stands
                 ORDER BY updated_at DESC, id DESC
                 LIMIT 100",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(map_db_err)?
        };

        hydrate_stands_on_pool(&self.pool, rows).await
    }

    async fn list_published_stands(&self) -> Result<Vec<Stand>, CatalogError> {
        let rows = sqlx::query(
            "SELECT id, title, description, slug, status::text AS status,
                    has_ever_been_published, cover_storage_key, youtube_url,
                    published_at, created_at, updated_at
             FROM stands
             WHERE status = 'PUBLISHED'::stand_status
             ORDER BY published_at DESC NULLS LAST, id DESC
             LIMIT 100",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        hydrate_stands_on_pool(&self.pool, rows).await
    }
}

async fn fetch_stand_for_update_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    stand_id: Uuid,
) -> Result<Option<Stand>, CatalogError> {
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM stands WHERE id = $1 FOR UPDATE")
        .bind(stand_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_db_err)?;

    if exists.is_none() {
        return Ok(None);
    }
    fetch_stand_in_tx(tx, stand_id).await
}

async fn fetch_stand_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    stand_id: Uuid,
) -> Result<Option<Stand>, CatalogError> {
    let row = sqlx::query(
        "SELECT id, title, description, slug, status::text AS status,
                has_ever_been_published, cover_storage_key, youtube_url,
                published_at, created_at, updated_at
         FROM stands
         WHERE id = $1",
    )
    .bind(stand_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let Some(row) = row else {
        return Ok(None);
    };

    let item_rows = sqlx::query(
        "SELECT si.product_id, si.position, p.status::text AS product_status
         FROM stand_items si
         INNER JOIN products p ON p.id = si.product_id
         WHERE si.stand_id = $1
         ORDER BY si.position ASC, si.product_id ASC",
    )
    .bind(stand_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let mut items = Vec::with_capacity(item_rows.len());
    for ir in item_rows {
        let status_raw: String = ir.try_get("product_status").map_err(map_db_err)?;
        items.push(StandItem {
            product_id: ir.try_get("product_id").map_err(map_db_err)?,
            position: ir.try_get("position").map_err(map_db_err)?,
            product_status: ProductStatus::parse(&status_raw)?,
        });
    }

    Ok(Some(map_stand_row(&row, items)?))
}

async fn hydrate_stands_on_pool(
    pool: &PgPool,
    rows: Vec<sqlx::postgres::PgRow>,
) -> Result<Vec<Stand>, CatalogError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let stand_ids: Vec<Uuid> = rows
        .iter()
        .map(|r| r.try_get::<Uuid, _>("id"))
        .collect::<Result<_, _>>()
        .map_err(map_db_err)?;

    let item_rows = sqlx::query(
        "SELECT si.stand_id, si.product_id, si.position, p.status::text AS product_status
         FROM stand_items si
         INNER JOIN products p ON p.id = si.product_id
         WHERE si.stand_id = ANY($1)
         ORDER BY si.stand_id, si.position ASC, si.product_id ASC",
    )
    .bind(&stand_ids)
    .fetch_all(pool)
    .await
    .map_err(map_db_err)?;

    let mut items_by_stand: HashMap<Uuid, Vec<StandItem>> = HashMap::new();
    for ir in item_rows {
        let sid: Uuid = ir.try_get("stand_id").map_err(map_db_err)?;
        let status_raw: String = ir.try_get("product_status").map_err(map_db_err)?;
        items_by_stand.entry(sid).or_default().push(StandItem {
            product_id: ir.try_get("product_id").map_err(map_db_err)?,
            position: ir.try_get("position").map_err(map_db_err)?,
            product_status: ProductStatus::parse(&status_raw)?,
        });
    }

    let mut stands = Vec::with_capacity(rows.len());
    for row in rows {
        let sid: Uuid = row.try_get("id").map_err(map_db_err)?;
        let items = items_by_stand.remove(&sid).unwrap_or_default();
        stands.push(map_stand_row(&row, items)?);
    }

    Ok(stands)
}

fn map_stand_row(
    row: &sqlx::postgres::PgRow,
    items: Vec<StandItem>,
) -> Result<Stand, CatalogError> {
    let slug_raw: String = row.try_get("slug").map_err(map_db_err)?;
    let status_raw: String = row.try_get("status").map_err(map_db_err)?;
    Ok(Stand {
        id: row.try_get("id").map_err(map_db_err)?,
        title: row.try_get("title").map_err(map_db_err)?,
        description: row.try_get("description").map_err(map_db_err)?,
        slug: Slug::parse(&slug_raw)?,
        status: StandStatus::parse(&status_raw)?,
        has_ever_been_published: row.try_get("has_ever_been_published").map_err(map_db_err)?,
        cover_storage_key: row.try_get("cover_storage_key").map_err(map_db_err)?,
        youtube_url: row.try_get("youtube_url").map_err(map_db_err)?,
        items,
        published_at: row.try_get("published_at").map_err(map_db_err)?,
        created_at: row.try_get("created_at").map_err(map_db_err)?,
        updated_at: row.try_get("updated_at").map_err(map_db_err)?,
    })
}

fn map_db_err(err: sqlx::Error) -> CatalogError {
    if let Some(db_err) = err.as_database_error()
        && db_err.code().as_deref() == Some("23505")
    {
        return CatalogError::Conflict("stand slug already exists".into());
    }
    CatalogError::Internal(err.to_string())
}
