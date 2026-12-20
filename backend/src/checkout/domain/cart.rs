use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::domain::product::ProductModality;
use crate::checkout::domain::CheckoutError;

/// COM-02: Cart expires after 30 days of inactivity and is purged after another 30 days.
pub const CART_INACTIVITY_TTL_DAYS: i64 = 30;
pub const CART_PURGE_GRACE_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CartStatus {
    Active,
    Converted,
    Expired,
}

impl CartStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "ACTIVE",
            Self::Converted => "CONVERTED",
            Self::Expired => "EXPIRED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CheckoutError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "ACTIVE" => Ok(Self::Active),
            "CONVERTED" => Ok(Self::Converted),
            "EXPIRED" => Ok(Self::Expired),
            other => Err(CheckoutError::InvalidInput(format!(
                "invalid cart_status: '{other}'"
            ))),
        }
    }

    /// COM-01 FSM: ACTIVE -> CONVERTED | EXPIRED; CONVERTED and EXPIRED are terminal.
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Active, Self::Converted) | (Self::Active, Self::Expired)
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Converted | Self::Expired)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CartExpireReason {
    Inactivity,
    Merged,
}

impl CartExpireReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inactivity => "INACTIVITY",
            Self::Merged => "MERGED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CheckoutError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "INACTIVITY" => Ok(Self::Inactivity),
            "MERGED" => Ok(Self::Merged),
            other => Err(CheckoutError::InvalidInput(format!(
                "invalid cart_expire_reason: '{other}'"
            ))),
        }
    }
}

/// Generates a 256-bit CSPRNG opaque anonymous cart token (64 lowercase hex chars).
/// Only its SHA-256 hash is persisted in PostgreSQL (COM-02).
pub fn generate_anonymous_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Computes the deterministic SHA-256 lowercase hex digest of an anonymous cart token (64 chars).
pub fn hash_anonymous_token(raw_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_token.trim().as_bytes());
    hex::encode(hasher.finalize())
}

/// COM-01: Deterministic SHA-256 fingerprint of a KIT's fixed composition.
/// Changing any component or quantity produces a different hash even when price is unchanged.
pub fn compute_kit_composition_hash(components: &[(Uuid, i32)]) -> String {
    let mut sorted: BTreeMap<Uuid, i32> = BTreeMap::new();
    for &(component_id, qty) in components {
        *sorted.entry(component_id).or_insert(0) += qty;
    }

    let mut canonical = String::new();
    for (component_id, qty) in sorted {
        canonical.push_str(&format!("{component_id}:{qty};"));
    }

    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenOffer {
    pub unit_price: Decimal,
    pub promo_applied: bool,
    pub promo_ends_at: Option<DateTime<Utc>>,
    pub kit_composition_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartItemRecord {
    pub id: Uuid,
    pub cart_id: Uuid,
    pub product_id: Uuid,
    pub quantity: i32,
    pub seen_offer: SeenOffer,
    pub origin_stand_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartRecord {
    pub id: Uuid,
    pub customer_id: Option<Uuid>,
    pub anonymous_token_hash: Option<String>,
    pub status: CartStatus,
    pub expire_reason: Option<CartExpireReason>,
    pub version: i64,
    pub last_activity_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub converted_at: Option<DateTime<Utc>>,
    pub items: Vec<CartItemRecord>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CartKitComponentView {
    pub component_id: Uuid,
    pub sku: String,
    pub commercial_name: String,
    pub modality: ProductModality,
    pub quantity: i32,
    pub is_active: bool,
    pub available_qty: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentProductOffer {
    pub product_id: Uuid,
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    pub modality: ProductModality,
    pub is_active: bool,
    pub current_unit_price: Option<Decimal>,
    pub promo_applied: bool,
    pub promo_ends_at: Option<DateTime<Utc>>,
    pub kit_composition_hash: Option<String>,
    pub kit_components: Vec<CartKitComponentView>,
    pub single_available_qty: i32,
    pub primary_image_storage_key: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CartDivergenceKind {
    ProductUnavailable,
    PriceChanged,
    PromoChanged,
    KitCompositionChanged,
    OutOfStock,
    InsufficientStock,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartDivergence {
    pub product_id: Uuid,
    pub kind: CartDivergenceKind,
    pub message: String,
    pub previous_unit_price: Option<Decimal>,
    pub current_unit_price: Option<Decimal>,
    pub available_qty: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluatedCartItem {
    pub product_id: Uuid,
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    pub modality: ProductModality,
    pub quantity: i32,
    pub seen_unit_price: Decimal,
    pub current_unit_price: Option<Decimal>,
    pub line_subtotal: Decimal,
    pub promo_applied: bool,
    pub promo_ends_at: Option<DateTime<Utc>>,
    pub kit_components: Vec<CartKitComponentView>,
    pub primary_image_storage_key: Option<Uuid>,
    pub origin_stand_id: Option<Uuid>,
    pub available_qty: i32,
    pub divergences: Vec<CartDivergence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluatedCart {
    pub items: Vec<EvaluatedCartItem>,
    pub divergences: Vec<CartDivergence>,
    pub subtotal: Decimal,
    pub total_units: i32,
    /// True when any divergence requires removing/adjusting unavailable or out-of-stock items.
    pub has_blocking_divergences: bool,
    /// True when price, promo, or kit composition changed and requires explicit customer acceptance.
    pub requires_acceptance: bool,
}

pub fn round_brl(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Computes consolidated single-SKU demand across standalone items and expanded active KIT components.
pub fn compute_consolidated_sku_demand(
    items: &[(Uuid, i32)],
    offers: &HashMap<Uuid, CurrentProductOffer>,
) -> Result<BTreeMap<Uuid, i32>, CheckoutError> {
    let mut demand: BTreeMap<Uuid, i32> = BTreeMap::new();
    for &(product_id, qty) in items {
        if qty <= 0 {
            return Err(CheckoutError::InvalidInput(
                "cart item quantity must be positive".into(),
            ));
        }
        let Some(offer) = offers.get(&product_id) else {
            continue;
        };
        if offer.modality == ProductModality::Kit {
            for comp in &offer.kit_components {
                let needed = qty.checked_mul(comp.quantity).ok_or_else(|| {
                    CheckoutError::InvalidInput("kit component quantity overflow".into())
                })?;
                let entry = demand.entry(comp.component_id).or_insert(0);
                *entry = entry.checked_add(needed).ok_or_else(|| {
                    CheckoutError::InvalidInput("consolidated SKU demand overflow".into())
                })?;
            }
        } else {
            let entry = demand.entry(product_id).or_insert(0);
            *entry = entry.checked_add(qty).ok_or_else(|| {
                CheckoutError::InvalidInput("consolidated SKU demand overflow".into())
            })?;
        }
    }
    Ok(demand)
}

/// COM-01: Validates whether adding/updating a cart item respects availability, UNIQUE=1 cap,
/// and consolidated SKU demand across singles + kits.
pub fn validate_cart_mutation_demand(
    target_product_id: Uuid,
    target_new_qty: i32,
    resulting_items: &[(Uuid, i32)],
    offers: &HashMap<Uuid, CurrentProductOffer>,
    single_sku_available: &HashMap<Uuid, i32>,
) -> Result<(), CheckoutError> {
    if target_new_qty <= 0 {
        return Err(CheckoutError::InvalidInput(
            "quantity must be positive".into(),
        ));
    }

    let target = offers
        .get(&target_product_id)
        .ok_or_else(|| CheckoutError::NotFound(format!("product {target_product_id} not found")))?;

    if !target.is_active || target.current_unit_price.is_none() {
        return Err(CheckoutError::Conflict(
            "product is not currently available for sale".into(),
        ));
    }

    if target.modality == ProductModality::Unique && target_new_qty > 1 {
        return Err(CheckoutError::Conflict(
            "UNIQUE product cannot exceed 1 unit in cart (COM-01)".into(),
        ));
    }

    if target.modality == ProductModality::Kit {
        if target.kit_components.is_empty() {
            return Err(CheckoutError::Conflict(
                "kit has no components configured".into(),
            ));
        }
        for comp in &target.kit_components {
            if !comp.is_active {
                return Err(CheckoutError::Conflict(
                    "kit contains an inactive component and cannot be added".into(),
                ));
            }
            if comp.modality == ProductModality::Unique && target_new_qty * comp.quantity > 1 {
                return Err(CheckoutError::Conflict(
                    "kit containing a UNIQUE plant cannot exceed 1 unit".into(),
                ));
            }
        }
    }

    let consolidated = compute_consolidated_sku_demand(resulting_items, offers)?;
    for (sku_id, needed) in consolidated {
        let available = single_sku_available.get(&sku_id).copied().unwrap_or(0);
        if needed > available {
            return Err(CheckoutError::Conflict(format!(
                "requested consolidated quantity ({needed}) exceeds available stock ({available})"
            )));
        }
    }

    Ok(())
}

/// COM-01: Evaluates live catalog/inventory state against each cart item's `seen_offer`
/// WITHOUT silently removing items or reducing quantities.
pub fn evaluate_cart_state(
    items: &[CartItemRecord],
    offers: &HashMap<Uuid, CurrentProductOffer>,
    single_sku_available: &HashMap<Uuid, i32>,
) -> EvaluatedCart {
    let raw_pairs: Vec<(Uuid, i32)> = items.iter().map(|i| (i.product_id, i.quantity)).collect();
    let consolidated = compute_consolidated_sku_demand(&raw_pairs, offers).unwrap_or_default();

    let mut evaluated_items = Vec::with_capacity(items.len());
    let mut all_divergences = Vec::new();
    let mut subtotal = Decimal::ZERO;
    let mut total_units = 0i32;
    let mut has_blocking_divergences = false;
    let mut requires_acceptance = false;

    for item in items {
        let mut item_divergences = Vec::new();

        let Some(offer) = offers.get(&item.product_id) else {
            let div = CartDivergence {
                product_id: item.product_id,
                kind: CartDivergenceKind::ProductUnavailable,
                message: "Produto não encontrado ou indisponível no catálogo.".into(),
                previous_unit_price: Some(item.seen_offer.unit_price),
                current_unit_price: None,
                available_qty: Some(0),
            };
            has_blocking_divergences = true;
            item_divergences.push(div.clone());
            all_divergences.push(div);

            evaluated_items.push(EvaluatedCartItem {
                product_id: item.product_id,
                sku: String::new(),
                slug: String::new(),
                commercial_name: "Produto indisponível".into(),
                modality: ProductModality::Standard,
                quantity: item.quantity,
                seen_unit_price: item.seen_offer.unit_price,
                current_unit_price: None,
                line_subtotal: Decimal::ZERO,
                promo_applied: false,
                promo_ends_at: None,
                kit_components: Vec::new(),
                primary_image_storage_key: None,
                origin_stand_id: item.origin_stand_id,
                available_qty: 0,
                divergences: item_divergences,
            });
            continue;
        };

        let derived_available = if offer.modality == ProductModality::Kit {
            derive_kit_available_qty(&offer.kit_components, single_sku_available)
        } else {
            single_sku_available
                .get(&offer.product_id)
                .copied()
                .unwrap_or(offer.single_available_qty)
                .max(0)
        };

        let Some(current_price) = offer.current_unit_price.filter(|_| offer.is_active) else {
            let div = CartDivergence {
                product_id: item.product_id,
                kind: CartDivergenceKind::ProductUnavailable,
                message: format!(
                    "{} foi inativado ou arquivado e não pode ser comprado.",
                    offer.commercial_name
                ),
                previous_unit_price: Some(item.seen_offer.unit_price),
                current_unit_price: offer.current_unit_price,
                available_qty: Some(0),
            };
            has_blocking_divergences = true;
            item_divergences.push(div.clone());
            all_divergences.push(div);

            let effective_price = offer
                .current_unit_price
                .unwrap_or(item.seen_offer.unit_price);
            let line_subtotal = round_brl(effective_price * Decimal::from(item.quantity));
            subtotal += line_subtotal;
            total_units += item.quantity;

            evaluated_items.push(EvaluatedCartItem {
                product_id: item.product_id,
                sku: offer.sku.clone(),
                slug: offer.slug.clone(),
                commercial_name: offer.commercial_name.clone(),
                modality: offer.modality,
                quantity: item.quantity,
                seen_unit_price: item.seen_offer.unit_price,
                current_unit_price: offer.current_unit_price,
                line_subtotal,
                promo_applied: offer.promo_applied,
                promo_ends_at: offer.promo_ends_at,
                kit_components: offer.kit_components.clone(),
                primary_image_storage_key: offer.primary_image_storage_key,
                origin_stand_id: item.origin_stand_id,
                available_qty: derived_available,
                divergences: item_divergences,
            });
            continue;
        };

        {
            if item.seen_offer.unit_price != current_price {
                let div = CartDivergence {
                    product_id: item.product_id,
                    kind: CartDivergenceKind::PriceChanged,
                    message: format!(
                        "O preço de {} mudou de R$ {:.2} para R$ {:.2}.",
                        offer.commercial_name, item.seen_offer.unit_price, current_price
                    ),
                    previous_unit_price: Some(item.seen_offer.unit_price),
                    current_unit_price: Some(current_price),
                    available_qty: Some(derived_available),
                };
                requires_acceptance = true;
                item_divergences.push(div.clone());
                all_divergences.push(div);
            } else if item.seen_offer.promo_applied != offer.promo_applied
                || item.seen_offer.promo_ends_at != offer.promo_ends_at
            {
                let div = CartDivergence {
                    product_id: item.product_id,
                    kind: CartDivergenceKind::PromoChanged,
                    message: format!(
                        "As condições promocionais de {} foram atualizadas.",
                        offer.commercial_name
                    ),
                    previous_unit_price: Some(item.seen_offer.unit_price),
                    current_unit_price: Some(current_price),
                    available_qty: Some(derived_available),
                };
                requires_acceptance = true;
                item_divergences.push(div.clone());
                all_divergences.push(div);
            }

            if offer.modality == ProductModality::Kit
                && item.seen_offer.kit_composition_hash != offer.kit_composition_hash
            {
                let div = CartDivergence {
                    product_id: item.product_id,
                    kind: CartDivergenceKind::KitCompositionChanged,
                    message: format!(
                        "A composição do kit {} foi alterada. Revise os componentes antes de confirmar.",
                        offer.commercial_name
                    ),
                    previous_unit_price: Some(item.seen_offer.unit_price),
                    current_unit_price: Some(current_price),
                    available_qty: Some(derived_available),
                };
                requires_acceptance = true;
                item_divergences.push(div.clone());
                all_divergences.push(div);
            }

            // Availability check considering consolidated SKU demand across singles + kits!
            if derived_available <= 0 {
                let div = CartDivergence {
                    product_id: item.product_id,
                    kind: CartDivergenceKind::OutOfStock,
                    message: format!("{} está esgotado no momento.", offer.commercial_name),
                    previous_unit_price: Some(item.seen_offer.unit_price),
                    current_unit_price: Some(current_price),
                    available_qty: Some(0),
                };
                has_blocking_divergences = true;
                item_divergences.push(div.clone());
                all_divergences.push(div);
            } else {
                let exceeds_consolidated = if offer.modality == ProductModality::Kit {
                    offer.kit_components.iter().any(|c| {
                        let need = consolidated.get(&c.component_id).copied().unwrap_or(0);
                        let avail = single_sku_available
                            .get(&c.component_id)
                            .copied()
                            .unwrap_or(c.available_qty);
                        need > avail
                    })
                } else {
                    let need = consolidated.get(&offer.product_id).copied().unwrap_or(0);
                    need > derived_available
                };

                if item.quantity > derived_available || exceeds_consolidated {
                    let div = CartDivergence {
                        product_id: item.product_id,
                        kind: CartDivergenceKind::InsufficientStock,
                        message: format!(
                            "Estoque insuficiente para {} (disponível atual: {} un., considerando itens e kits no carrinho).",
                            offer.commercial_name, derived_available
                        ),
                        previous_unit_price: Some(item.seen_offer.unit_price),
                        current_unit_price: Some(current_price),
                        available_qty: Some(derived_available),
                    };
                    has_blocking_divergences = true;
                    item_divergences.push(div.clone());
                    all_divergences.push(div);
                }
            }
        }

        let effective_price = offer
            .current_unit_price
            .unwrap_or(item.seen_offer.unit_price);
        let line_subtotal = round_brl(effective_price * Decimal::from(item.quantity));
        subtotal += line_subtotal;
        total_units += item.quantity;

        evaluated_items.push(EvaluatedCartItem {
            product_id: item.product_id,
            sku: offer.sku.clone(),
            slug: offer.slug.clone(),
            commercial_name: offer.commercial_name.clone(),
            modality: offer.modality,
            quantity: item.quantity,
            seen_unit_price: item.seen_offer.unit_price,
            current_unit_price: offer.current_unit_price,
            line_subtotal,
            promo_applied: offer.promo_applied,
            promo_ends_at: offer.promo_ends_at,
            kit_components: offer.kit_components.clone(),
            primary_image_storage_key: offer.primary_image_storage_key,
            origin_stand_id: item.origin_stand_id,
            available_qty: derived_available,
            divergences: item_divergences,
        });
    }

    EvaluatedCart {
        items: evaluated_items,
        divergences: all_divergences,
        subtotal: round_brl(subtotal),
        total_units,
        has_blocking_divergences,
        requires_acceptance,
    }
}

fn derive_kit_available_qty(
    components: &[CartKitComponentView],
    single_sku_available: &HashMap<Uuid, i32>,
) -> i32 {
    if components.is_empty() {
        return 0;
    }
    let mut min_kits = i32::MAX;
    for comp in components {
        if !comp.is_active || comp.quantity <= 0 {
            return 0;
        }
        let avail = single_sku_available
            .get(&comp.component_id)
            .copied()
            .unwrap_or(comp.available_qty)
            .max(0);
        min_kits = min_kits.min(avail / comp.quantity);
    }
    if min_kits == i32::MAX { 0 } else { min_kits }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedCartItemPlan {
    pub product_id: Uuid,
    pub quantity: i32,
    pub seen_offer: SeenOffer,
    pub origin_stand_id: Option<Uuid>,
    pub offer_diverged_between_carts: bool,
}

/// COM-02: Pure merge planner when an authenticated customer logs in with an active anonymous cart.
/// - Sums STANDARD/KIT quantities.
/// - Caps UNIQUE items at maximum 1 unit.
/// - Preserves unavailable items so warnings are shown instead of silent deletion.
/// - When seen offers differ between anonymous and customer carts, preserves a diverging seen_offer
///   (specifically the one differing from `current_offers`, if any) so explicit review is required.
pub fn plan_cart_merge(
    customer_items: &[CartItemRecord],
    anon_items: &[CartItemRecord],
    modalities: &HashMap<Uuid, ProductModality>,
    current_offers: &HashMap<Uuid, SeenOffer>,
) -> Result<Vec<MergedCartItemPlan>, CheckoutError> {
    let mut merged: BTreeMap<Uuid, MergedCartItemPlan> = BTreeMap::new();

    for item in customer_items {
        merged.insert(
            item.product_id,
            MergedCartItemPlan {
                product_id: item.product_id,
                quantity: item.quantity,
                seen_offer: item.seen_offer.clone(),
                origin_stand_id: item.origin_stand_id,
                offer_diverged_between_carts: false,
            },
        );
    }

    for anon in anon_items {
        let modality = modalities
            .get(&anon.product_id)
            .copied()
            .unwrap_or(ProductModality::Standard);

        if let Some(existing) = merged.get_mut(&anon.product_id) {
            let next_qty = if modality == ProductModality::Unique {
                1
            } else {
                existing
                    .quantity
                    .checked_add(anon.quantity)
                    .ok_or_else(|| CheckoutError::InvalidInput("merged quantity overflow".into()))?
            };
            existing.quantity = next_qty;
            if existing.origin_stand_id.is_none() {
                existing.origin_stand_id = anon.origin_stand_id;
            }
            if existing.seen_offer != anon.seen_offer {
                existing.offer_diverged_between_carts = true;
                // Keep whichever seen_offer forces a visible divergence against live offer (COM-02).
                if let Some(live) = current_offers.get(&anon.product_id)
                    && existing.seen_offer == *live
                {
                    existing.seen_offer = anon.seen_offer.clone();
                }
            }
        } else {
            let qty = if modality == ProductModality::Unique {
                1
            } else {
                anon.quantity
            };
            merged.insert(
                anon.product_id,
                MergedCartItemPlan {
                    product_id: anon.product_id,
                    quantity: qty,
                    seen_offer: anon.seen_offer.clone(),
                    origin_stand_id: anon.origin_stand_id,
                    offer_diverged_between_carts: false,
                },
            );
        }
    }

    Ok(merged.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_offer(
        product_id: Uuid,
        modality: ProductModality,
        price: Decimal,
        avail: i32,
    ) -> CurrentProductOffer {
        CurrentProductOffer {
            product_id,
            sku: format!("SKU-{}", &product_id.to_string()[..6]),
            slug: format!("slug-{}", &product_id.to_string()[..6]),
            commercial_name: "Planta Teste".into(),
            modality,
            is_active: true,
            current_unit_price: Some(price),
            promo_applied: false,
            promo_ends_at: None,
            kit_composition_hash: None,
            kit_components: Vec::new(),
            single_available_qty: avail,
            primary_image_storage_key: None,
        }
    }

    #[test]
    fn cart_fsm_blocks_terminal_reopening() {
        assert!(CartStatus::Active.can_transition_to(CartStatus::Converted));
        assert!(CartStatus::Active.can_transition_to(CartStatus::Expired));
        assert!(!CartStatus::Converted.can_transition_to(CartStatus::Active));
        assert!(!CartStatus::Expired.can_transition_to(CartStatus::Active));
        assert!(CartStatus::Converted.is_terminal());
        assert!(CartStatus::Expired.is_terminal());
    }

    #[test]
    fn kit_composition_change_with_same_price_triggers_divergence_com01() {
        let now = Utc::now();
        let cart_id = Uuid::new_v4();
        let kit_id = Uuid::new_v4();
        let comp_a = Uuid::new_v4();
        let comp_b = Uuid::new_v4();
        let comp_c = Uuid::new_v4();

        let old_hash = compute_kit_composition_hash(&[(comp_a, 1), (comp_b, 1)]);
        let new_hash = compute_kit_composition_hash(&[(comp_a, 1), (comp_c, 1)]);
        assert_ne!(old_hash, new_hash);

        let item = CartItemRecord {
            id: Uuid::new_v4(),
            cart_id,
            product_id: kit_id,
            quantity: 1,
            seen_offer: SeenOffer {
                unit_price: Decimal::new(9990, 2),
                promo_applied: false,
                promo_ends_at: None,
                kit_composition_hash: Some(old_hash),
            },
            origin_stand_id: None,
            created_at: now,
            updated_at: now,
        };

        let mut offer = sample_offer(kit_id, ProductModality::Kit, Decimal::new(9990, 2), 0);
        offer.kit_composition_hash = Some(new_hash);
        offer.kit_components = vec![
            CartKitComponentView {
                component_id: comp_a,
                sku: "A".into(),
                commercial_name: "Comp A".into(),
                modality: ProductModality::Standard,
                quantity: 1,
                is_active: true,
                available_qty: 5,
            },
            CartKitComponentView {
                component_id: comp_c,
                sku: "C".into(),
                commercial_name: "Comp C".into(),
                modality: ProductModality::Standard,
                quantity: 1,
                is_active: true,
                available_qty: 5,
            },
        ];

        let mut offers = HashMap::new();
        offers.insert(kit_id, offer);
        let mut avail = HashMap::new();
        avail.insert(comp_a, 5);
        avail.insert(comp_c, 5);

        let eval = evaluate_cart_state(&[item], &offers, &avail);
        assert!(eval.requires_acceptance);
        assert!(!eval.has_blocking_divergences);
        assert_eq!(eval.divergences.len(), 1);
        assert_eq!(
            eval.divergences[0].kind,
            CartDivergenceKind::KitCompositionChanged
        );
        assert_eq!(eval.subtotal, Decimal::new(9990, 2));
    }

    #[test]
    fn consolidated_demand_detects_cross_standalone_and_kit_insufficient_stock() {
        let now = Utc::now();
        let cart_id = Uuid::new_v4();
        let single_id = Uuid::new_v4();
        let kit_id = Uuid::new_v4();
        let kit_hash = compute_kit_composition_hash(&[(single_id, 2)]);

        let single_offer = sample_offer(
            single_id,
            ProductModality::Standard,
            Decimal::new(3000, 2),
            3,
        );
        let mut kit_offer = sample_offer(kit_id, ProductModality::Kit, Decimal::new(5500, 2), 0);
        kit_offer.kit_composition_hash = Some(kit_hash.clone());
        kit_offer.kit_components = vec![CartKitComponentView {
            component_id: single_id,
            sku: "S1".into(),
            commercial_name: "Single".into(),
            modality: ProductModality::Standard,
            quantity: 2,
            is_active: true,
            available_qty: 3,
        }];

        let mut offers = HashMap::new();
        offers.insert(single_id, single_offer);
        offers.insert(kit_id, kit_offer);
        let mut avail = HashMap::new();
        avail.insert(single_id, 3);

        // 2 standalone + 1 kit (2x single) = 4 needed > 3 available!
        let err = validate_cart_mutation_demand(
            kit_id,
            1,
            &[(single_id, 2), (kit_id, 1)],
            &offers,
            &avail,
        );
        assert!(matches!(err, Err(CheckoutError::Conflict(_))));

        // If already in cart and stock dropped, evaluate flags InsufficientStock without removing items
        let items = vec![
            CartItemRecord {
                id: Uuid::new_v4(),
                cart_id,
                product_id: single_id,
                quantity: 2,
                seen_offer: SeenOffer {
                    unit_price: Decimal::new(3000, 2),
                    promo_applied: false,
                    promo_ends_at: None,
                    kit_composition_hash: None,
                },
                origin_stand_id: None,
                created_at: now,
                updated_at: now,
            },
            CartItemRecord {
                id: Uuid::new_v4(),
                cart_id,
                product_id: kit_id,
                quantity: 1,
                seen_offer: SeenOffer {
                    unit_price: Decimal::new(5500, 2),
                    promo_applied: false,
                    promo_ends_at: None,
                    kit_composition_hash: Some(kit_hash),
                },
                origin_stand_id: None,
                created_at: now,
                updated_at: now,
            },
        ];

        let eval = evaluate_cart_state(&items, &offers, &avail);
        assert_eq!(eval.items.len(), 2);
        assert!(eval.has_blocking_divergences);
        assert!(
            eval.divergences
                .iter()
                .all(|d| d.kind == CartDivergenceKind::InsufficientStock)
        );
    }

    #[test]
    fn plan_cart_merge_sums_standard_caps_unique_at_one_and_preserves_offer_divergence() {
        let now = Utc::now();
        let std_id = Uuid::new_v4();
        let unq_id = Uuid::new_v4();
        let c_cart = Uuid::new_v4();
        let a_cart = Uuid::new_v4();

        let cust_items = vec![
            CartItemRecord {
                id: Uuid::new_v4(),
                cart_id: c_cart,
                product_id: std_id,
                quantity: 2,
                seen_offer: SeenOffer {
                    unit_price: Decimal::new(4000, 2),
                    promo_applied: false,
                    promo_ends_at: None,
                    kit_composition_hash: None,
                },
                origin_stand_id: None,
                created_at: now,
                updated_at: now,
            },
            CartItemRecord {
                id: Uuid::new_v4(),
                cart_id: c_cart,
                product_id: unq_id,
                quantity: 1,
                seen_offer: SeenOffer {
                    unit_price: Decimal::new(15000, 2),
                    promo_applied: false,
                    promo_ends_at: None,
                    kit_composition_hash: None,
                },
                origin_stand_id: None,
                created_at: now,
                updated_at: now,
            },
        ];

        let anon_items = vec![
            CartItemRecord {
                id: Uuid::new_v4(),
                cart_id: a_cart,
                product_id: std_id,
                quantity: 3,
                seen_offer: SeenOffer {
                    unit_price: Decimal::new(3500, 2), // older price seen anonymously
                    promo_applied: false,
                    promo_ends_at: None,
                    kit_composition_hash: None,
                },
                origin_stand_id: None,
                created_at: now,
                updated_at: now,
            },
            CartItemRecord {
                id: Uuid::new_v4(),
                cart_id: a_cart,
                product_id: unq_id,
                quantity: 1,
                seen_offer: SeenOffer {
                    unit_price: Decimal::new(15000, 2),
                    promo_applied: false,
                    promo_ends_at: None,
                    kit_composition_hash: None,
                },
                origin_stand_id: None,
                created_at: now,
                updated_at: now,
            },
        ];

        let mut modalities = HashMap::new();
        modalities.insert(std_id, ProductModality::Standard);
        modalities.insert(unq_id, ProductModality::Unique);

        let mut live = HashMap::new();
        live.insert(std_id, cust_items[0].seen_offer.clone());

        let merged = plan_cart_merge(&cust_items, &anon_items, &modalities, &live).unwrap();
        let m_std = merged.iter().find(|i| i.product_id == std_id).unwrap();
        let m_unq = merged.iter().find(|i| i.product_id == unq_id).unwrap();

        assert_eq!(m_std.quantity, 5);
        assert!(m_std.offer_diverged_between_carts);
        assert_eq!(m_std.seen_offer.unit_price, Decimal::new(3500, 2)); // preserves divergence!
        assert_eq!(m_unq.quantity, 1); // UNIQUE capped at 1!
    }
}
