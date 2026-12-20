use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::{PgPool, Postgres, QueryBuilder, Row, Transaction};
use uuid::Uuid;

use crate::catalog::{
    application::ports::{
        AddProductImageCommand, AdminProductFilter, CatalogRepository, CreateProductCommand,
        KitComponentInput, PaginatedProducts, PublicProductFilter, ReplaceProductImageCommand,
        UpdateProductCommand,
    },
    domain::{
        CatalogError, Family, Genus, KitComponent, Product, ProductImage, Species,
        money::{Money, ProductPrice},
        product::{
            ActivationCheck, ImageRepresentationKind, KitComponentSpec, ProductModality,
            ProductStatus, Sku, Slug, TriStateFlag, validate_kit_composition,
            validate_product_activation,
        },
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct PgCatalogRepository {
    pool: PgPool,
}

impl PgCatalogRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl CatalogRepository for PgCatalogRepository {
    async fn upsert_family(
        &self,
        name: &str,
        normalized_name: &str,
    ) -> Result<Family, CatalogError> {
        let row = sqlx::query(
            "INSERT INTO families (id, name, normalized_name)
             VALUES ($1, $2, $3)
             ON CONFLICT (normalized_name) DO UPDATE SET updated_at = NOW()
             RETURNING id, name",
        )
        .bind(Uuid::new_v4())
        .bind(name)
        .bind(normalized_name)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(Family {
            id: row.try_get("id").map_err(map_db_err)?,
            name: row.try_get("name").map_err(map_db_err)?,
        })
    }

    async fn list_families(&self, query: Option<&str>) -> Result<Vec<Family>, CatalogError> {
        let pattern = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| format!("%{}%", q.to_lowercase()));

        let rows = sqlx::query(
            "SELECT id, name
             FROM families
             WHERE ($1::text IS NULL OR normalized_name LIKE $1)
             ORDER BY name ASC
             LIMIT 100",
        )
        .bind(pattern)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        rows.into_iter()
            .map(|r| {
                Ok(Family {
                    id: r.try_get("id").map_err(map_db_err)?,
                    name: r.try_get("name").map_err(map_db_err)?,
                })
            })
            .collect()
    }

    async fn upsert_genus(
        &self,
        family_id: Uuid,
        name: &str,
        normalized_name: &str,
    ) -> Result<Genus, CatalogError> {
        let family_exists: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM families WHERE id = $1")
                .bind(family_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(map_db_err)?;
        if family_exists.is_none() {
            return Err(CatalogError::NotFound("family not found".into()));
        }

        let row = sqlx::query(
            "INSERT INTO genera (id, family_id, name, normalized_name)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (family_id, normalized_name) DO UPDATE SET updated_at = NOW()
             RETURNING id, family_id, name",
        )
        .bind(Uuid::new_v4())
        .bind(family_id)
        .bind(name)
        .bind(normalized_name)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(Genus {
            id: row.try_get("id").map_err(map_db_err)?,
            family_id: row.try_get("family_id").map_err(map_db_err)?,
            name: row.try_get("name").map_err(map_db_err)?,
        })
    }

    async fn list_genera(
        &self,
        family_id: Option<Uuid>,
        query: Option<&str>,
    ) -> Result<Vec<Genus>, CatalogError> {
        let pattern = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| format!("%{}%", q.to_lowercase()));

        let rows = sqlx::query(
            "SELECT id, family_id, name
             FROM genera
             WHERE ($1::uuid IS NULL OR family_id = $1)
               AND ($2::text IS NULL OR normalized_name LIKE $2)
             ORDER BY name ASC
             LIMIT 100",
        )
        .bind(family_id)
        .bind(pattern)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        rows.into_iter()
            .map(|r| {
                Ok(Genus {
                    id: r.try_get("id").map_err(map_db_err)?,
                    family_id: r.try_get("family_id").map_err(map_db_err)?,
                    name: r.try_get("name").map_err(map_db_err)?,
                })
            })
            .collect()
    }

    async fn upsert_species(
        &self,
        genus_id: Uuid,
        name: &str,
        normalized_name: &str,
    ) -> Result<Species, CatalogError> {
        let genus_exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM genera WHERE id = $1")
            .bind(genus_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_db_err)?;
        if genus_exists.is_none() {
            return Err(CatalogError::NotFound("genus not found".into()));
        }

        let row = sqlx::query(
            "INSERT INTO species (id, genus_id, name, normalized_name)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (genus_id, normalized_name) DO UPDATE SET updated_at = NOW()
             RETURNING id, genus_id, name",
        )
        .bind(Uuid::new_v4())
        .bind(genus_id)
        .bind(name)
        .bind(normalized_name)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(Species {
            id: row.try_get("id").map_err(map_db_err)?,
            genus_id: row.try_get("genus_id").map_err(map_db_err)?,
            name: row.try_get("name").map_err(map_db_err)?,
        })
    }

    async fn list_species(
        &self,
        genus_id: Option<Uuid>,
        query: Option<&str>,
    ) -> Result<Vec<Species>, CatalogError> {
        let pattern = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| format!("%{}%", q.to_lowercase()));

        let rows = sqlx::query(
            "SELECT id, genus_id, name
             FROM species
             WHERE ($1::uuid IS NULL OR genus_id = $1)
               AND ($2::text IS NULL OR normalized_name LIKE $2)
             ORDER BY name ASC
             LIMIT 100",
        )
        .bind(genus_id)
        .bind(pattern)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        rows.into_iter()
            .map(|r| {
                Ok(Species {
                    id: r.try_get("id").map_err(map_db_err)?,
                    genus_id: r.try_get("genus_id").map_err(map_db_err)?,
                    name: r.try_get("name").map_err(map_db_err)?,
                })
            })
            .collect()
    }

    async fn create_product(
        &self,
        cmd: &CreateProductCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Product, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        validate_taxonomy_hierarchy_in_tx(&mut tx, cmd.family_id, cmd.genus_id, cmd.species_id)
            .await?;

        let product_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO products (
                id, sku, slug, commercial_name, description, modality, status, has_ever_been_activated,
                family_id, genus_id, species_id, cultivar, hybrid,
                variegation, cristation, light_care, watering_care,
                price_regular, price_promo, promo_starts_at, promo_ends_at, cost_price,
                weight_grams, length_cm, width_cm, height_cm
             ) VALUES (
                $1, $2, $3, $4, $5, $6::product_modality, 'DRAFT'::product_status, FALSE,
                $7, $8, $9, $10, $11,
                $12::tri_state_flag, $13::tri_state_flag, $14, $15,
                $16, $17, $18, $19, $20,
                $21, $22, $23, $24
             )",
        )
        .bind(product_id)
        .bind(cmd.sku.as_str())
        .bind(cmd.slug.as_str())
        .bind(cmd.commercial_name.trim())
        .bind(cmd.description.trim())
        .bind(cmd.modality.as_str())
        .bind(cmd.family_id)
        .bind(cmd.genus_id)
        .bind(cmd.species_id)
        .bind(clean_opt(&cmd.cultivar))
        .bind(clean_opt(&cmd.hybrid))
        .bind(cmd.variegation.as_str())
        .bind(cmd.cristation.as_str())
        .bind(clean_opt(&cmd.light_care))
        .bind(clean_opt(&cmd.watering_care))
        .bind(cmd.price.regular.map(Money::as_decimal))
        .bind(cmd.price.promo.map(Money::as_decimal))
        .bind(cmd.price.promo_starts_at)
        .bind(cmd.price.promo_ends_at)
        .bind(cmd.cost_price.map(Money::as_decimal))
        .bind(cmd.weight_grams)
        .bind(cmd.length_cm)
        .bind(cmd.width_cm)
        .bind(cmd.height_cm)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        if cmd.price.regular.is_some() || cmd.price.promo.is_some() {
            record_price_audit_in_tx(&mut tx, actor_id, product_id, None, &cmd.price, request_id)
                .await?;
        }

        let product = fetch_product_in_tx(&mut tx, product_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("created product missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(product)
    }

    async fn update_product(
        &self,
        product_id: Uuid,
        cmd: &UpdateProductCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Product, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_product_for_update_in_tx(&mut tx, product_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;

        if current.status == ProductStatus::Archived {
            return Err(CatalogError::Conflict(
                "archived product cannot be modified (DOM-01.6)".into(),
            ));
        }

        // DOM-01.7 / UX-02: SKU, slug, and modality are immutable after first activation.
        if current.has_ever_been_activated {
            if cmd.sku != current.sku {
                return Err(CatalogError::Conflict(
                    "sku is immutable after first activation (DOM-01.7)".into(),
                ));
            }
            if cmd.slug != current.slug {
                return Err(CatalogError::Conflict(
                    "slug is immutable after first activation (UX-02)".into(),
                ));
            }
            if cmd.modality != current.modality {
                return Err(CatalogError::Conflict(
                    "modality is immutable after first activation (DOM-01.7)".into(),
                ));
            }
        }

        validate_taxonomy_hierarchy_in_tx(&mut tx, cmd.family_id, cmd.genus_id, cmd.species_id)
            .await?;

        // Keep active products commercially valid at all times.
        if current.status == ProductStatus::Active {
            let image_kinds: Vec<ImageRepresentationKind> = current
                .images
                .iter()
                .map(|img| img.representation_kind)
                .collect();
            let kit_specs: Vec<KitComponentSpec> = current
                .kit_components
                .iter()
                .map(|c| KitComponentSpec {
                    component_id: c.component_id,
                    component_modality: c.component_modality,
                    quantity: c.quantity,
                })
                .collect();

            validate_product_activation(&ActivationCheck {
                product_id,
                commercial_name: &cmd.commercial_name,
                description: &cmd.description,
                modality: cmd.modality,
                family_id: cmd.family_id,
                genus_id: cmd.genus_id,
                species_id: cmd.species_id,
                cultivar: cmd.cultivar.as_deref(),
                hybrid: cmd.hybrid.as_deref(),
                price: cmd.price,
                weight_grams: cmd.weight_grams,
                length_cm: cmd.length_cm,
                width_cm: cmd.width_cm,
                height_cm: cmd.height_cm,
                image_kinds: &image_kinds,
                kit_components: &kit_specs,
            })?;
        }

        let next_cost = match cmd.cost_price_update {
            Some(explicit) => explicit,
            None => current.cost_price,
        };

        sqlx::query(
            "UPDATE products
             SET sku = $1,
                 slug = $2,
                 commercial_name = $3,
                 description = $4,
                 modality = $5::product_modality,
                 family_id = $6,
                 genus_id = $7,
                 species_id = $8,
                 cultivar = $9,
                 hybrid = $10,
                 variegation = $11::tri_state_flag,
                 cristation = $12::tri_state_flag,
                 light_care = $13,
                 watering_care = $14,
                 price_regular = $15,
                 price_promo = $16,
                 promo_starts_at = $17,
                 promo_ends_at = $18,
                 cost_price = $19,
                 weight_grams = $20,
                 length_cm = $21,
                 width_cm = $22,
                 height_cm = $23,
                 updated_at = NOW()
             WHERE id = $24",
        )
        .bind(cmd.sku.as_str())
        .bind(cmd.slug.as_str())
        .bind(cmd.commercial_name.trim())
        .bind(cmd.description.trim())
        .bind(cmd.modality.as_str())
        .bind(cmd.family_id)
        .bind(cmd.genus_id)
        .bind(cmd.species_id)
        .bind(clean_opt(&cmd.cultivar))
        .bind(clean_opt(&cmd.hybrid))
        .bind(cmd.variegation.as_str())
        .bind(cmd.cristation.as_str())
        .bind(clean_opt(&cmd.light_care))
        .bind(clean_opt(&cmd.watering_care))
        .bind(cmd.price.regular.map(Money::as_decimal))
        .bind(cmd.price.promo.map(Money::as_decimal))
        .bind(cmd.price.promo_starts_at)
        .bind(cmd.price.promo_ends_at)
        .bind(next_cost.map(Money::as_decimal))
        .bind(cmd.weight_grams)
        .bind(cmd.length_cm)
        .bind(cmd.width_cm)
        .bind(cmd.height_cm)
        .bind(product_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        if current.price != cmd.price {
            record_price_audit_in_tx(
                &mut tx,
                actor_id,
                product_id,
                Some(&current.price),
                &cmd.price,
                request_id,
            )
            .await?;
        }

        let updated = fetch_product_in_tx(&mut tx, product_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("updated product missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn transition_product_status(
        &self,
        product_id: Uuid,
        target: ProductStatus,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Product, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let current = fetch_product_for_update_in_tx(&mut tx, product_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;

        if !current.status.can_transition_to(target) {
            return Err(CatalogError::Conflict(format!(
                "invalid product status transition: {} -> {}",
                current.status.as_str(),
                target.as_str()
            )));
        }

        if target == ProductStatus::Active {
            let image_kinds: Vec<ImageRepresentationKind> = current
                .images
                .iter()
                .map(|img| img.representation_kind)
                .collect();
            let kit_specs: Vec<KitComponentSpec> = current
                .kit_components
                .iter()
                .map(|c| KitComponentSpec {
                    component_id: c.component_id,
                    component_modality: c.component_modality,
                    quantity: c.quantity,
                })
                .collect();

            validate_product_activation(&ActivationCheck {
                product_id,
                commercial_name: &current.commercial_name,
                description: &current.description,
                modality: current.modality,
                family_id: current.family_id,
                genus_id: current.genus_id,
                species_id: current.species_id,
                cultivar: current.cultivar.as_deref(),
                hybrid: current.hybrid.as_deref(),
                price: current.price,
                weight_grams: current.weight_grams,
                length_cm: current.length_cm,
                width_cm: current.width_cm,
                height_cm: current.height_cm,
                image_kinds: &image_kinds,
                kit_components: &kit_specs,
            })?;
        }

        let mark_activated = current.has_ever_been_activated || target == ProductStatus::Active;

        sqlx::query(
            "UPDATE products
             SET status = $1::product_status,
                 has_ever_been_activated = $2,
                 updated_at = NOW()
             WHERE id = $3",
        )
        .bind(target.as_str())
        .bind(mark_activated)
        .bind(product_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "PRODUCT_STATUS_CHANGED",
            "product",
            product_id.to_string(),
        )
        .map_err(|e| CatalogError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "previous_status": current.status.as_str(),
            "new_status": target.as_str(),
        }))
        .map_err(|e| CatalogError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| CatalogError::Internal(e.to_string()))?;

        let updated = fetch_product_in_tx(&mut tx, product_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("updated product missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn delete_draft_product(&self, product_id: Uuid) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let row = sqlx::query(
            "SELECT status::text AS status, has_ever_been_activated
             FROM products
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;

        let status_raw: String = row.try_get("status").map_err(map_db_err)?;
        let ever_activated: bool = row.try_get("has_ever_been_activated").map_err(map_db_err)?;

        if status_raw != "DRAFT" || ever_activated {
            return Err(CatalogError::Conflict(
                "only never-activated DRAFT products can be physically deleted (DOM-01.8)".into(),
            ));
        }

        let has_refs: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM inventories WHERE product_id = $1)
                 OR EXISTS(SELECT 1 FROM inventory_movements WHERE product_id = $1)
                 OR EXISTS(SELECT 1 FROM kit_components WHERE component_id = $1)
                 OR EXISTS(SELECT 1 FROM stand_items WHERE product_id = $1)",
        )
        .bind(product_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        if has_refs {
            return Err(CatalogError::Conflict(
                "cannot delete product with existing inventory, kit, or stand references (DOM-01.8)".into(),
            ));
        }

        sqlx::query("DELETE FROM products WHERE id = $1")
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(())
    }

    async fn set_kit_components(
        &self,
        kit_id: Uuid,
        components: &[KitComponentInput],
    ) -> Result<Product, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let kit_row = sqlx::query(
            "SELECT modality::text AS modality, status::text AS status
             FROM products
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(kit_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| CatalogError::NotFound("kit product not found".into()))?;

        let modality: String = kit_row.try_get("modality").map_err(map_db_err)?;
        let status: String = kit_row.try_get("status").map_err(map_db_err)?;

        if modality != "KIT" {
            return Err(CatalogError::InvalidInput(
                "only KIT products can define kit components".into(),
            ));
        }
        if status == "ARCHIVED" {
            return Err(CatalogError::Conflict(
                "archived kit cannot be modified".into(),
            ));
        }

        let comp_ids: Vec<Uuid> = components.iter().map(|c| c.component_id).collect();
        let comp_rows = sqlx::query(
            "SELECT id, modality::text AS modality
             FROM products
             WHERE id = ANY($1)",
        )
        .bind(&comp_ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let mut modalities: HashMap<Uuid, ProductModality> = HashMap::new();
        for row in comp_rows {
            let id: Uuid = row.try_get("id").map_err(map_db_err)?;
            let mod_raw: String = row.try_get("modality").map_err(map_db_err)?;
            modalities.insert(id, ProductModality::parse(&mod_raw)?);
        }

        let mut specs = Vec::with_capacity(components.len());
        for input in components {
            let Some(&comp_modality) = modalities.get(&input.component_id) else {
                return Err(CatalogError::NotFound(format!(
                    "component product {} not found",
                    input.component_id
                )));
            };
            specs.push(KitComponentSpec {
                component_id: input.component_id,
                component_modality: comp_modality,
                quantity: input.quantity,
            });
        }

        validate_kit_composition(kit_id, &specs)?;

        sqlx::query("DELETE FROM kit_components WHERE kit_id = $1")
            .bind(kit_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        for input in components {
            sqlx::query(
                "INSERT INTO kit_components (kit_id, component_id, quantity)
                 VALUES ($1, $2, $3)",
            )
            .bind(kit_id)
            .bind(input.component_id)
            .bind(input.quantity)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        sqlx::query("UPDATE products SET updated_at = NOW() WHERE id = $1")
            .bind(kit_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        let updated = fetch_product_in_tx(&mut tx, kit_id)
            .await?
            .ok_or_else(|| CatalogError::Internal("kit product missing".into()))?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(updated)
    }

    async fn find_product_by_id(&self, product_id: Uuid) -> Result<Option<Product>, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let res = fetch_product_in_tx(&mut tx, product_id).await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(res)
    }

    async fn find_active_product_by_slug(
        &self,
        slug: &str,
    ) -> Result<Option<Product>, CatalogError> {
        let id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM products WHERE slug = $1 AND status = 'ACTIVE'::product_status",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        match id {
            Some(product_id) => self.find_product_by_id(product_id).await,
            None => Ok(None),
        }
    }

    async fn find_active_products_by_ids(
        &self,
        product_ids: &[Uuid],
    ) -> Result<Vec<Product>, CatalogError> {
        if product_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(PRODUCT_SELECT_BASE);
        qb.push(" WHERE p.id = ANY(");
        qb.push_bind(product_ids);
        qb.push(") AND p.status = 'ACTIVE'::product_status");
        let rows = qb.build().fetch_all(&self.pool).await.map_err(map_db_err)?;
        hydrate_products_on_pool(&self.pool, rows).await
    }

    async fn list_admin_products(
        &self,
        filter: &AdminProductFilter,
    ) -> Result<PaginatedProducts, CatalogError> {
        let page = filter.page.max(1);
        let page_size = filter.page_size.clamp(1, 100);
        let offset = i64::from(page - 1) * i64::from(page_size);

        let mut count_qb: QueryBuilder<Postgres> =
            QueryBuilder::new("SELECT COUNT(*) FROM products p WHERE 1=1");
        apply_admin_filters(&mut count_qb, filter);
        let total: i64 = count_qb
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(map_db_err)?;

        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(PRODUCT_SELECT_BASE);
        qb.push(" WHERE 1=1");
        apply_admin_filters(&mut qb, filter);
        qb.push(" ORDER BY p.created_at DESC, p.id DESC LIMIT ");
        qb.push_bind(i64::from(page_size));
        qb.push(" OFFSET ");
        qb.push_bind(offset);

        let rows = qb.build().fetch_all(&self.pool).await.map_err(map_db_err)?;
        let items = hydrate_products_on_pool(&self.pool, rows).await?;

        Ok(PaginatedProducts {
            items,
            total,
            page,
            page_size,
        })
    }

    async fn list_public_products(
        &self,
        filter: &PublicProductFilter,
    ) -> Result<PaginatedProducts, CatalogError> {
        let page = filter.page.max(1);
        let page_size = filter.page_size.clamp(1, 100);
        let offset = i64::from(page - 1) * i64::from(page_size);

        let mut count_qb: QueryBuilder<Postgres> = QueryBuilder::new(
            "SELECT COUNT(*) FROM products p WHERE p.status = 'ACTIVE'::product_status",
        );
        apply_public_filters(&mut count_qb, filter);
        let total: i64 = count_qb
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(map_db_err)?;

        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(PRODUCT_SELECT_BASE);
        qb.push(" WHERE p.status = 'ACTIVE'::product_status");
        apply_public_filters(&mut qb, filter);
        qb.push(" ORDER BY p.created_at DESC, p.id DESC LIMIT ");
        qb.push_bind(i64::from(page_size));
        qb.push(" OFFSET ");
        qb.push_bind(offset);

        let rows = qb.build().fetch_all(&self.pool).await.map_err(map_db_err)?;
        let items = hydrate_products_on_pool(&self.pool, rows).await?;

        Ok(PaginatedProducts {
            items,
            total,
            page,
            page_size,
        })
    }

    async fn add_product_image(
        &self,
        product_id: Uuid,
        cmd: &AddProductImageCommand,
    ) -> Result<ProductImage, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let row = sqlx::query(
            "SELECT modality::text AS modality, status::text AS status
             FROM products WHERE id = $1 FOR UPDATE",
        )
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;

        let modality =
            ProductModality::parse(&row.try_get::<String, _>("modality").map_err(map_db_err)?)?;
        let status =
            ProductStatus::parse(&row.try_get::<String, _>("status").map_err(map_db_err)?)?;

        if status == ProductStatus::Archived {
            return Err(CatalogError::Conflict(
                "archived product cannot have images added".into(),
            ));
        }
        if modality == ProductModality::Unique
            && cmd.representation_kind != ImageRepresentationKind::Real
        {
            return Err(CatalogError::InvalidInput(
                "UNIQUE products require REAL photographs (DOM-03)".into(),
            ));
        }

        let existing_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM product_images WHERE product_id = $1")
                .bind(product_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_db_err)?;

        if existing_count >= 6 {
            return Err(CatalogError::Conflict(
                "product already has the maximum of 6 images (DOM-03)".into(),
            ));
        }

        let is_primary = existing_count == 0 || cmd.make_primary;
        if is_primary && existing_count > 0 {
            sqlx::query(
                "UPDATE product_images SET is_primary = FALSE
                 WHERE product_id = $1 AND is_primary = TRUE",
            )
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        let image_id = Uuid::new_v4();
        let position = i32::try_from(existing_count)
            .map_err(|_| CatalogError::Internal("image count overflow".into()))?;

        let inserted = sqlx::query(
            "INSERT INTO product_images (
                id, product_id, storage_key, position, is_primary,
                representation_kind, alt_text, width_px, height_px
             )
             VALUES ($1, $2, $3, $4, $5, $6::image_representation_kind, $7, $8, $9)
             RETURNING id, product_id, storage_key, position, is_primary,
                       representation_kind::text AS representation_kind,
                       alt_text, width_px, height_px, created_at",
        )
        .bind(image_id)
        .bind(product_id)
        .bind(cmd.storage_key)
        .bind(position)
        .bind(is_primary)
        .bind(cmd.representation_kind.as_str())
        .bind(cmd.alt_text.trim())
        .bind(cmd.width_px)
        .bind(cmd.height_px)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        sqlx::query("UPDATE products SET updated_at = NOW() WHERE id = $1")
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;

        map_product_image_row(&inserted)
    }

    async fn replace_product_image(
        &self,
        product_id: Uuid,
        image_id: Uuid,
        cmd: &ReplaceProductImageCommand,
    ) -> Result<(ProductImage, Uuid), CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let row = sqlx::query(
            "SELECT modality::text AS modality, status::text AS status
             FROM products WHERE id = $1 FOR UPDATE",
        )
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;

        let modality =
            ProductModality::parse(&row.try_get::<String, _>("modality").map_err(map_db_err)?)?;
        let status =
            ProductStatus::parse(&row.try_get::<String, _>("status").map_err(map_db_err)?)?;

        if status == ProductStatus::Archived {
            return Err(CatalogError::Conflict(
                "archived product cannot have images replaced".into(),
            ));
        }
        if modality == ProductModality::Unique
            && cmd.representation_kind != ImageRepresentationKind::Real
        {
            return Err(CatalogError::InvalidInput(
                "UNIQUE products require REAL photographs (DOM-03)".into(),
            ));
        }

        let old_storage_key: Uuid = sqlx::query_scalar(
            "SELECT storage_key FROM product_images WHERE id = $1 AND product_id = $2",
        )
        .bind(image_id)
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| CatalogError::NotFound("product image not found".into()))?;

        let updated = sqlx::query(
            "UPDATE product_images
             SET storage_key = $1,
                 representation_kind = $2::image_representation_kind,
                 alt_text = $3,
                 width_px = $4,
                 height_px = $5
             WHERE id = $6 AND product_id = $7
             RETURNING id, product_id, storage_key, position, is_primary,
                       representation_kind::text AS representation_kind,
                       alt_text, width_px, height_px, created_at",
        )
        .bind(cmd.storage_key)
        .bind(cmd.representation_kind.as_str())
        .bind(cmd.alt_text.trim())
        .bind(cmd.width_px)
        .bind(cmd.height_px)
        .bind(image_id)
        .bind(product_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        sqlx::query("UPDATE products SET updated_at = NOW() WHERE id = $1")
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;

        Ok((map_product_image_row(&updated)?, old_storage_key))
    }

    async fn reorder_product_images(
        &self,
        product_id: Uuid,
        ordered_image_ids: &[Uuid],
        primary_image_id: Option<Uuid>,
    ) -> Result<Vec<ProductImage>, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let status_raw: String =
            sqlx::query_scalar("SELECT status::text FROM products WHERE id = $1 FOR UPDATE")
                .bind(product_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_db_err)?
                .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;

        if ProductStatus::parse(&status_raw)? == ProductStatus::Archived {
            return Err(CatalogError::Conflict(
                "archived product images cannot be modified".into(),
            ));
        }

        let current_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM product_images WHERE product_id = $1 ORDER BY position ASC",
        )
        .bind(product_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;

        if ordered_image_ids.len() != current_ids.len() {
            return Err(CatalogError::InvalidInput(
                "image_ids must include every existing image of the product exactly once".into(),
            ));
        }

        let mut seen = std::collections::HashSet::with_capacity(ordered_image_ids.len());
        for id in ordered_image_ids {
            if !seen.insert(*id) || !current_ids.contains(id) {
                return Err(CatalogError::InvalidInput(
                    "image_ids must be an exact permutation of the product images".into(),
                ));
            }
        }

        if let Some(pid) = primary_image_id
            && !seen.contains(&pid)
        {
            return Err(CatalogError::InvalidInput(
                "primary_image_id must belong to this product".into(),
            ));
        }

        for (idx, image_id) in ordered_image_ids.iter().enumerate() {
            let pos = i32::try_from(idx)
                .map_err(|_| CatalogError::Internal("image position overflow".into()))?;
            sqlx::query(
                "UPDATE product_images SET position = $1 WHERE id = $2 AND product_id = $3",
            )
            .bind(pos)
            .bind(image_id)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        if let Some(pid) = primary_image_id {
            sqlx::query(
                "UPDATE product_images SET is_primary = FALSE
                 WHERE product_id = $1 AND is_primary = TRUE",
            )
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
            sqlx::query(
                "UPDATE product_images SET is_primary = TRUE
                 WHERE id = $1 AND product_id = $2",
            )
            .bind(pid)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        sqlx::query("UPDATE products SET updated_at = NOW() WHERE id = $1")
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        let rows = sqlx::query(
            "SELECT id, product_id, storage_key, position, is_primary,
                    representation_kind::text AS representation_kind,
                    alt_text, width_px, height_px, created_at
             FROM product_images
             WHERE product_id = $1
             ORDER BY position ASC, created_at ASC",
        )
        .bind(product_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;

        rows.iter().map(map_product_image_row).collect()
    }

    async fn delete_product_image(
        &self,
        product_id: Uuid,
        image_id: Uuid,
    ) -> Result<Uuid, CatalogError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let status_raw: String =
            sqlx::query_scalar("SELECT status::text FROM products WHERE id = $1 FOR UPDATE")
                .bind(product_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_db_err)?
                .ok_or_else(|| CatalogError::NotFound("product not found".into()))?;
        let status = ProductStatus::parse(&status_raw)?;

        if status == ProductStatus::Archived {
            return Err(CatalogError::Conflict(
                "archived product images cannot be deleted".into(),
            ));
        }

        let current_rows = sqlx::query(
            "SELECT id, storage_key, is_primary
             FROM product_images
             WHERE product_id = $1
             ORDER BY position ASC, created_at ASC",
        )
        .bind(product_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let target = current_rows
            .iter()
            .find(|r| r.try_get::<Uuid, _>("id").ok() == Some(image_id))
            .ok_or_else(|| CatalogError::NotFound("product image not found".into()))?;

        if status == ProductStatus::Active && current_rows.len() <= 1 {
            return Err(CatalogError::Conflict(
                "ACTIVE product must retain at least 1 photograph (DOM-03)".into(),
            ));
        }

        let removed_key: Uuid = target.try_get("storage_key").map_err(map_db_err)?;
        let was_primary: bool = target.try_get("is_primary").map_err(map_db_err)?;

        sqlx::query("DELETE FROM product_images WHERE id = $1 AND product_id = $2")
            .bind(image_id)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        let remaining: Vec<Uuid> = current_rows
            .iter()
            .filter_map(|r| r.try_get::<Uuid, _>("id").ok())
            .filter(|id| *id != image_id)
            .collect();

        for (idx, rem_id) in remaining.iter().enumerate() {
            let pos = i32::try_from(idx)
                .map_err(|_| CatalogError::Internal("image position overflow".into()))?;
            sqlx::query(
                "UPDATE product_images SET position = $1 WHERE id = $2 AND product_id = $3",
            )
            .bind(pos)
            .bind(rem_id)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        if was_primary && let Some(new_primary_id) = remaining.first() {
            sqlx::query(
                "UPDATE product_images SET is_primary = TRUE
                 WHERE id = $1 AND product_id = $2",
            )
            .bind(new_primary_id)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        sqlx::query("UPDATE products SET updated_at = NOW() WHERE id = $1")
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;

        Ok(removed_key)
    }
}

const PRODUCT_SELECT_BASE: &str = "
    SELECT p.id, p.sku, p.slug, p.commercial_name, p.description,
           p.modality::text AS modality, p.status::text AS status,
           p.has_ever_been_activated,
           p.family_id, p.genus_id, p.species_id,
           f.name AS family_name, g.name AS genus_name, s.name AS species_name,
           p.cultivar, p.hybrid,
           p.variegation::text AS variegation, p.cristation::text AS cristation,
           p.light_care, p.watering_care,
           p.price_regular, p.price_promo, p.promo_starts_at, p.promo_ends_at,
           p.cost_price,
           p.weight_grams, p.length_cm, p.width_cm, p.height_cm,
           p.created_at, p.updated_at
    FROM products p
    LEFT JOIN families f ON f.id = p.family_id
    LEFT JOIN genera g ON g.id = p.genus_id
    LEFT JOIN species s ON s.id = p.species_id
";

fn apply_admin_filters(qb: &mut QueryBuilder<Postgres>, filter: &AdminProductFilter) {
    if let Some(status) = filter.status {
        qb.push(" AND p.status = ");
        qb.push_bind(status.as_str().to_string());
        qb.push("::product_status");
    }
    if let Some(modality) = filter.modality {
        qb.push(" AND p.modality = ");
        qb.push_bind(modality.as_str().to_string());
        qb.push("::product_modality");
    }
    if let Some(q) = filter
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let pattern = format!("%{q}%");
        qb.push(" AND (p.commercial_name ILIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" OR p.sku ILIKE ");
        qb.push_bind(pattern);
        qb.push(")");
    }
}

fn apply_public_filters(qb: &mut QueryBuilder<Postgres>, filter: &PublicProductFilter) {
    if let Some(family_id) = filter.family_id {
        qb.push(" AND p.family_id = ");
        qb.push_bind(family_id);
    }
    if let Some(genus_id) = filter.genus_id {
        qb.push(" AND p.genus_id = ");
        qb.push_bind(genus_id);
    }
    if let Some(species_id) = filter.species_id {
        qb.push(" AND p.species_id = ");
        qb.push_bind(species_id);
    }
    if let Some(cultivar) = filter
        .cultivar
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        qb.push(" AND p.cultivar ILIKE ");
        qb.push_bind(format!("%{cultivar}%"));
    }
    if let Some(hybrid) = filter
        .hybrid
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        qb.push(" AND p.hybrid ILIKE ");
        qb.push_bind(format!("%{hybrid}%"));
    }
    if let Some(variegation) = filter.variegation {
        qb.push(" AND p.variegation = ");
        qb.push_bind(variegation.as_str().to_string());
        qb.push("::tri_state_flag");
    }
    if let Some(cristation) = filter.cristation {
        qb.push(" AND p.cristation = ");
        qb.push_bind(cristation.as_str().to_string());
        qb.push("::tri_state_flag");
    }
    if let Some(modality) = filter.modality {
        qb.push(" AND p.modality = ");
        qb.push_bind(modality.as_str().to_string());
        qb.push("::product_modality");
    }
    if let Some(q) = filter
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let pattern = format!("%{q}%");
        qb.push(" AND (p.commercial_name ILIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" OR p.sku ILIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" OR p.cultivar ILIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" OR p.hybrid ILIKE ");
        qb.push_bind(pattern);
        qb.push(")");
    }
    if filter.available_only {
        qb.push(
            " AND (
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
            )",
        );
    }
}

async fn validate_taxonomy_hierarchy_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    family_id: Option<Uuid>,
    genus_id: Option<Uuid>,
    species_id: Option<Uuid>,
) -> Result<(), CatalogError> {
    if let Some(gid) = genus_id {
        let genus_family: Option<Uuid> =
            sqlx::query_scalar("SELECT family_id FROM genera WHERE id = $1")
                .bind(gid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(map_db_err)?;
        let Some(actual_family_id) = genus_family else {
            return Err(CatalogError::NotFound("genus not found".into()));
        };
        if family_id.is_some_and(|fid| fid != actual_family_id) {
            return Err(CatalogError::InvalidInput(
                "genus does not belong to the specified family".into(),
            ));
        }
    } else if let Some(fid) = family_id {
        let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM families WHERE id = $1")
            .bind(fid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(map_db_err)?;
        if exists.is_none() {
            return Err(CatalogError::NotFound("family not found".into()));
        }
    }

    if let Some(sid) = species_id {
        let species_genus: Option<Uuid> =
            sqlx::query_scalar("SELECT genus_id FROM species WHERE id = $1")
                .bind(sid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(map_db_err)?;
        let Some(actual_genus_id) = species_genus else {
            return Err(CatalogError::NotFound("species not found".into()));
        };
        if genus_id != Some(actual_genus_id) {
            return Err(CatalogError::InvalidInput(
                "species does not belong to the specified genus".into(),
            ));
        }
    }

    Ok(())
}

async fn record_price_audit_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    actor_id: Uuid,
    product_id: Uuid,
    previous: Option<&ProductPrice>,
    current: &ProductPrice,
    request_id: Option<String>,
) -> Result<(), CatalogError> {
    let audit_entry = AuditEntry::new(
        AuditActor::User(actor_id),
        "PRODUCT_PRICE_CHANGED",
        "product",
        product_id.to_string(),
    )
    .map_err(|e| CatalogError::Internal(e.to_string()))?
    .with_request_id(request_id)
    .with_metadata(json!({
        "previous_regular": previous.and_then(|p| p.regular).map(Money::to_brl_string),
        "new_regular": current.regular.map(Money::to_brl_string),
        "previous_promo": previous.and_then(|p| p.promo).map(Money::to_brl_string),
        "new_promo": current.promo.map(Money::to_brl_string),
        "promo_starts_at": current.promo_starts_at,
        "promo_ends_at": current.promo_ends_at,
    }))
    .map_err(|e| CatalogError::Internal(e.to_string()))?;

    PgBusinessAuditWriter::record_in_tx(tx, &audit_entry)
        .await
        .map_err(|e| CatalogError::Internal(e.to_string()))?;
    Ok(())
}

async fn fetch_product_for_update_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    product_id: Uuid,
) -> Result<Option<Product>, CatalogError> {
    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM products WHERE id = $1 FOR UPDATE")
            .bind(product_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(map_db_err)?;

    if exists.is_none() {
        return Ok(None);
    }
    fetch_product_in_tx(tx, product_id).await
}

async fn fetch_product_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    product_id: Uuid,
) -> Result<Option<Product>, CatalogError> {
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(PRODUCT_SELECT_BASE);
    qb.push(" WHERE p.id = ");
    qb.push_bind(product_id);
    let row = qb
        .build()
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_db_err)?;

    let Some(row) = row else {
        return Ok(None);
    };

    let images = sqlx::query(
        "SELECT id, product_id, storage_key, position, is_primary,
                representation_kind::text AS representation_kind, alt_text, width_px, height_px
         FROM product_images
         WHERE product_id = $1
         ORDER BY is_primary DESC, position ASC, id ASC",
    )
    .bind(product_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let components = sqlx::query(
        "SELECT kc.component_id, kc.quantity,
                c.sku AS component_sku, c.commercial_name AS component_name,
                c.modality::text AS component_modality
         FROM kit_components kc
         INNER JOIN products c ON c.id = kc.component_id
         WHERE kc.kit_id = $1
         ORDER BY c.commercial_name ASC",
    )
    .bind(product_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let mapped_images = images
        .into_iter()
        .map(map_image_row)
        .collect::<Result<Vec<_>, _>>()?;
    let mapped_components = components
        .into_iter()
        .map(map_component_row)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Some(map_product_row(
        row,
        mapped_images,
        mapped_components,
    )?))
}

async fn hydrate_products_on_pool(
    pool: &PgPool,
    rows: Vec<sqlx::postgres::PgRow>,
) -> Result<Vec<Product>, CatalogError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let ids: Vec<Uuid> = rows
        .iter()
        .map(|r| r.try_get("id"))
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_err)?;

    let image_rows = sqlx::query(
        "SELECT id, product_id, storage_key, position, is_primary,
                representation_kind::text AS representation_kind, alt_text, width_px, height_px
         FROM product_images
         WHERE product_id = ANY($1)
         ORDER BY is_primary DESC, position ASC, id ASC",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(map_db_err)?;

    let mut images_by_product: HashMap<Uuid, Vec<ProductImage>> = HashMap::new();
    for r in image_rows {
        let img = map_image_row(r)?;
        images_by_product
            .entry(img.product_id)
            .or_default()
            .push(img);
    }

    let comp_rows = sqlx::query(
        "SELECT kc.kit_id, kc.component_id, kc.quantity,
                c.sku AS component_sku, c.commercial_name AS component_name,
                c.modality::text AS component_modality
         FROM kit_components kc
         INNER JOIN products c ON c.id = kc.component_id
         WHERE kc.kit_id = ANY($1)
         ORDER BY c.commercial_name ASC",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(map_db_err)?;

    let mut comps_by_kit: HashMap<Uuid, Vec<KitComponent>> = HashMap::new();
    for r in comp_rows {
        let kit_id: Uuid = r.try_get("kit_id").map_err(map_db_err)?;
        let comp = map_component_row(r)?;
        comps_by_kit.entry(kit_id).or_default().push(comp);
    }

    rows.into_iter()
        .map(|row| {
            let id: Uuid = row.try_get("id").map_err(map_db_err)?;
            let imgs = images_by_product.remove(&id).unwrap_or_default();
            let comps = comps_by_kit.remove(&id).unwrap_or_default();
            map_product_row(row, imgs, comps)
        })
        .collect()
}

fn map_image_row(row: sqlx::postgres::PgRow) -> Result<ProductImage, CatalogError> {
    let kind_raw: String = row.try_get("representation_kind").map_err(map_db_err)?;
    Ok(ProductImage {
        id: row.try_get("id").map_err(map_db_err)?,
        product_id: row.try_get("product_id").map_err(map_db_err)?,
        storage_key: row.try_get("storage_key").map_err(map_db_err)?,
        position: row.try_get("position").map_err(map_db_err)?,
        is_primary: row.try_get("is_primary").map_err(map_db_err)?,
        representation_kind: ImageRepresentationKind::parse(&kind_raw)?,
        alt_text: row.try_get("alt_text").map_err(map_db_err)?,
        width_px: row.try_get("width_px").map_err(map_db_err)?,
        height_px: row.try_get("height_px").map_err(map_db_err)?,
    })
}

fn map_component_row(row: sqlx::postgres::PgRow) -> Result<KitComponent, CatalogError> {
    let mod_raw: String = row.try_get("component_modality").map_err(map_db_err)?;
    Ok(KitComponent {
        component_id: row.try_get("component_id").map_err(map_db_err)?,
        component_sku: row.try_get("component_sku").map_err(map_db_err)?,
        component_name: row.try_get("component_name").map_err(map_db_err)?,
        component_modality: ProductModality::parse(&mod_raw)?,
        quantity: row.try_get("quantity").map_err(map_db_err)?,
    })
}

fn map_product_image_row(row: &sqlx::postgres::PgRow) -> Result<ProductImage, CatalogError> {
    let kind_raw: String = row.try_get("representation_kind").map_err(map_db_err)?;
    Ok(ProductImage {
        id: row.try_get("id").map_err(map_db_err)?,
        product_id: row.try_get("product_id").map_err(map_db_err)?,
        storage_key: row.try_get("storage_key").map_err(map_db_err)?,
        position: row.try_get("position").map_err(map_db_err)?,
        is_primary: row.try_get("is_primary").map_err(map_db_err)?,
        representation_kind: ImageRepresentationKind::parse(&kind_raw)?,
        alt_text: row.try_get("alt_text").map_err(map_db_err)?,
        width_px: row.try_get("width_px").map_err(map_db_err)?,
        height_px: row.try_get("height_px").map_err(map_db_err)?,
    })
}

fn map_product_row(
    row: sqlx::postgres::PgRow,
    images: Vec<ProductImage>,
    kit_components: Vec<KitComponent>,
) -> Result<Product, CatalogError> {
    let sku_raw: String = row.try_get("sku").map_err(map_db_err)?;
    let slug_raw: String = row.try_get("slug").map_err(map_db_err)?;
    let mod_raw: String = row.try_get("modality").map_err(map_db_err)?;
    let status_raw: String = row.try_get("status").map_err(map_db_err)?;
    let var_raw: String = row.try_get("variegation").map_err(map_db_err)?;
    let cris_raw: String = row.try_get("cristation").map_err(map_db_err)?;

    let regular_dec: Option<Decimal> = row.try_get("price_regular").map_err(map_db_err)?;
    let promo_dec: Option<Decimal> = row.try_get("price_promo").map_err(map_db_err)?;
    let cost_dec: Option<Decimal> = row.try_get("cost_price").map_err(map_db_err)?;

    let regular = regular_dec.map(Money::from_decimal_positive).transpose()?;
    let promo = promo_dec.map(Money::from_decimal_positive).transpose()?;
    let cost_price = cost_dec.map(Money::from_decimal_non_negative).transpose()?;

    Ok(Product {
        id: row.try_get("id").map_err(map_db_err)?,
        sku: Sku::parse(&sku_raw)?,
        slug: Slug::parse(&slug_raw)?,
        commercial_name: row.try_get("commercial_name").map_err(map_db_err)?,
        description: row.try_get("description").map_err(map_db_err)?,
        modality: ProductModality::parse(&mod_raw)?,
        status: ProductStatus::parse(&status_raw)?,
        has_ever_been_activated: row.try_get("has_ever_been_activated").map_err(map_db_err)?,
        family_id: row.try_get("family_id").map_err(map_db_err)?,
        genus_id: row.try_get("genus_id").map_err(map_db_err)?,
        species_id: row.try_get("species_id").map_err(map_db_err)?,
        family_name: row.try_get("family_name").map_err(map_db_err)?,
        genus_name: row.try_get("genus_name").map_err(map_db_err)?,
        species_name: row.try_get("species_name").map_err(map_db_err)?,
        cultivar: row.try_get("cultivar").map_err(map_db_err)?,
        hybrid: row.try_get("hybrid").map_err(map_db_err)?,
        variegation: TriStateFlag::parse(&var_raw)?,
        cristation: TriStateFlag::parse(&cris_raw)?,
        light_care: row.try_get("light_care").map_err(map_db_err)?,
        watering_care: row.try_get("watering_care").map_err(map_db_err)?,
        price: ProductPrice {
            regular,
            promo,
            promo_starts_at: row
                .try_get::<Option<DateTime<Utc>>, _>("promo_starts_at")
                .map_err(map_db_err)?,
            promo_ends_at: row
                .try_get::<Option<DateTime<Utc>>, _>("promo_ends_at")
                .map_err(map_db_err)?,
        },
        cost_price,
        weight_grams: row.try_get("weight_grams").map_err(map_db_err)?,
        length_cm: row.try_get("length_cm").map_err(map_db_err)?,
        width_cm: row.try_get("width_cm").map_err(map_db_err)?,
        height_cm: row.try_get("height_cm").map_err(map_db_err)?,
        images,
        kit_components,
        created_at: row.try_get("created_at").map_err(map_db_err)?,
        updated_at: row.try_get("updated_at").map_err(map_db_err)?,
    })
}

fn clean_opt(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn map_db_err(err: sqlx::Error) -> CatalogError {
    if let Some(db_err) = err.as_database_error()
        && db_err.code().as_deref() == Some("23505")
    {
        return CatalogError::Conflict(
            "unique constraint violated (duplicate sku, slug, or taxonomy entry)".into(),
        );
    }
    CatalogError::Internal(err.to_string())
}
