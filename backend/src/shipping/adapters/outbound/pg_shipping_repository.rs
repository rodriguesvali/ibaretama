use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::catalog::domain::{
    money::{Money, ProductPrice},
    product::ProductModality,
};
use crate::checkout::{
    application::ports::CartOwner,
    domain::cart::{
        CartItemRecord, CartKitComponentView, CurrentProductOffer, SeenOffer,
        compute_kit_composition_hash, evaluate_cart_state,
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};
use crate::shipping::{
    application::ports::{
        CartLogisticsContext, CheckoutQuoteRecord, CustomerAddressSnapshot, NewCheckoutQuote,
        NewShippingQuote, ProviderOAuthTokenRecord, ShippingOAuthTokenStore, ShippingQuoteRecord,
        ShippingRepository,
    },
    domain::{
        ShippingError,
        eligibility::{EligibleShippingOption, ShippingEligibilityRule},
        packaging::{BoxProfile, PackagePlan, PlantPhysicalSpec},
    },
};

#[derive(Debug, Clone)]
pub struct PgShippingRepository {
    pool: PgPool,
}

impl PgShippingRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_db_err(err: sqlx::Error) -> ShippingError {
    ShippingError::Internal(err.to_string())
}

struct RawSkuDims {
    sku: String,
    weight_grams: Option<i32>,
    length_cm: Option<Decimal>,
    width_cm: Option<Decimal>,
    height_cm: Option<Decimal>,
}

impl ShippingRepository for PgShippingRepository {
    async fn list_active_box_profiles(&self) -> Result<Vec<BoxProfile>, ShippingError> {
        let rows = sqlx::query(
            "SELECT id, code, name, rule_version,
                    inner_length_cm, inner_width_cm, inner_height_cm,
                    outer_length_cm, outer_width_cm, outer_height_cm,
                    tare_grams, max_gross_weight_grams, protection_margin_grams,
                    fill_factor_percent, is_active
             FROM box_profiles
             WHERE is_active = TRUE
             ORDER BY (outer_length_cm * outer_width_cm * outer_height_cm) ASC, code ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut boxes = Vec::with_capacity(rows.len());
        for row in rows {
            boxes.push(BoxProfile {
                id: row.try_get("id").map_err(map_db_err)?,
                code: row.try_get("code").map_err(map_db_err)?,
                name: row.try_get("name").map_err(map_db_err)?,
                rule_version: row.try_get("rule_version").map_err(map_db_err)?,
                inner_length_cm: row.try_get("inner_length_cm").map_err(map_db_err)?,
                inner_width_cm: row.try_get("inner_width_cm").map_err(map_db_err)?,
                inner_height_cm: row.try_get("inner_height_cm").map_err(map_db_err)?,
                outer_length_cm: row.try_get("outer_length_cm").map_err(map_db_err)?,
                outer_width_cm: row.try_get("outer_width_cm").map_err(map_db_err)?,
                outer_height_cm: row.try_get("outer_height_cm").map_err(map_db_err)?,
                tare_grams: row.try_get("tare_grams").map_err(map_db_err)?,
                max_gross_weight_grams: row
                    .try_get("max_gross_weight_grams")
                    .map_err(map_db_err)?,
                protection_margin_grams: row
                    .try_get("protection_margin_grams")
                    .map_err(map_db_err)?,
                fill_factor_percent: row.try_get("fill_factor_percent").map_err(map_db_err)?,
                is_active: row.try_get("is_active").map_err(map_db_err)?,
            });
        }
        Ok(boxes)
    }

    async fn list_active_eligibility_rules(
        &self,
        provider_code: &str,
        origin_state: &str,
    ) -> Result<Vec<ShippingEligibilityRule>, ShippingError> {
        let rows = sqlx::query(
            "SELECT id, provider_code, service_code, service_name, allowed_origin_state,
                    allowed_destination_states, bare_root_confirmed, max_transit_days,
                    is_active, evidence_note
             FROM shipping_eligibility_rules
             WHERE provider_code = $1
               AND allowed_origin_state = $2
               AND is_active = TRUE
               AND bare_root_confirmed = TRUE",
        )
        .bind(provider_code)
        .bind(origin_state)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut rules = Vec::with_capacity(rows.len());
        for row in rows {
            rules.push(ShippingEligibilityRule {
                id: row.try_get("id").map_err(map_db_err)?,
                provider_code: row.try_get("provider_code").map_err(map_db_err)?,
                service_code: row.try_get("service_code").map_err(map_db_err)?,
                service_name: row.try_get("service_name").map_err(map_db_err)?,
                allowed_origin_state: row.try_get("allowed_origin_state").map_err(map_db_err)?,
                allowed_destination_states: row
                    .try_get("allowed_destination_states")
                    .map_err(map_db_err)?,
                bare_root_confirmed: row.try_get("bare_root_confirmed").map_err(map_db_err)?,
                max_transit_days: row.try_get("max_transit_days").map_err(map_db_err)?,
                is_active: row.try_get("is_active").map_err(map_db_err)?,
                evidence_note: row.try_get("evidence_note").map_err(map_db_err)?,
            });
        }
        Ok(rules)
    }

    async fn load_cart_logistics_context(
        &self,
        owner: &CartOwner,
        now: DateTime<Utc>,
    ) -> Result<Option<CartLogisticsContext>, ShippingError> {
        let cart_row = match owner {
            CartOwner::Customer(customer_id) => sqlx::query(
                "SELECT id, customer_id, version, expires_at
                 FROM carts
                 WHERE customer_id = $1 AND status = 'ACTIVE'::cart_status",
            )
            .bind(customer_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_db_err)?,
            CartOwner::AnonymousTokenHash(hash) => sqlx::query(
                "SELECT id, customer_id, version, expires_at
                 FROM carts
                 WHERE anonymous_token_hash = $1 AND status = 'ACTIVE'::cart_status",
            )
            .bind(hash)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_db_err)?,
            CartOwner::AnonymousNew => None,
        };

        let Some(cart_row) = cart_row else {
            return Ok(None);
        };

        let expires_at: DateTime<Utc> = cart_row.try_get("expires_at").map_err(map_db_err)?;
        if expires_at <= now {
            return Ok(None);
        }

        let cart_id: Uuid = cart_row.try_get("id").map_err(map_db_err)?;
        let customer_id: Option<Uuid> = cart_row.try_get("customer_id").map_err(map_db_err)?;
        let cart_version: i64 = cart_row.try_get("version").map_err(map_db_err)?;

        let item_rows = sqlx::query(
            "SELECT id, cart_id, product_id, quantity,
                    seen_unit_price, seen_promo_applied, seen_promo_ends_at,
                    seen_kit_composition_hash, origin_stand_id, created_at, updated_at
             FROM cart_items
             WHERE cart_id = $1
             ORDER BY created_at ASC, id ASC",
        )
        .bind(cart_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut items = Vec::with_capacity(item_rows.len());
        let mut product_ids = Vec::with_capacity(item_rows.len());
        for row in item_rows {
            let pid: Uuid = row.try_get("product_id").map_err(map_db_err)?;
            product_ids.push(pid);
            items.push(CartItemRecord {
                id: row.try_get("id").map_err(map_db_err)?,
                cart_id: row.try_get("cart_id").map_err(map_db_err)?,
                product_id: pid,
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

        if items.is_empty() {
            return Ok(Some(CartLogisticsContext {
                cart_id,
                cart_version,
                customer_id,
                evaluated: evaluate_cart_state(&[], &HashMap::new(), &HashMap::new()),
                item_kit_hashes: Vec::new(),
                physical_specs: Vec::new(),
            }));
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
                    p.weight_grams, p.length_cm, p.width_cm, p.height_cm,
                    COALESCE(i.physical_qty - i.reserved_qty - i.sold_qty, 0) AS available_qty,
                    img.storage_key AS primary_image_storage_key
             FROM products p
             LEFT JOIN inventories i ON i.product_id = p.id
             LEFT JOIN product_images img ON img.product_id = p.id AND img.is_primary = TRUE
             WHERE p.id = ANY($1)",
        )
        .bind(&unique_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut offers: HashMap<Uuid, CurrentProductOffer> = HashMap::new();
        let mut single_avail: HashMap<Uuid, i32> = HashMap::new();
        let mut single_dims: HashMap<Uuid, RawSkuDims> = HashMap::new();
        let mut kit_ids: Vec<Uuid> = Vec::new();

        for row in prod_rows {
            let id: Uuid = row.try_get("id").map_err(map_db_err)?;
            let sku: String = row.try_get("sku").map_err(map_db_err)?;
            let modality_str: String = row.try_get("modality").map_err(map_db_err)?;
            let modality = ProductModality::parse(&modality_str)
                .map_err(|e| ShippingError::Internal(e.to_string()))?;
            let status_str: String = row.try_get("status").map_err(map_db_err)?;
            let is_active = status_str == "ACTIVE";

            let price_regular: Option<Decimal> =
                row.try_get("price_regular").map_err(map_db_err)?;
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
                single_dims.insert(
                    id,
                    RawSkuDims {
                        sku: sku.clone(),
                        weight_grams: row.try_get("weight_grams").map_err(map_db_err)?,
                        length_cm: row.try_get("length_cm").map_err(map_db_err)?,
                        width_cm: row.try_get("width_cm").map_err(map_db_err)?,
                        height_cm: row.try_get("height_cm").map_err(map_db_err)?,
                    },
                );
            } else {
                kit_ids.push(id);
            }

            offers.insert(
                id,
                CurrentProductOffer {
                    product_id: id,
                    sku,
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
                        cp.weight_grams, cp.length_cm, cp.width_cm, cp.height_cm,
                        COALESCE(ci.physical_qty - ci.reserved_qty - ci.sold_qty, 0) AS available_qty
                 FROM kit_components kc
                 INNER JOIN products cp ON cp.id = kc.component_id
                 LEFT JOIN inventories ci ON ci.product_id = cp.id
                 WHERE kc.kit_id = ANY($1)
                 ORDER BY kc.component_id ASC",
            )
            .bind(&kit_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(map_db_err)?;

            let mut pairs_by_kit: HashMap<Uuid, Vec<(Uuid, i32)>> = HashMap::new();
            for row in comp_rows {
                let kit_id: Uuid = row.try_get("kit_id").map_err(map_db_err)?;
                let comp_id: Uuid = row.try_get("component_id").map_err(map_db_err)?;
                let qty: i32 = row.try_get("quantity").map_err(map_db_err)?;
                let comp_sku: String = row.try_get("sku").map_err(map_db_err)?;
                let comp_mod_str: String = row.try_get("modality").map_err(map_db_err)?;
                let comp_mod = ProductModality::parse(&comp_mod_str)
                    .map_err(|e| ShippingError::Internal(e.to_string()))?;
                let comp_status: String = row.try_get("status").map_err(map_db_err)?;
                let comp_avail: i32 = row.try_get("available_qty").map_err(map_db_err)?;

                single_avail.insert(comp_id, comp_avail.max(0));
                single_dims.entry(comp_id).or_insert(RawSkuDims {
                    sku: comp_sku.clone(),
                    weight_grams: row.try_get("weight_grams").map_err(map_db_err)?,
                    length_cm: row.try_get("length_cm").map_err(map_db_err)?,
                    width_cm: row.try_get("width_cm").map_err(map_db_err)?,
                    height_cm: row.try_get("height_cm").map_err(map_db_err)?,
                });
                pairs_by_kit.entry(kit_id).or_default().push((comp_id, qty));

                if let Some(offer) = offers.get_mut(&kit_id) {
                    offer.kit_components.push(CartKitComponentView {
                        component_id: comp_id,
                        sku: comp_sku,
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

        let evaluated = evaluate_cart_state(&items, &offers, &single_avail);
        let item_kit_hashes: Vec<(Uuid, Option<String>)> = items
            .iter()
            .map(|i| {
                let hash = offers
                    .get(&i.product_id)
                    .and_then(|o| o.kit_composition_hash.clone());
                (i.product_id, hash)
            })
            .collect();

        // Consolidate expanded single-SKU physical specs (avulsas + kit components without double packaging, LOG-02)
        let mut consolidated_counts: HashMap<Uuid, i32> = HashMap::new();
        for item in &items {
            if let Some(offer) = offers.get(&item.product_id) {
                if offer.modality == ProductModality::Kit {
                    for comp in &offer.kit_components {
                        let entry = consolidated_counts.entry(comp.component_id).or_insert(0);
                        *entry = entry.saturating_add(item.quantity.saturating_mul(comp.quantity));
                    }
                } else {
                    let entry = consolidated_counts.entry(item.product_id).or_insert(0);
                    *entry = entry.saturating_add(item.quantity);
                }
            }
        }

        let mut physical_specs = Vec::with_capacity(consolidated_counts.len());
        for (sku_id, qty) in consolidated_counts {
            let Some(dims) = single_dims.get(&sku_id) else {
                return Err(ShippingError::Unprocessable(format!(
                    "dimensoes logisticas ausentes para o produto {sku_id}"
                )));
            };
            physical_specs.push(PlantPhysicalSpec {
                product_id: sku_id,
                sku: dims.sku.clone(),
                quantity: qty,
                weight_grams: dims.weight_grams.unwrap_or(0),
                length_cm: dims.length_cm.unwrap_or(Decimal::ZERO),
                width_cm: dims.width_cm.unwrap_or(Decimal::ZERO),
                height_cm: dims.height_cm.unwrap_or(Decimal::ZERO),
            });
        }

        Ok(Some(CartLogisticsContext {
            cart_id,
            cart_version,
            customer_id,
            evaluated,
            item_kit_hashes,
            physical_specs,
        }))
    }

    async fn find_customer_address(
        &self,
        customer_id: Uuid,
        address_id: Uuid,
    ) -> Result<Option<CustomerAddressSnapshot>, ShippingError> {
        let row = sqlx::query(
            "SELECT a.id, a.recipient_name, a.postal_code, a.street, a.number,
                    a.complement, a.neighborhood, a.city, a.state
             FROM addresses a
             INNER JOIN customer_profiles cp ON cp.id = a.customer_profile_id
             WHERE a.id = $1 AND cp.user_id = $2",
        )
        .bind(address_id)
        .bind(customer_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some(row) = row else {
            return Ok(None);
        };

        Ok(Some(CustomerAddressSnapshot {
            id: row.try_get("id").map_err(map_db_err)?,
            recipient_name: row.try_get("recipient_name").map_err(map_db_err)?,
            postal_code: row.try_get("postal_code").map_err(map_db_err)?,
            street: row.try_get("street").map_err(map_db_err)?,
            number: row.try_get("number").map_err(map_db_err)?,
            complement: row.try_get("complement").map_err(map_db_err)?,
            neighborhood: row.try_get("neighborhood").map_err(map_db_err)?,
            city: row.try_get("city").map_err(map_db_err)?,
            state: row.try_get("state").map_err(map_db_err)?,
        }))
    }

    async fn save_shipping_quote(
        &self,
        quote: &NewShippingQuote,
    ) -> Result<ShippingQuoteRecord, ShippingError> {
        let id = Uuid::new_v4();
        let pkg_json = serde_json::to_value(&quote.package)
            .map_err(|e| ShippingError::Internal(e.to_string()))?;
        let opts_json = serde_json::to_value(&quote.options)
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        sqlx::query(
            "INSERT INTO shipping_quotes (
                id, cart_id, customer_id, origin_postal_code, destination_postal_code,
                destination_state, box_profile_id, packaging_rule_version,
                package_snapshot, options, provider_code, expires_at, created_at
             ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13
             )",
        )
        .bind(id)
        .bind(quote.cart_id)
        .bind(quote.customer_id)
        .bind(&quote.origin_postal_code)
        .bind(&quote.destination_postal_code)
        .bind(&quote.destination_state)
        .bind(quote.package.box_profile_id)
        .bind(quote.package.rule_version)
        .bind(&pkg_json)
        .bind(&opts_json)
        .bind(&quote.provider_code)
        .bind(quote.expires_at)
        .bind(quote.now)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(ShippingQuoteRecord {
            id,
            cart_id: quote.cart_id,
            customer_id: quote.customer_id,
            origin_postal_code: quote.origin_postal_code.clone(),
            destination_postal_code: quote.destination_postal_code.clone(),
            destination_state: quote.destination_state.clone(),
            box_profile_id: quote.package.box_profile_id,
            packaging_rule_version: quote.package.rule_version,
            package: quote.package.clone(),
            options: quote.options.clone(),
            provider_code: quote.provider_code.clone(),
            expires_at: quote.expires_at,
            created_at: quote.now,
        })
    }

    async fn find_shipping_quote_by_id(
        &self,
        quote_id: Uuid,
    ) -> Result<Option<ShippingQuoteRecord>, ShippingError> {
        let row = sqlx::query(
            "SELECT id, cart_id, customer_id, origin_postal_code, destination_postal_code,
                    destination_state, box_profile_id, packaging_rule_version,
                    package_snapshot, options, provider_code, expires_at, created_at
             FROM shipping_quotes
             WHERE id = $1",
        )
        .bind(quote_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some(row) = row else {
            return Ok(None);
        };

        let pkg_val: serde_json::Value = row.try_get("package_snapshot").map_err(map_db_err)?;
        let opts_val: serde_json::Value = row.try_get("options").map_err(map_db_err)?;
        let package: PackagePlan =
            serde_json::from_value(pkg_val).map_err(|e| ShippingError::Internal(e.to_string()))?;
        let options: Vec<EligibleShippingOption> =
            serde_json::from_value(opts_val).map_err(|e| ShippingError::Internal(e.to_string()))?;

        Ok(Some(ShippingQuoteRecord {
            id: row.try_get("id").map_err(map_db_err)?,
            cart_id: row.try_get("cart_id").map_err(map_db_err)?,
            customer_id: row.try_get("customer_id").map_err(map_db_err)?,
            origin_postal_code: row.try_get("origin_postal_code").map_err(map_db_err)?,
            destination_postal_code: row.try_get("destination_postal_code").map_err(map_db_err)?,
            destination_state: row.try_get("destination_state").map_err(map_db_err)?,
            box_profile_id: row.try_get("box_profile_id").map_err(map_db_err)?,
            packaging_rule_version: row.try_get("packaging_rule_version").map_err(map_db_err)?,
            package,
            options,
            provider_code: row.try_get("provider_code").map_err(map_db_err)?,
            expires_at: row.try_get("expires_at").map_err(map_db_err)?,
            created_at: row.try_get("created_at").map_err(map_db_err)?,
        }))
    }

    async fn save_checkout_quote(
        &self,
        quote: &NewCheckoutQuote,
    ) -> Result<CheckoutQuoteRecord, ShippingError> {
        let id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO checkout_quotes (
                id, cart_id, cart_version, customer_id, address_id, shipping_quote_id,
                selected_service_code, selected_service_name, selected_carrier,
                estimated_delivery_days, currency, items_subtotal, shipping_amount,
                total_amount, quote_hash, commercial_snapshot, expires_at, created_at
             ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'BRL', $11, $12, $13, $14, $15, $16, $17
             )",
        )
        .bind(id)
        .bind(quote.cart_id)
        .bind(quote.cart_version)
        .bind(quote.customer_id)
        .bind(quote.address.id)
        .bind(quote.shipping_quote_id)
        .bind(&quote.selected_option.service_code)
        .bind(&quote.selected_option.service_name)
        .bind(&quote.selected_option.carrier)
        .bind(quote.selected_option.delivery_days)
        .bind(quote.items_subtotal)
        .bind(quote.shipping_amount)
        .bind(quote.total_amount)
        .bind(&quote.quote_hash)
        .bind(&quote.commercial_snapshot)
        .bind(quote.expires_at)
        .bind(quote.now)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(CheckoutQuoteRecord {
            id,
            cart_id: quote.cart_id,
            cart_version: quote.cart_version,
            customer_id: quote.customer_id,
            address: quote.address.clone(),
            shipping_quote_id: quote.shipping_quote_id,
            selected_option: quote.selected_option.clone(),
            package: quote.package.clone(),
            items_subtotal: quote.items_subtotal,
            shipping_amount: quote.shipping_amount,
            total_amount: quote.total_amount,
            quote_hash: quote.quote_hash.clone(),
            expires_at: quote.expires_at,
            created_at: quote.now,
        })
    }
}

impl ShippingOAuthTokenStore for PgShippingRepository {
    async fn load_oauth_token(
        &self,
        provider_code: &str,
    ) -> Result<Option<ProviderOAuthTokenRecord>, ShippingError> {
        let row = sqlx::query(
            "SELECT provider_code, access_token, refresh_token, token_type, scopes,
                    expires_at, refresh_expires_at, updated_at
             FROM shipping_provider_oauth_tokens
             WHERE provider_code = $1",
        )
        .bind(provider_code)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some(row) = row else {
            return Ok(None);
        };

        Ok(Some(ProviderOAuthTokenRecord {
            provider_code: row.try_get("provider_code").map_err(map_db_err)?,
            access_token: row.try_get("access_token").map_err(map_db_err)?,
            refresh_token: row.try_get("refresh_token").map_err(map_db_err)?,
            token_type: row.try_get("token_type").map_err(map_db_err)?,
            scopes: row.try_get("scopes").map_err(map_db_err)?,
            expires_at: row.try_get("expires_at").map_err(map_db_err)?,
            refresh_expires_at: row.try_get("refresh_expires_at").map_err(map_db_err)?,
            updated_at: row.try_get("updated_at").map_err(map_db_err)?,
        }))
    }

    async fn save_oauth_token(
        &self,
        token: &ProviderOAuthTokenRecord,
        actor_id: Option<Uuid>,
        request_id: Option<String>,
        audit_operation: &str,
    ) -> Result<(), ShippingError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        // Serialize OAuth token writes across processes/deploys so stale refreshes never overwrite newer pairs.
        sqlx::query("SELECT pg_advisory_xact_lock(719283746502)")
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        if audit_operation == "SHIPPING_OAUTH_TOKEN_REFRESHED" {
            let existing_updated_at: Option<DateTime<Utc>> = sqlx::query_scalar(
                "SELECT updated_at FROM shipping_provider_oauth_tokens WHERE provider_code = $1 FOR UPDATE",
            )
            .bind(&token.provider_code)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_db_err)?;

            if let Some(current_ts) = existing_updated_at
                && current_ts > token.updated_at
            {
                tx.commit().await.map_err(map_db_err)?;
                return Ok(());
            }
        }

        sqlx::query(
            "INSERT INTO shipping_provider_oauth_tokens (
                provider_code, access_token, refresh_token, token_type, scopes,
                expires_at, refresh_expires_at, updated_by, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (provider_code) DO UPDATE
             SET access_token = EXCLUDED.access_token,
                 refresh_token = EXCLUDED.refresh_token,
                 token_type = EXCLUDED.token_type,
                 scopes = EXCLUDED.scopes,
                 expires_at = EXCLUDED.expires_at,
                 refresh_expires_at = EXCLUDED.refresh_expires_at,
                 updated_by = EXCLUDED.updated_by,
                 updated_at = EXCLUDED.updated_at",
        )
        .bind(&token.provider_code)
        .bind(&token.access_token)
        .bind(&token.refresh_token)
        .bind(&token.token_type)
        .bind(&token.scopes)
        .bind(token.expires_at)
        .bind(token.refresh_expires_at)
        .bind(actor_id)
        .bind(token.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let audit_actor = match actor_id {
            Some(uid) => AuditActor::User(uid),
            None => AuditActor::System,
        };
        let audit = AuditEntry::new(
            audit_actor,
            audit_operation,
            "shipping_oauth_connection",
            token.provider_code.clone(),
        )
        .map_err(|e| ShippingError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(serde_json::json!({
            "provider_code": token.provider_code,
            "expires_at": token.expires_at,
            "refresh_expires_at": token.refresh_expires_at,
        }))
        .map_err(|e| ShippingError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit)
            .await
            .map_err(|e| ShippingError::Internal(e.to_string()))?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(())
    }
}
