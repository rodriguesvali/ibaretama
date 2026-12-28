use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::catalog::domain::{
    money::{Money, ProductPrice},
    product::ProductModality,
};
use crate::checkout::{
    application::ports::{
        AddCartItemCommand, CartMaintenanceOutcome, CartMergeOutcome, CartOwner, CartRepository,
        CartView, UpdateCartItemCommand,
    },
    domain::{
        CheckoutError,
        cart::{
            CART_INACTIVITY_TTL_DAYS, CART_PURGE_GRACE_DAYS, CartItemRecord, CartKitComponentView,
            CartStatus, CurrentProductOffer, EvaluatedCart, SeenOffer,
            compute_kit_composition_hash, evaluate_cart_state, plan_cart_merge,
            validate_cart_mutation_demand,
        },
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct PgCartRepository {
    pool: PgPool,
}

impl PgCartRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct CartHeaderRow {
    id: Uuid,
    status: CartStatus,
    version: i64,
    expires_at: DateTime<Utc>,
}

fn map_db_err(err: sqlx::Error) -> CheckoutError {
    CheckoutError::Internal(err.to_string())
}

fn empty_cart_view() -> CartView {
    CartView {
        cart_id: None,
        status: CartStatus::Active,
        version: 0,
        expires_at: None,
        evaluated: EvaluatedCart {
            items: Vec::new(),
            divergences: Vec::new(),
            subtotal: Decimal::ZERO,
            total_units: 0,
            has_blocking_divergences: false,
            requires_acceptance: false,
        },
        new_anonymous_token: None,
    }
}

async fn find_active_cart_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    owner: &CartOwner,
    for_update: bool,
) -> Result<Option<CartHeaderRow>, CheckoutError> {
    let row = match owner {
        CartOwner::Customer(customer_id) => {
            let sql = if for_update {
                "SELECT id, status::text AS status, version, expires_at
                 FROM carts
                 WHERE customer_id = $1 AND status = 'ACTIVE'::cart_status
                 FOR UPDATE"
            } else {
                "SELECT id, status::text AS status, version, expires_at
                 FROM carts
                 WHERE customer_id = $1 AND status = 'ACTIVE'::cart_status"
            };
            sqlx::query(sql)
                .bind(customer_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(map_db_err)?
        }
        CartOwner::AnonymousTokenHash(hash) => {
            let sql = if for_update {
                "SELECT id, status::text AS status, version, expires_at
                 FROM carts
                 WHERE anonymous_token_hash = $1 AND status = 'ACTIVE'::cart_status
                 FOR UPDATE"
            } else {
                "SELECT id, status::text AS status, version, expires_at
                 FROM carts
                 WHERE anonymous_token_hash = $1 AND status = 'ACTIVE'::cart_status"
            };
            sqlx::query(sql)
                .bind(hash)
                .fetch_optional(&mut **tx)
                .await
                .map_err(map_db_err)?
        }
        CartOwner::AnonymousNew => None,
    };

    let Some(row) = row else {
        return Ok(None);
    };

    let status_str: String = row.try_get("status").map_err(map_db_err)?;
    Ok(Some(CartHeaderRow {
        id: row.try_get("id").map_err(map_db_err)?,
        status: CartStatus::parse(&status_str)?,
        version: row.try_get("version").map_err(map_db_err)?,
        expires_at: row.try_get("expires_at").map_err(map_db_err)?,
    }))
}

async fn load_cart_items_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    cart_id: Uuid,
) -> Result<Vec<CartItemRecord>, CheckoutError> {
    let rows = sqlx::query(
        "SELECT id, cart_id, product_id, quantity,
                seen_unit_price, seen_promo_applied, seen_promo_ends_at,
                seen_kit_composition_hash, origin_stand_id, created_at, updated_at
         FROM cart_items
         WHERE cart_id = $1
         ORDER BY created_at ASC, id ASC",
    )
    .bind(cart_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(CartItemRecord {
            id: row.try_get("id").map_err(map_db_err)?,
            cart_id: row.try_get("cart_id").map_err(map_db_err)?,
            product_id: row.try_get("product_id").map_err(map_db_err)?,
            quantity: row.try_get("quantity").map_err(map_db_err)?,
            seen_offer: SeenOffer {
                unit_price: row.try_get("seen_unit_price").map_err(map_db_err)?,
                promo_applied: row.try_get("seen_promo_applied").map_err(map_db_err)?,
                promo_ends_at: row.try_get("seen_promo_ends_at").map_err(map_db_err)?,
                kit_composition_hash: row
                    .try_get("seen_kit_composition_hash")
                    .map_err(map_db_err)?,
            },
            origin_stand_id: row.try_get("origin_stand_id").map_err(map_db_err)?,
            created_at: row.try_get("created_at").map_err(map_db_err)?,
            updated_at: row.try_get("updated_at").map_err(map_db_err)?,
        });
    }

    Ok(items)
}

async fn load_live_offers_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    product_ids: &[Uuid],
    now: DateTime<Utc>,
) -> Result<(HashMap<Uuid, CurrentProductOffer>, HashMap<Uuid, i32>), CheckoutError> {
    if product_ids.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }

    let unique_ids: Vec<Uuid> = product_ids
        .iter()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let prod_rows = sqlx::query(
        "SELECT p.id, p.sku, p.slug, p.commercial_name,
                p.modality::text AS modality, p.status::text AS status,
                p.price_regular, p.price_promo, p.promo_starts_at, p.promo_ends_at,
                COALESCE(i.physical_qty - i.reserved_qty - i.sold_qty, 0) AS available_qty,
                img.storage_key AS primary_image_storage_key
         FROM products p
         LEFT JOIN inventories i ON i.product_id = p.id
         LEFT JOIN product_images img ON img.product_id = p.id AND img.is_primary = TRUE
         WHERE p.id = ANY($1)",
    )
    .bind(&unique_ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_db_err)?;

    let mut offers: HashMap<Uuid, CurrentProductOffer> = HashMap::with_capacity(prod_rows.len());
    let mut single_avail: HashMap<Uuid, i32> = HashMap::new();
    let mut kit_ids: Vec<Uuid> = Vec::new();

    for row in prod_rows {
        let id: Uuid = row.try_get("id").map_err(map_db_err)?;
        let modality_str: String = row.try_get("modality").map_err(map_db_err)?;
        let modality = ProductModality::parse(&modality_str)
            .map_err(|e| CheckoutError::Internal(e.to_string()))?;
        let status_str: String = row.try_get("status").map_err(map_db_err)?;
        let is_active = status_str == "ACTIVE";

        let price_regular: Option<Decimal> = row.try_get("price_regular").map_err(map_db_err)?;
        let price_promo: Option<Decimal> = row.try_get("price_promo").map_err(map_db_err)?;
        let promo_starts_at: Option<DateTime<Utc>> =
            row.try_get("promo_starts_at").map_err(map_db_err)?;
        let promo_ends_at: Option<DateTime<Utc>> =
            row.try_get("promo_ends_at").map_err(map_db_err)?;

        let product_price = ProductPrice {
            regular: price_regular.and_then(|d| Money::from_decimal_positive(d).ok()),
            promo: price_promo.and_then(|d| Money::from_decimal_positive(d).ok()),
            promo_starts_at,
            promo_ends_at,
        };
        let promo_applied = product_price.is_promo_active(now);
        let current_unit_price = if promo_applied {
            product_price.promo.map(Money::as_decimal)
        } else {
            product_price.regular.map(Money::as_decimal)
        };

        let avail: i32 = row.try_get("available_qty").map_err(map_db_err)?;
        if modality != ProductModality::Kit {
            single_avail.insert(id, avail.max(0));
        } else {
            kit_ids.push(id);
        }

        offers.insert(
            id,
            CurrentProductOffer {
                product_id: id,
                sku: row.try_get("sku").map_err(map_db_err)?,
                slug: row.try_get("slug").map_err(map_db_err)?,
                commercial_name: row.try_get("commercial_name").map_err(map_db_err)?,
                modality,
                is_active,
                current_unit_price,
                promo_applied,
                promo_ends_at: if promo_applied { promo_ends_at } else { None },
                kit_composition_hash: None,
                kit_components: Vec::new(),
                single_available_qty: avail.max(0),
                primary_image_storage_key: row
                    .try_get("primary_image_storage_key")
                    .map_err(map_db_err)?,
            },
        );
    }

    if !kit_ids.is_empty() {
        let comp_rows = sqlx::query(
            "SELECT kc.kit_id, kc.component_id, kc.quantity,
                    cp.sku, cp.commercial_name,
                    cp.modality::text AS modality, cp.status::text AS status,
                    COALESCE(ci.physical_qty - ci.reserved_qty - ci.sold_qty, 0) AS available_qty
             FROM kit_components kc
             INNER JOIN products cp ON cp.id = kc.component_id
             LEFT JOIN inventories ci ON ci.product_id = cp.id
             WHERE kc.kit_id = ANY($1)
             ORDER BY kc.component_id ASC",
        )
        .bind(&kit_ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(map_db_err)?;

        let mut pairs_by_kit: HashMap<Uuid, Vec<(Uuid, i32)>> = HashMap::new();
        for row in comp_rows {
            let kit_id: Uuid = row.try_get("kit_id").map_err(map_db_err)?;
            let comp_id: Uuid = row.try_get("component_id").map_err(map_db_err)?;
            let qty: i32 = row.try_get("quantity").map_err(map_db_err)?;
            let comp_mod_str: String = row.try_get("modality").map_err(map_db_err)?;
            let comp_mod = ProductModality::parse(&comp_mod_str)
                .map_err(|e| CheckoutError::Internal(e.to_string()))?;
            let comp_status: String = row.try_get("status").map_err(map_db_err)?;
            let comp_avail: i32 = row.try_get("available_qty").map_err(map_db_err)?;

            single_avail.insert(comp_id, comp_avail.max(0));
            pairs_by_kit.entry(kit_id).or_default().push((comp_id, qty));

            if let Some(offer) = offers.get_mut(&kit_id) {
                offer.kit_components.push(CartKitComponentView {
                    component_id: comp_id,
                    sku: row.try_get("sku").map_err(map_db_err)?,
                    commercial_name: row.try_get("commercial_name").map_err(map_db_err)?,
                    modality: comp_mod,
                    quantity: qty,
                    is_active: comp_status == "ACTIVE",
                    available_qty: comp_avail.max(0),
                });
            }
        }

        for kit_id in kit_ids {
            if let Some(offer) = offers.get_mut(&kit_id) {
                let pairs = pairs_by_kit.get(&kit_id).map(Vec::as_slice).unwrap_or(&[]);
                offer.kit_composition_hash = Some(compute_kit_composition_hash(pairs));
            }
        }
    }

    Ok((offers, single_avail))
}

fn check_expected_version(
    current_version: i64,
    expected_version: Option<i64>,
) -> Result<(), CheckoutError> {
    if let Some(expected) = expected_version
        && expected != current_version
    {
        return Err(CheckoutError::Conflict(format!(
            "cart version conflict: expected {expected}, current is {current_version}"
        )));
    }
    Ok(())
}

async fn touch_cart_version_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    cart_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(i64, DateTime<Utc>), CheckoutError> {
    let next_expires = now + Duration::days(CART_INACTIVITY_TTL_DAYS);
    let row = sqlx::query(
        "UPDATE carts
         SET version = version + 1,
             last_activity_at = $1,
             expires_at = $2,
             updated_at = $1
         WHERE id = $3
         RETURNING version, expires_at",
    )
    .bind(now)
    .bind(next_expires)
    .bind(cart_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(map_db_err)?;

    Ok((
        row.try_get("version").map_err(map_db_err)?,
        row.try_get("expires_at").map_err(map_db_err)?,
    ))
}

async fn build_view_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    cart_id: Uuid,
    status: CartStatus,
    version: i64,
    expires_at: DateTime<Utc>,
    now: DateTime<Utc>,
    new_anonymous_token: Option<String>,
) -> Result<CartView, CheckoutError> {
    let items = load_cart_items_in_tx(tx, cart_id).await?;
    let ids: Vec<Uuid> = items.iter().map(|i| i.product_id).collect();
    let (offers, single_avail) = load_live_offers_in_tx(tx, &ids, now).await?;
    let evaluated = evaluate_cart_state(&items, &offers, &single_avail);

    Ok(CartView {
        cart_id: Some(cart_id),
        status,
        version,
        expires_at: Some(expires_at),
        evaluated,
        new_anonymous_token,
    })
}

impl CartRepository for PgCartRepository {
    async fn get_active_cart(
        &self,
        owner: &CartOwner,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let Some(cart) = find_active_cart_in_tx(&mut tx, owner, false).await? else {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(empty_cart_view());
        };

        // Respect inactivity expiration transparently if worker hasn't run yet (COM-02).
        if cart.expires_at <= now {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(empty_cart_view());
        }

        // COM-01: Read NEVER updates seen_unit_price / seen_promo / seen_kit_composition_hash!
        let view = build_view_in_tx(
            &mut tx,
            cart.id,
            cart.status,
            cart.version,
            cart.expires_at,
            now,
            None,
        )
        .await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(view)
    }

    async fn add_item(
        &self,
        cmd: &AddCartItemCommand,
        generated_token: Option<(&str, &str)>,
    ) -> Result<CartView, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let existing_cart = find_active_cart_in_tx(&mut tx, &cmd.owner, true).await?;

        // Expire stale cart on the fly if already past 30-day TTL before creating a new one
        let active_cart = match existing_cart {
            Some(c) if c.expires_at <= cmd.now => {
                sqlx::query(
                    "UPDATE carts
                     SET status = 'EXPIRED'::cart_status,
                         expire_reason = 'INACTIVITY'::cart_expire_reason,
                         anonymous_token_hash = NULL,
                         version = version + 1,
                         updated_at = $1
                     WHERE id = $2",
                )
                .bind(cmd.now)
                .bind(c.id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;
                None
            }
            other => other,
        };

        if let Some(ref c) = active_cart {
            check_expected_version(c.version, cmd.expected_version)?;
        }

        let existing_items = match active_cart {
            Some(ref c) => load_cart_items_in_tx(&mut tx, c.id).await?,
            None => Vec::new(),
        };

        let mut product_ids: Vec<Uuid> = existing_items.iter().map(|i| i.product_id).collect();
        product_ids.push(cmd.product_id);
        let (offers, single_avail) = load_live_offers_in_tx(&mut tx, &product_ids, cmd.now).await?;

        let existing_qty = existing_items
            .iter()
            .find(|i| i.product_id == cmd.product_id)
            .map(|i| i.quantity)
            .unwrap_or(0);
        let target_new_qty = existing_qty
            .checked_add(cmd.quantity)
            .ok_or_else(|| CheckoutError::InvalidInput("cart quantity overflow".into()))?;

        let mut resulting_pairs: Vec<(Uuid, i32)> = existing_items
            .iter()
            .filter(|i| i.product_id != cmd.product_id)
            .map(|i| (i.product_id, i.quantity))
            .collect();
        resulting_pairs.push((cmd.product_id, target_new_qty));

        validate_cart_mutation_demand(
            cmd.product_id,
            target_new_qty,
            &resulting_pairs,
            &offers,
            &single_avail,
        )?;

        let target_offer = &offers[&cmd.product_id];
        let target_price = target_offer.current_unit_price.ok_or_else(|| {
            CheckoutError::Conflict("product has no valid effective price".into())
        })?;

        let cart_was_just_created = active_cart.is_none();
        let (cart_id, new_raw_token) = if let Some(c) = active_cart {
            (c.id, None)
        } else {
            let new_id = Uuid::new_v4();
            let expires_at = cmd.now + Duration::days(CART_INACTIVITY_TTL_DAYS);
            match &cmd.owner {
                CartOwner::Customer(customer_id) => {
                    sqlx::query(
                        "INSERT INTO carts (id, customer_id, status, version, last_activity_at, expires_at, created_at, updated_at)
                         VALUES ($1, $2, 'ACTIVE'::cart_status, 1, $3, $4, $3, $3)",
                    )
                    .bind(new_id)
                    .bind(customer_id)
                    .bind(cmd.now)
                    .bind(expires_at)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_db_err)?;
                    (new_id, None)
                }
                CartOwner::AnonymousNew | CartOwner::AnonymousTokenHash(_) => {
                    let (raw, hash) = generated_token.ok_or_else(|| {
                        CheckoutError::Internal(
                            "missing generated token for new anonymous cart".into(),
                        )
                    })?;
                    sqlx::query(
                        "INSERT INTO carts (id, anonymous_token_hash, status, version, last_activity_at, expires_at, created_at, updated_at)
                         VALUES ($1, $2, 'ACTIVE'::cart_status, 1, $3, $4, $3, $3)",
                    )
                    .bind(new_id)
                    .bind(hash)
                    .bind(cmd.now)
                    .bind(expires_at)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_db_err)?;
                    (new_id, Some(raw.to_string()))
                }
            }
        };

        if existing_qty > 0 {
            sqlx::query(
                "UPDATE cart_items
                 SET quantity = $1,
                     seen_unit_price = $2,
                     seen_promo_applied = $3,
                     seen_promo_ends_at = $4,
                     seen_kit_composition_hash = $5,
                     origin_stand_id = COALESCE(origin_stand_id, $6),
                     updated_at = $7
                 WHERE cart_id = $8 AND product_id = $9",
            )
            .bind(target_new_qty)
            .bind(target_price)
            .bind(target_offer.promo_applied)
            .bind(target_offer.promo_ends_at)
            .bind(&target_offer.kit_composition_hash)
            .bind(cmd.origin_stand_id)
            .bind(cmd.now)
            .bind(cart_id)
            .bind(cmd.product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        } else {
            sqlx::query(
                "INSERT INTO cart_items (
                    id, cart_id, product_id, quantity,
                    seen_unit_price, seen_promo_applied, seen_promo_ends_at,
                    seen_kit_composition_hash, origin_stand_id, created_at, updated_at
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)",
            )
            .bind(Uuid::new_v4())
            .bind(cart_id)
            .bind(cmd.product_id)
            .bind(target_new_qty)
            .bind(target_price)
            .bind(target_offer.promo_applied)
            .bind(target_offer.promo_ends_at)
            .bind(&target_offer.kit_composition_hash)
            .bind(cmd.origin_stand_id)
            .bind(cmd.now)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        let (version, expires_at) = if cart_was_just_created {
            let row = sqlx::query("SELECT version, expires_at FROM carts WHERE id = $1")
                .bind(cart_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_db_err)?;
            (
                row.try_get::<i64, _>("version").map_err(map_db_err)?,
                row.try_get::<DateTime<Utc>, _>("expires_at")
                    .map_err(map_db_err)?,
            )
        } else {
            touch_cart_version_in_tx(&mut tx, cart_id, cmd.now).await?
        };

        let view = build_view_in_tx(
            &mut tx,
            cart_id,
            CartStatus::Active,
            version,
            expires_at,
            cmd.now,
            new_raw_token,
        )
        .await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(view)
    }

    async fn update_item_quantity(
        &self,
        cmd: &UpdateCartItemCommand,
    ) -> Result<CartView, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let cart = find_active_cart_in_tx(&mut tx, &cmd.owner, true)
            .await?
            .ok_or_else(|| CheckoutError::NotFound("active cart not found".into()))?;
        check_expected_version(cart.version, cmd.expected_version)?;

        let items = load_cart_items_in_tx(&mut tx, cart.id).await?;
        if !items.iter().any(|i| i.product_id == cmd.product_id) {
            return Err(CheckoutError::NotFound("item not found in cart".into()));
        }

        let product_ids: Vec<Uuid> = items.iter().map(|i| i.product_id).collect();
        let (offers, single_avail) = load_live_offers_in_tx(&mut tx, &product_ids, cmd.now).await?;

        let resulting_pairs: Vec<(Uuid, i32)> = items
            .iter()
            .map(|i| {
                if i.product_id == cmd.product_id {
                    (i.product_id, cmd.quantity)
                } else {
                    (i.product_id, i.quantity)
                }
            })
            .collect();

        validate_cart_mutation_demand(
            cmd.product_id,
            cmd.quantity,
            &resulting_pairs,
            &offers,
            &single_avail,
        )?;

        sqlx::query(
            "UPDATE cart_items
             SET quantity = $1, updated_at = $2
             WHERE cart_id = $3 AND product_id = $4",
        )
        .bind(cmd.quantity)
        .bind(cmd.now)
        .bind(cart.id)
        .bind(cmd.product_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let (version, expires_at) = touch_cart_version_in_tx(&mut tx, cart.id, cmd.now).await?;
        let view = build_view_in_tx(
            &mut tx,
            cart.id,
            CartStatus::Active,
            version,
            expires_at,
            cmd.now,
            None,
        )
        .await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(view)
    }

    async fn remove_item(
        &self,
        owner: &CartOwner,
        product_id: Uuid,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let cart = find_active_cart_in_tx(&mut tx, owner, true)
            .await?
            .ok_or_else(|| CheckoutError::NotFound("active cart not found".into()))?;
        check_expected_version(cart.version, expected_version)?;

        let deleted = sqlx::query("DELETE FROM cart_items WHERE cart_id = $1 AND product_id = $2")
            .bind(cart.id)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        if deleted.rows_affected() == 0 {
            return Err(CheckoutError::NotFound("item not found in cart".into()));
        }

        let (version, expires_at) = touch_cart_version_in_tx(&mut tx, cart.id, now).await?;
        let view = build_view_in_tx(
            &mut tx,
            cart.id,
            CartStatus::Active,
            version,
            expires_at,
            now,
            None,
        )
        .await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(view)
    }

    async fn clear_cart(
        &self,
        owner: &CartOwner,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let Some(cart) = find_active_cart_in_tx(&mut tx, owner, true).await? else {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(empty_cart_view());
        };
        check_expected_version(cart.version, expected_version)?;

        sqlx::query("DELETE FROM cart_items WHERE cart_id = $1")
            .bind(cart.id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        let (version, expires_at) = touch_cart_version_in_tx(&mut tx, cart.id, now).await?;
        let view = build_view_in_tx(
            &mut tx,
            cart.id,
            CartStatus::Active,
            version,
            expires_at,
            now,
            None,
        )
        .await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(view)
    }

    async fn accept_divergences(
        &self,
        owner: &CartOwner,
        expected_version: Option<i64>,
        now: DateTime<Utc>,
    ) -> Result<CartView, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let cart = find_active_cart_in_tx(&mut tx, owner, true)
            .await?
            .ok_or_else(|| CheckoutError::NotFound("active cart not found".into()))?;
        check_expected_version(cart.version, expected_version)?;

        let items = load_cart_items_in_tx(&mut tx, cart.id).await?;
        let product_ids: Vec<Uuid> = items.iter().map(|i| i.product_id).collect();
        let (offers, _) = load_live_offers_in_tx(&mut tx, &product_ids, now).await?;

        // COM-01: Explicitly update seen offer snapshot ONLY for currently commercializable items;
        // never silently delete unavailable or out-of-stock items.
        for item in &items {
            if let Some(offer) = offers.get(&item.product_id)
                && offer.is_active
                && let Some(price) = offer.current_unit_price
            {
                sqlx::query(
                    "UPDATE cart_items
                     SET seen_unit_price = $1,
                         seen_promo_applied = $2,
                         seen_promo_ends_at = $3,
                         seen_kit_composition_hash = $4,
                         updated_at = $5
                     WHERE id = $6",
                )
                .bind(price)
                .bind(offer.promo_applied)
                .bind(offer.promo_ends_at)
                .bind(&offer.kit_composition_hash)
                .bind(now)
                .bind(item.id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;
            }
        }

        let (version, expires_at) = touch_cart_version_in_tx(&mut tx, cart.id, now).await?;
        let view = build_view_in_tx(
            &mut tx,
            cart.id,
            CartStatus::Active,
            version,
            expires_at,
            now,
            None,
        )
        .await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(view)
    }

    async fn merge_anonymous_cart_on_login(
        &self,
        anonymous_token_hash: &str,
        customer_id: Uuid,
        now: DateTime<Utc>,
        request_id: Option<String>,
    ) -> Result<CartMergeOutcome, CheckoutError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let anon_owner = CartOwner::AnonymousTokenHash(anonymous_token_hash.to_string());
        let Some(anon_cart) = find_active_cart_in_tx(&mut tx, &anon_owner, true).await? else {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(CartMergeOutcome::NoAnonymousCart);
        };

        // If anonymous cart already expired by inactivity, mark it EXPIRED and do not merge.
        if anon_cart.expires_at <= now {
            sqlx::query(
                "UPDATE carts
                 SET status = 'EXPIRED'::cart_status,
                     expire_reason = 'INACTIVITY'::cart_expire_reason,
                     anonymous_token_hash = NULL,
                     version = version + 1,
                     updated_at = $1
                 WHERE id = $2",
            )
            .bind(now)
            .bind(anon_cart.id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
            tx.commit().await.map_err(map_db_err)?;
            return Ok(CartMergeOutcome::NoAnonymousCart);
        }

        let cust_owner = CartOwner::Customer(customer_id);
        let cust_cart = find_active_cart_in_tx(&mut tx, &cust_owner, true).await?;

        let active_cust_cart = match cust_cart {
            Some(c) if c.expires_at <= now => {
                sqlx::query(
                    "UPDATE carts
                     SET status = 'EXPIRED'::cart_status,
                         expire_reason = 'INACTIVITY'::cart_expire_reason,
                         version = version + 1,
                         updated_at = $1
                     WHERE id = $2",
                )
                .bind(now)
                .bind(c.id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;
                None
            }
            other => other,
        };

        let next_expires = now + Duration::days(CART_INACTIVITY_TTL_DAYS);

        let outcome = match active_cust_cart {
            None => {
                // COM-02 Case 1: Customer has no active cart -> link anonymous cart directly, keep ACTIVE!
                sqlx::query(
                    "UPDATE carts
                     SET customer_id = $1,
                         anonymous_token_hash = NULL,
                         version = version + 1,
                         last_activity_at = $2,
                         expires_at = $3,
                         updated_at = $2
                     WHERE id = $4",
                )
                .bind(customer_id)
                .bind(now)
                .bind(next_expires)
                .bind(anon_cart.id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;

                let audit = AuditEntry::new(
                    AuditActor::User(customer_id),
                    "CART_LINKED_ON_LOGIN",
                    "cart",
                    anon_cart.id.to_string(),
                )
                .map_err(|e| CheckoutError::Internal(e.to_string()))?
                .with_request_id(request_id)
                .with_metadata(json!({ "cart_id": anon_cart.id }))
                .map_err(|e| CheckoutError::Internal(e.to_string()))?;
                PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
                    .await
                    .map_err(|e| CheckoutError::Internal(e.to_string()))?;

                CartMergeOutcome::LinkedAnonymousToCustomer {
                    cart_id: anon_cart.id,
                }
            }
            Some(target_cart) => {
                // COM-02 Case 2: Customer already has ACTIVE cart -> merge into customer cart, expire ONLY anonymous!
                let cust_items = load_cart_items_in_tx(&mut tx, target_cart.id).await?;
                let anon_items = load_cart_items_in_tx(&mut tx, anon_cart.id).await?;

                let mut all_ids: Vec<Uuid> = cust_items.iter().map(|i| i.product_id).collect();
                all_ids.extend(anon_items.iter().map(|i| i.product_id));

                let (offers, _) = load_live_offers_in_tx(&mut tx, &all_ids, now).await?;
                let modalities: HashMap<Uuid, ProductModality> = offers
                    .iter()
                    .map(|(&pid, offer)| (pid, offer.modality))
                    .collect();
                let live_seen: HashMap<Uuid, SeenOffer> = offers
                    .iter()
                    .filter_map(|(&pid, offer)| {
                        offer.current_unit_price.map(|price| {
                            (
                                pid,
                                SeenOffer {
                                    unit_price: price,
                                    promo_applied: offer.promo_applied,
                                    promo_ends_at: offer.promo_ends_at,
                                    kit_composition_hash: offer.kit_composition_hash.clone(),
                                },
                            )
                        })
                    })
                    .collect();

                let merged_plan =
                    plan_cart_merge(&cust_items, &anon_items, &modalities, &live_seen)?;

                for planned in &merged_plan {
                    sqlx::query(
                        "INSERT INTO cart_items (
                            id, cart_id, product_id, quantity,
                            seen_unit_price, seen_promo_applied, seen_promo_ends_at,
                            seen_kit_composition_hash, origin_stand_id, created_at, updated_at
                         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)
                         ON CONFLICT (cart_id, product_id) DO UPDATE
                         SET quantity = EXCLUDED.quantity,
                             seen_unit_price = EXCLUDED.seen_unit_price,
                             seen_promo_applied = EXCLUDED.seen_promo_applied,
                             seen_promo_ends_at = EXCLUDED.seen_promo_ends_at,
                             seen_kit_composition_hash = EXCLUDED.seen_kit_composition_hash,
                             origin_stand_id = COALESCE(cart_items.origin_stand_id, EXCLUDED.origin_stand_id),
                             updated_at = EXCLUDED.updated_at",
                    )
                    .bind(Uuid::new_v4())
                    .bind(target_cart.id)
                    .bind(planned.product_id)
                    .bind(planned.quantity)
                    .bind(planned.seen_offer.unit_price)
                    .bind(planned.seen_offer.promo_applied)
                    .bind(planned.seen_offer.promo_ends_at)
                    .bind(&planned.seen_offer.kit_composition_hash)
                    .bind(planned.origin_stand_id)
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_db_err)?;
                }

                // Expire ONLY the anonymous origin cart with reason MERGED and clear its token hash!
                sqlx::query(
                    "UPDATE carts
                     SET status = 'EXPIRED'::cart_status,
                         expire_reason = 'MERGED'::cart_expire_reason,
                         anonymous_token_hash = NULL,
                         version = version + 1,
                         updated_at = $1
                     WHERE id = $2",
                )
                .bind(now)
                .bind(anon_cart.id)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;

                touch_cart_version_in_tx(&mut tx, target_cart.id, now).await?;

                let audit = AuditEntry::new(
                    AuditActor::User(customer_id),
                    "CART_MERGED_ON_LOGIN",
                    "cart",
                    target_cart.id.to_string(),
                )
                .map_err(|e| CheckoutError::Internal(e.to_string()))?
                .with_request_id(request_id)
                .with_metadata(json!({
                    "customer_cart_id": target_cart.id,
                    "expired_anonymous_cart_id": anon_cart.id,
                    "merged_items_count": merged_plan.len(),
                }))
                .map_err(|e| CheckoutError::Internal(e.to_string()))?;
                PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
                    .await
                    .map_err(|e| CheckoutError::Internal(e.to_string()))?;

                CartMergeOutcome::MergedIntoCustomerCart {
                    customer_cart_id: target_cart.id,
                    expired_anonymous_cart_id: anon_cart.id,
                }
            }
        };

        tx.commit().await.map_err(map_db_err)?;
        Ok(outcome)
    }

    async fn expire_and_purge_inactive_carts(
        &self,
        now: DateTime<Utc>,
    ) -> Result<CartMaintenanceOutcome, CheckoutError> {
        const BATCH_SIZE: i64 = 500;

        // Run expiration and purge in separate bounded transactions so a purge FK failure
        // can never roll back cart expiration updates.
        let mut expire_tx = self.pool.begin().await.map_err(map_db_err)?;
        let expired = sqlx::query(
            "WITH due AS (
                SELECT id FROM carts
                WHERE status = 'ACTIVE'::cart_status
                  AND expires_at <= $1
                ORDER BY expires_at ASC
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             UPDATE carts c
             SET status = 'EXPIRED'::cart_status,
                 expire_reason = 'INACTIVITY'::cart_expire_reason,
                 anonymous_token_hash = NULL,
                 version = c.version + 1,
                 updated_at = $1
             FROM due
             WHERE c.id = due.id",
        )
        .bind(now)
        .bind(BATCH_SIZE)
        .execute(&mut *expire_tx)
        .await
        .map_err(map_db_err)?;
        expire_tx.commit().await.map_err(map_db_err)?;

        let purge_cutoff = now - Duration::days(CART_PURGE_GRACE_DAYS);
        let mut purge_tx = self.pool.begin().await.map_err(map_db_err)?;
        let purged = sqlx::query(
            "WITH candidates AS (
                SELECT c.id FROM carts c
                WHERE c.status = 'EXPIRED'::cart_status
                  AND c.updated_at <= $1
                  AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.cart_id = c.id)
                ORDER BY c.updated_at ASC
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             DELETE FROM carts c
             USING candidates
             WHERE c.id = candidates.id",
        )
        .bind(purge_cutoff)
        .bind(BATCH_SIZE)
        .execute(&mut *purge_tx)
        .await
        .map_err(map_db_err)?;
        purge_tx.commit().await.map_err(map_db_err)?;

        Ok(CartMaintenanceOutcome {
            expired_inactive_count: expired.rows_affected(),
            purged_expired_count: purged.rows_affected(),
        })
    }
}
