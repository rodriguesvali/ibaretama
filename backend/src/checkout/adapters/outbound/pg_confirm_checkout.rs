use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::catalog::domain::product::{ProductModality, ProductStatus};
use crate::checkout::{
    application::confirm_checkout::{
        ConfirmCheckoutCommand, ConfirmCheckoutRepository, ConfirmedOrderSummary,
        LocalConfirmOutcome, format_brl,
    },
    domain::{
        CheckoutError,
        cart::{
            CartItemRecord, CartKitComponentView, CurrentProductOffer, SeenOffer,
            compute_kit_composition_hash, evaluate_cart_state, round_brl,
        },
    },
};
use crate::inventory::{
    adapters::outbound::pg_repository::insert_movement_in_tx,
    domain::{
        InventoryError,
        operations::{InventoryBalances, MovementType},
        reservation::{
            RequestedProductLine, canonical_reservation_request_hash, consolidate_sku_demand,
        },
    },
};
use crate::orders::domain::{OrderAddressSnapshot, OrderShippingSnapshot};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};
use crate::shipping::domain::{
    BARE_ROOT_NOTICE,
    eligibility::{ShippingPolicy, compute_checkout_quote_hash},
    packaging::PackagePlan,
};

const MAX_TX_RETRIES: usize = 3;

#[derive(Debug, Clone)]
pub struct PgConfirmCheckoutRepository {
    pool: PgPool,
    shipping_policy: ShippingPolicy,
}

enum TxErr {
    Db(sqlx::Error),
    Domain(CheckoutError),
}

impl PgConfirmCheckoutRepository {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            shipping_policy: ShippingPolicy::default(),
        }
    }

    pub fn with_shipping_policy(mut self, shipping_policy: ShippingPolicy) -> Self {
        self.shipping_policy = shipping_policy;
        self
    }

    async fn confirm_once(
        &self,
        cmd: &ConfirmCheckoutCommand,
        request_hash: &str,
        default_provider_mode: &str,
    ) -> Result<LocalConfirmOutcome, TxErr> {
        let mut tx = self.pool.begin().await.map_err(TxErr::Db)?;

        // 1. Idempotency check via confirmation_keys (COM-03 / DAT-03)
        if let Some((stored_hash, order_id)) =
            fetch_confirmation_key_in_tx(&mut tx, cmd.customer_id, &cmd.idempotency_key)
                .await
                .map_err(TxErr::Db)?
        {
            if stored_hash != request_hash {
                return Err(TxErr::Domain(CheckoutError::Conflict(
                    "Idempotency-Key was already used with a different checkout payload".into(),
                )));
            }
            let summary = load_confirmed_summary_in_tx(&mut tx, order_id)
                .await
                .map_err(TxErr::Domain)?;
            tx.commit().await.map_err(TxErr::Db)?;
            return Ok(LocalConfirmOutcome::Confirmed {
                order: summary,
                replayed: true,
            });
        }

        // 2. Existing open reservation check (COM-03 / DOM-08: at most 1 open reservation per customer)
        if let Some((order_id, checkout_url)) =
            find_customer_open_reservation_in_tx(&mut tx, cmd.customer_id)
                .await
                .map_err(TxErr::Db)?
        {
            let summary = load_confirmed_summary_in_tx(&mut tx, order_id)
                .await
                .map_err(TxErr::Domain)?;
            tx.commit().await.map_err(TxErr::Db)?;
            return Ok(LocalConfirmOutcome::ExistingOpenReservation {
                order: summary,
                checkout_url,
            });
        }

        // 3. Load and validate CheckoutQuote owned by customer
        let quote_row = sqlx::query(
            "SELECT cq.id, cq.cart_id, cq.cart_version, cq.customer_id, cq.address_id,
                    cq.shipping_quote_id, cq.selected_service_code, cq.selected_service_name,
                    cq.selected_carrier, cq.estimated_delivery_days, cq.items_subtotal,
                    cq.shipping_amount, cq.total_amount, cq.quote_hash, cq.expires_at,
                    cq.commercial_snapshot->'address' AS quoted_address,
                    cq.commercial_snapshot->>'origin_state' AS origin_state,
                    sq.provider_code, sq.package_snapshot
             FROM checkout_quotes cq
             INNER JOIN shipping_quotes sq ON sq.id = cq.shipping_quote_id
             WHERE cq.id = $1 AND cq.customer_id = $2",
        )
        .bind(cmd.checkout_quote_id)
        .bind(cmd.customer_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(TxErr::Db)?
        .ok_or_else(|| {
            TxErr::Domain(CheckoutError::NotFound(
                "checkout quote not found for customer".into(),
            ))
        })?;

        let quote_expires_at: DateTime<Utc> = quote_row.try_get("expires_at").map_err(TxErr::Db)?;
        if quote_expires_at <= cmd.now {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "Oferta de checkout expirada. Recalcule o frete e revise o pedido antes de confirmar."
                    .into(),
            )));
        }

        let stored_quote_hash: String = quote_row.try_get("quote_hash").map_err(TxErr::Db)?;
        if stored_quote_hash != cmd.quote_hash {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "quote_hash divergente da oferta atual. Revise o checkout antes de confirmar."
                    .into(),
            )));
        }

        let cart_id: Uuid = quote_row.try_get("cart_id").map_err(TxErr::Db)?;
        let expected_cart_version: i64 = quote_row.try_get("cart_version").map_err(TxErr::Db)?;
        let address_id: Uuid = quote_row.try_get("address_id").map_err(TxErr::Db)?;
        let shipping_quote_id: Uuid = quote_row.try_get("shipping_quote_id").map_err(TxErr::Db)?;
        let selected_service_code: String = quote_row
            .try_get("selected_service_code")
            .map_err(TxErr::Db)?;
        let selected_service_name: String = quote_row
            .try_get("selected_service_name")
            .map_err(TxErr::Db)?;
        let selected_carrier: String = quote_row.try_get("selected_carrier").map_err(TxErr::Db)?;
        let estimated_delivery_days: i32 = quote_row
            .try_get("estimated_delivery_days")
            .map_err(TxErr::Db)?;
        let quoted_items_subtotal: Decimal =
            quote_row.try_get("items_subtotal").map_err(TxErr::Db)?;
        let quoted_shipping_amount: Decimal =
            quote_row.try_get("shipping_amount").map_err(TxErr::Db)?;
        let quoted_total_amount: Decimal = quote_row.try_get("total_amount").map_err(TxErr::Db)?;
        let provider_code: String = quote_row.try_get("provider_code").map_err(TxErr::Db)?;
        let package_json: serde_json::Value =
            quote_row.try_get("package_snapshot").map_err(TxErr::Db)?;
        let package_plan: PackagePlan = serde_json::from_value(package_json).map_err(|e| {
            TxErr::Domain(CheckoutError::Internal(format!(
                "invalid package_snapshot JSON on shipping quote: {e}"
            )))
        })?;

        // 4. Lock the ACTIVE cart and verify version + zero pending divergences
        let cart_row = sqlx::query(
            "SELECT id, status::text AS status, version, expires_at
             FROM carts
             WHERE id = $1 AND customer_id = $2
             FOR UPDATE",
        )
        .bind(cart_id)
        .bind(cmd.customer_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(TxErr::Db)?
        .ok_or_else(|| TxErr::Domain(CheckoutError::Conflict("active cart not found".into())))?;

        let cart_status: String = cart_row.try_get("status").map_err(TxErr::Db)?;
        let cart_version: i64 = cart_row.try_get("version").map_err(TxErr::Db)?;
        let cart_expires_at: DateTime<Utc> = cart_row.try_get("expires_at").map_err(TxErr::Db)?;

        // Re-check confirmation_keys after acquiring the cart lock so concurrent double-clicks
        // replay the committed order instead of failing with 409 on the now-CONVERTED cart (COM-03).
        if let Some((stored_hash, order_id)) =
            fetch_confirmation_key_in_tx(&mut tx, cmd.customer_id, &cmd.idempotency_key)
                .await
                .map_err(TxErr::Db)?
        {
            if stored_hash != request_hash {
                return Err(TxErr::Domain(CheckoutError::Conflict(
                    "Idempotency-Key was already used with a different checkout payload".into(),
                )));
            }
            let summary = load_confirmed_summary_in_tx(&mut tx, order_id)
                .await
                .map_err(TxErr::Domain)?;
            tx.commit().await.map_err(TxErr::Db)?;
            return Ok(LocalConfirmOutcome::Confirmed {
                order: summary,
                replayed: true,
            });
        }

        if cart_status != "ACTIVE" || cart_expires_at <= cmd.now {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "O carrinho nao esta mais ativo para confirmacao.".into(),
            )));
        }
        if cart_version != expected_cart_version {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "O carrinho foi alterado apos a cotacao. Gere uma nova cotacao antes de confirmar."
                    .into(),
            )));
        }

        // Load address owned by customer to build immutable address snapshot
        let addr_row = sqlx::query(
            "SELECT a.recipient_name, a.postal_code, a.street, a.number,
                    a.complement, a.neighborhood, a.city, a.state
             FROM addresses a
             INNER JOIN customer_profiles cp ON cp.id = a.customer_profile_id
             WHERE a.id = $1 AND cp.user_id = $2
             FOR SHARE OF a",
        )
        .bind(address_id)
        .bind(cmd.customer_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(TxErr::Db)?
        .ok_or_else(|| {
            TxErr::Domain(CheckoutError::Conflict(
                "Endereco selecionado na cotacao nao existe mais. Selecione um endereco valido."
                    .into(),
            ))
        })?;

        let address_snapshot = OrderAddressSnapshot {
            recipient_name: addr_row.try_get("recipient_name").map_err(TxErr::Db)?,
            postal_code: addr_row.try_get("postal_code").map_err(TxErr::Db)?,
            street: addr_row.try_get("street").map_err(TxErr::Db)?,
            number: addr_row.try_get("number").map_err(TxErr::Db)?,
            complement: addr_row.try_get("complement").map_err(TxErr::Db)?,
            neighborhood: addr_row.try_get("neighborhood").map_err(TxErr::Db)?,
            city: addr_row.try_get("city").map_err(TxErr::Db)?,
            state: addr_row.try_get("state").map_err(TxErr::Db)?,
        };

        let quoted_address: Option<serde_json::Value> =
            quote_row.try_get("quoted_address").map_err(TxErr::Db)?;
        let quoted_address = quoted_address
            .and_then(|value| serde_json::from_value::<OrderAddressSnapshot>(value).ok());
        if quoted_address.as_ref() != Some(&address_snapshot) {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "O endereço mudou após a cotação. Recalcule o frete antes de confirmar.".into(),
            )));
        }

        if !self
            .shipping_policy
            .allows_service_code(&selected_service_code)
            || !self
                .shipping_policy
                .allows_delivery_days(estimated_delivery_days)
        {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "O frete cotado não está mais disponível para este endereço. Recalcule o frete."
                    .into(),
            )));
        }

        let origin_state: Option<String> = quote_row.try_get("origin_state").map_err(TxErr::Db)?;
        let has_explicit_rules: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM shipping_eligibility_rules
                WHERE provider_code = $1 AND allowed_origin_state = $2
                  AND is_active = TRUE AND bare_root_confirmed = TRUE
             )",
        )
        .bind(&provider_code)
        .bind(origin_state.as_deref())
        .fetch_one(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        if has_explicit_rules {
            let rule_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM shipping_eligibility_rules
                 WHERE provider_code = $1 AND service_code = $2 AND allowed_origin_state = $3
                   AND $4::text = ANY(allowed_destination_states) AND is_active AND bare_root_confirmed
                   AND $5 <= max_transit_days
                 FOR SHARE",
            )
            .bind(&provider_code)
            .bind(&selected_service_code)
            .bind(origin_state)
            .bind(&address_snapshot.state)
            .bind(estimated_delivery_days)
            .fetch_optional(&mut *tx)
            .await
            .map_err(TxErr::Db)?;
            if rule_id.is_none() {
                return Err(TxErr::Domain(CheckoutError::Conflict(
                    "O frete cotado não está mais disponível para este endereço. Recalcule o frete."
                        .into(),
                )));
            }
        }

        // Load cart items
        let cart_item_rows = sqlx::query(
            "SELECT id, product_id, quantity, seen_unit_price, seen_promo_applied,
                    seen_promo_ends_at, seen_kit_composition_hash, origin_stand_id,
                    created_at, updated_at
             FROM cart_items
             WHERE cart_id = $1
             ORDER BY created_at ASC, id ASC",
        )
        .bind(cart_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        if cart_item_rows.is_empty() {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "Carrinho vazio nao pode ser confirmado.".into(),
            )));
        }

        let mut persisted_items = Vec::with_capacity(cart_item_rows.len());
        let mut requested_lines = Vec::with_capacity(cart_item_rows.len());
        let mut prod_ids = Vec::with_capacity(cart_item_rows.len());

        for r in cart_item_rows {
            let product_id: Uuid = r.try_get("product_id").map_err(TxErr::Db)?;
            let quantity: i32 = r.try_get("quantity").map_err(TxErr::Db)?;
            prod_ids.push(product_id);
            requested_lines.push(RequestedProductLine {
                product_id,
                quantity,
            });
            persisted_items.push(CartItemRecord {
                id: r.try_get("id").map_err(TxErr::Db)?,
                cart_id,
                product_id,
                quantity,
                seen_offer: SeenOffer {
                    unit_price: r.try_get("seen_unit_price").map_err(TxErr::Db)?,
                    promo_applied: r.try_get("seen_promo_applied").map_err(TxErr::Db)?,
                    promo_ends_at: r.try_get("seen_promo_ends_at").map_err(TxErr::Db)?,
                    kit_composition_hash: r
                        .try_get("seen_kit_composition_hash")
                        .map_err(TxErr::Db)?,
                },
                origin_stand_id: r.try_get("origin_stand_id").map_err(TxErr::Db)?,
                created_at: r.try_get("created_at").map_err(TxErr::Db)?,
                updated_at: r.try_get("updated_at").map_err(TxErr::Db)?,
            });
        }

        // Load live catalog snapshots + kit components to revalidate quote_hash & build immutable OrderItems
        let live =
            load_live_offers_and_demands_in_tx(&mut tx, &prod_ids, &persisted_items, cmd.now)
                .await?;

        let evaluated =
            evaluate_cart_state(&persisted_items, &live.offers_map, &live.single_sku_avail);
        if evaluated.has_blocking_divergences || evaluated.requires_acceptance {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "Preco, composicao ou disponibilidade do carrinho mudou antes da confirmacao. Revise e aceite os novos valores (COM-01/COM-03)."
                    .into(),
            )));
        }

        let live_items_subtotal = round_brl(evaluated.subtotal);
        let live_total_amount = round_brl(live_items_subtotal + quoted_shipping_amount);
        if live_items_subtotal != quoted_items_subtotal || live_total_amount != quoted_total_amount
        {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "Valores comerciais divergiram da cotacao. Recalcule o checkout antes de confirmar."
                    .into(),
            )));
        }

        let fingerprints: Vec<(Uuid, i32, Decimal, Option<&str>)> = evaluated
            .items
            .iter()
            .map(|item| {
                let unit = item.current_unit_price.unwrap_or(item.seen_unit_price);
                let kh = live
                    .offers_map
                    .get(&item.product_id)
                    .and_then(|o| o.kit_composition_hash.as_deref());
                (item.product_id, item.quantity, unit, kh)
            })
            .collect();

        let recomputed_quote_hash = compute_checkout_quote_hash(
            cart_id,
            cart_version,
            cmd.customer_id,
            address_id,
            shipping_quote_id,
            &selected_service_code,
            live_items_subtotal,
            quoted_shipping_amount,
            live_total_amount,
            &fingerprints,
        );
        if recomputed_quote_hash != stored_quote_hash {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "A oferta comercial foi invalidada por alteracao concorrente. Gere uma nova cotacao e confirme novamente."
                    .into(),
            )));
        }

        // 5. Consolidate SKU demand & lock inventories in strict global ascending product_id order (DAT-02)
        let demands = consolidate_sku_demand(&live.expanded_demands)
            .map_err(|e| TxErr::Domain(map_inv_err(e)))?;

        let mut locked_balances: Vec<(Uuid, i32, InventoryBalances, InventoryBalances)> =
            Vec::with_capacity(demands.len());
        for demand in &demands {
            let inv_row = sqlx::query(
                "SELECT physical_qty, reserved_qty, sold_qty, reserved_deficit_qty, sold_deficit_qty
                 FROM inventories
                 WHERE product_id = $1
                 FOR UPDATE",
            )
            .bind(demand.product_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(TxErr::Db)?
            .ok_or_else(|| {
                TxErr::Domain(CheckoutError::Conflict(format!(
                    "product {} has no available stock",
                    demand.product_id
                )))
            })?;

            let before = InventoryBalances::new(
                inv_row.try_get("physical_qty").map_err(TxErr::Db)?,
                inv_row.try_get("reserved_qty").map_err(TxErr::Db)?,
                inv_row.try_get("sold_qty").map_err(TxErr::Db)?,
                inv_row.try_get("reserved_deficit_qty").map_err(TxErr::Db)?,
                inv_row.try_get("sold_deficit_qty").map_err(TxErr::Db)?,
            )
            .map_err(|e| TxErr::Domain(map_inv_err(e)))?;

            let after = match before.apply_reserve(demand.quantity) {
                Ok(after) => after,
                Err(err) => {
                    // Concurrent duplicate Idempotency-Key double-click may have committed while waiting on FOR UPDATE.
                    if let Some((stored_hash, existing_order_id)) =
                        fetch_confirmation_key_in_tx(&mut tx, cmd.customer_id, &cmd.idempotency_key)
                            .await
                            .map_err(TxErr::Db)?
                    {
                        if stored_hash != request_hash {
                            return Err(TxErr::Domain(CheckoutError::Conflict(
                                "Idempotency-Key was already used with a different checkout payload"
                                    .into(),
                            )));
                        }
                        let summary = load_confirmed_summary_in_tx(&mut tx, existing_order_id)
                            .await
                            .map_err(TxErr::Domain)?;
                        tx.commit().await.map_err(TxErr::Db)?;
                        return Ok(LocalConfirmOutcome::Confirmed {
                            order: summary,
                            replayed: true,
                        });
                    }
                    return Err(TxErr::Domain(map_inv_err(err)));
                }
            };
            locked_balances.push((demand.product_id, demand.quantity, before, after));
        }

        // 6. Convert Cart -> CONVERTED
        sqlx::query(
            "UPDATE carts
             SET status = 'CONVERTED'::cart_status,
                 version = version + 1,
                 converted_at = $2,
                 updated_at = $2
             WHERE id = $1 AND status = 'ACTIVE'::cart_status",
        )
        .bind(cart_id)
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        // 7. Create Order + immutable OrderItems + OrderKitComponents + initial OrderEvent
        let seq_num: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
            .fetch_one(&mut *tx)
            .await
            .map_err(TxErr::Db)?;
        let public_number = format!("IBA-{seq_num:08}");
        let order_id = Uuid::new_v4();

        let shipping_snapshot = OrderShippingSnapshot {
            provider_code,
            service_code: selected_service_code,
            service_name: selected_service_name,
            carrier: selected_carrier,
            estimated_delivery_days,
            box_profile_code: package_plan.box_code,
            packaging_rule_version: package_plan.rule_version,
            gross_weight_grams: package_plan.gross_weight_grams,
            outer_length_cm: package_plan.outer_length_cm,
            outer_width_cm: package_plan.outer_width_cm,
            outer_height_cm: package_plan.outer_height_cm,
            bare_root_notice: BARE_ROOT_NOTICE.to_string(),
        };

        sqlx::query(
            "INSERT INTO orders (
                id, public_number, customer_id, cart_id, checkout_quote_id,
                status, version, currency, items_subtotal, shipping_amount, total_amount,
                address_snapshot, shipping_snapshot, terms_version, accepted_at,
                created_at, updated_at
             ) VALUES (
                $1, $2, $3, $4, $5,
                'PENDING_PAYMENT'::order_status, 1, 'BRL', $6, $7, $8,
                $9, $10, $11, $12, $12, $12
             )",
        )
        .bind(order_id)
        .bind(&public_number)
        .bind(cmd.customer_id)
        .bind(cart_id)
        .bind(cmd.checkout_quote_id)
        .bind(live_items_subtotal)
        .bind(quoted_shipping_amount)
        .bind(live_total_amount)
        .bind(serde_json::to_value(&address_snapshot).unwrap_or_else(|_| json!({})))
        .bind(serde_json::to_value(&shipping_snapshot).unwrap_or_else(|_| json!({})))
        .bind(&cmd.terms_version)
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        for eval_item in &evaluated.items {
            let order_item_id = Uuid::new_v4();
            let unit_price = eval_item
                .current_unit_price
                .unwrap_or(eval_item.seen_unit_price);
            let offer = &live.offers_map[&eval_item.product_id];
            let persisted = persisted_items
                .iter()
                .find(|p| p.product_id == eval_item.product_id);
            let primary_img_str = eval_item.primary_image_storage_key.map(|k| k.to_string());

            sqlx::query(
                "INSERT INTO order_items (
                    id, order_id, product_id, sku, product_name, modality,
                    quantity, unit_price, subtotal, promo_applied,
                    primary_image_storage_key, origin_stand_id, kit_composition_hash, created_at,
                    unit_cost_snapshot
                 ) VALUES (
                    $1, $2, $3, $4, $5, $6::product_modality,
                    $7, $8, $9, $10, $11, $12, $13, $14, $15
                 )",
            )
            .bind(order_item_id)
            .bind(order_id)
            .bind(eval_item.product_id)
            .bind(&eval_item.sku)
            .bind(&eval_item.commercial_name)
            .bind(modality_to_db(eval_item.modality))
            .bind(eval_item.quantity)
            .bind(unit_price)
            .bind(eval_item.line_subtotal)
            .bind(offer.promo_applied)
            .bind(&primary_img_str)
            .bind(persisted.and_then(|p| p.origin_stand_id))
            .bind(&offer.kit_composition_hash)
            .bind(cmd.now)
            .bind(live.unit_costs[&eval_item.product_id])
            .execute(&mut *tx)
            .await
            .map_err(TxErr::Db)?;

            if let Some(components) = live.kit_detail_map.get(&eval_item.product_id) {
                for comp in components {
                    let total_qty = comp.quantity * eval_item.quantity;
                    sqlx::query(
                        "INSERT INTO order_kit_components (
                            order_item_id, component_product_id, component_sku, component_name,
                            component_modality, quantity_per_kit, total_quantity
                         ) VALUES (
                            $1, $2, $3, $4, $5::product_modality, $6, $7
                         )",
                    )
                    .bind(order_item_id)
                    .bind(comp.component_product_id)
                    .bind(&comp.component_sku)
                    .bind(&comp.component_name)
                    .bind(&comp.component_modality)
                    .bind(comp.quantity)
                    .bind(total_qty)
                    .execute(&mut *tx)
                    .await
                    .map_err(TxErr::Db)?;
                }
            }
        }

        sqlx::query(
            "INSERT INTO order_events (
                id, order_id, event_type, from_status, to_status,
                actor_type, actor_id, note, metadata, created_at
             ) VALUES (
                $1, $2, 'ORDER_CREATED', NULL, 'PENDING_PAYMENT'::order_status,
                'CUSTOMER', $3, 'Pedido criado e estoque reservado atomicamente', $4, $5
             )",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(cmd.customer_id)
        .bind(json!({
            "public_number": &public_number,
            "terms_version": &cmd.terms_version,
            "total_amount": format_brl(live_total_amount),
        }))
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        // 8. Persist idempotency confirmation_key
        sqlx::query(
            "INSERT INTO confirmation_keys (id, customer_id, idempotency_key, request_hash, order_id, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(Uuid::new_v4())
        .bind(cmd.customer_id)
        .bind(&cmd.idempotency_key)
        .bind(request_hash)
        .bind(order_id)
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        // 9. Create StockReservation + reservation_items + update inventories + RESERVE movements in same ACID tx!
        let ttl_minutes: i32 = sqlx::query_scalar(
            "SELECT reservation_ttl_minutes FROM inventory_settings WHERE id = TRUE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        let reservation_id = Uuid::new_v4();
        let reservation_expires_at = cmd.now + Duration::minutes(i64::from(ttl_minutes));
        let res_req_hash =
            canonical_reservation_request_hash(cmd.customer_id, order_id, &requested_lines);
        let res_idem_key = format!("order:{order_id}");

        sqlx::query(
            "INSERT INTO stock_reservations (
                id, customer_id, order_id, idempotency_key, request_hash,
                status, version, expires_at, created_at, updated_at
             ) VALUES (
                $1, $2, $3, $4, $5,
                'ACTIVE'::reservation_status, 1, $6, $7, $7
             )",
        )
        .bind(reservation_id)
        .bind(cmd.customer_id)
        .bind(order_id)
        .bind(&res_idem_key)
        .bind(&res_req_hash)
        .bind(reservation_expires_at)
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        for (product_id, quantity, before, after) in locked_balances {
            sqlx::query(
                "INSERT INTO reservation_items (reservation_id, product_id, quantity, deficit_qty)
                 VALUES ($1, $2, $3, 0)",
            )
            .bind(reservation_id)
            .bind(product_id)
            .bind(quantity)
            .execute(&mut *tx)
            .await
            .map_err(TxErr::Db)?;

            sqlx::query(
                "UPDATE inventories
                 SET reserved_qty = $2, updated_at = $3
                 WHERE product_id = $1",
            )
            .bind(product_id)
            .bind(after.reserved)
            .bind(cmd.now)
            .execute(&mut *tx)
            .await
            .map_err(TxErr::Db)?;

            insert_movement_in_tx(
                &mut tx,
                product_id,
                MovementType::Reserve,
                quantity,
                before,
                after,
                "USER",
                Some(cmd.customer_id),
                &format!("Reserva de estoque para pedido {public_number}"),
                Some(reservation_id),
                Some(order_id),
            )
            .await
            .map_err(|e| TxErr::Domain(map_inv_err(e)))?;
        }

        // 10. Create durable PaymentIntent (PENDING_INIT) atomically inside local transaction!
        let payment_intent_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO payment_intents (
                id, order_id, customer_id, provider_code, provider_mode,
                currency, expected_amount, status, created_at, updated_at
             ) VALUES (
                $1, $2, $3, 'MERCADO_PAGO', $4,
                'BRL', $5, 'PENDING_INIT'::payment_intent_status, $6, $6
             )",
        )
        .bind(payment_intent_id)
        .bind(order_id)
        .bind(cmd.customer_id)
        .bind(default_provider_mode)
        .bind(live_total_amount)
        .bind(cmd.now)
        .execute(&mut *tx)
        .await
        .map_err(TxErr::Db)?;

        // 11. Business audit (never logs secrets/PII)
        let entry = AuditEntry::new(
            AuditActor::User(cmd.customer_id),
            "ORDER_CONFIRMED",
            "order",
            order_id.to_string(),
        )
        .and_then(|e| {
            e.with_request_id(cmd.request_id.clone())
                .with_metadata(json!({
                    "public_number": &public_number,
                    "reservation_id": reservation_id,
                    "total_amount": format_brl(live_total_amount),
                    "currency": "BRL",
                }))
        })
        .map_err(|e| TxErr::Domain(CheckoutError::Internal(e.to_string())))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &entry)
            .await
            .map_err(|e| TxErr::Domain(CheckoutError::Internal(e.to_string())))?;

        tx.commit().await.map_err(TxErr::Db)?;

        Ok(LocalConfirmOutcome::Confirmed {
            order: ConfirmedOrderSummary {
                order_id,
                public_number,
                status: "PENDING_PAYMENT".to_string(),
                currency: "BRL".to_string(),
                items_subtotal: format_brl(live_items_subtotal),
                shipping_amount: format_brl(quoted_shipping_amount),
                total_amount: format_brl(live_total_amount),
                reservation_id,
                reservation_status: "ACTIVE".to_string(),
                reservation_expires_at,
            },
            replayed: false,
        })
    }
}

impl ConfirmCheckoutRepository for PgConfirmCheckoutRepository {
    async fn confirm_checkout_atomically(
        &self,
        cmd: &ConfirmCheckoutCommand,
        request_hash: &str,
        default_provider_mode: &str,
    ) -> Result<LocalConfirmOutcome, CheckoutError> {
        for attempt in 0..MAX_TX_RETRIES {
            match self
                .confirm_once(cmd, request_hash, default_provider_mode)
                .await
            {
                Ok(outcome) => return Ok(outcome),
                Err(TxErr::Domain(err)) => return Err(err),
                Err(TxErr::Db(db_err)) => {
                    if let Some(code) = db_err.as_database_error().and_then(|e| e.code()) {
                        // Retry serialization/deadlock or unique conflict from concurrent double-click
                        if (code == "40001" || code == "40P01" || code == "23505")
                            && attempt + 1 < MAX_TX_RETRIES
                        {
                            continue;
                        }
                        if code == "23505" {
                            return Err(CheckoutError::Conflict(
                                "Confirmacao concorrente detectada. Verifique seus pedidos em aberto."
                                    .into(),
                            ));
                        }
                    }
                    return Err(CheckoutError::Internal(format!(
                        "confirm checkout transaction failed: {db_err}"
                    )));
                }
            }
        }
        Err(CheckoutError::Conflict(
            "Nao foi possivel confirmar o pedido devido a concorrencia. Tente novamente.".into(),
        ))
    }
}

struct KitComponentDetail {
    component_product_id: Uuid,
    component_sku: String,
    component_name: String,
    component_modality: String,
    quantity: i32,
}

struct LiveOffersBundle {
    offers_map: HashMap<Uuid, CurrentProductOffer>,
    unit_costs: HashMap<Uuid, Option<Decimal>>,
    single_sku_avail: HashMap<Uuid, i32>,
    kit_detail_map: HashMap<Uuid, Vec<KitComponentDetail>>,
    expanded_demands: Vec<(Uuid, i32, bool)>,
}

async fn load_live_offers_and_demands_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    prod_ids: &[Uuid],
    persisted_items: &[CartItemRecord],
    now: DateTime<Utc>,
) -> Result<LiveOffersBundle, TxErr> {
    let prod_rows = sqlx::query(
        "SELECT p.id, p.sku, p.slug, p.commercial_name, p.modality::text AS modality,
                p.status::text AS status, p.price_regular, p.price_promo,
                p.promo_starts_at, p.promo_ends_at, p.cost_price,
                COALESCE(i.physical_qty - i.reserved_qty - i.sold_qty, 0)::int AS available_qty,
                img.storage_key AS primary_image_storage_key
         FROM products p
         LEFT JOIN inventories i ON i.product_id = p.id
         LEFT JOIN product_images img ON img.product_id = p.id AND img.is_primary = TRUE
         WHERE p.id = ANY($1)",
    )
    .bind(prod_ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(TxErr::Db)?;

    let comp_rows = sqlx::query(
        "SELECT kc.kit_id, kc.component_id, kc.quantity,
                cp.sku AS component_sku, cp.commercial_name AS component_name,
                cp.modality::text AS component_modality, cp.status::text AS component_status,
                cp.cost_price AS component_cost,
                COALESCE(ci.physical_qty - ci.reserved_qty - ci.sold_qty, 0)::int AS component_available_qty
         FROM kit_components kc
         INNER JOIN products cp ON cp.id = kc.component_id
         LEFT JOIN inventories ci ON ci.product_id = cp.id
         WHERE kc.kit_id = ANY($1)
         ORDER BY kc.component_id ASC",
    )
    .bind(prod_ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(TxErr::Db)?;

    let mut kit_detail_map: HashMap<Uuid, Vec<KitComponentDetail>> = HashMap::new();
    let mut kit_views_map: HashMap<Uuid, Vec<CartKitComponentView>> = HashMap::new();
    let mut single_sku_avail: HashMap<Uuid, i32> = HashMap::new();

    let mut kit_costs = HashMap::new();
    for crow in comp_rows {
        let kit_id: Uuid = crow.try_get("kit_id").map_err(TxErr::Db)?;
        let component_id: Uuid = crow.try_get("component_id").map_err(TxErr::Db)?;
        let quantity: i32 = crow.try_get("quantity").map_err(TxErr::Db)?;
        let component_cost: Option<Decimal> = crow.try_get("component_cost").map_err(TxErr::Db)?;
        let total = kit_costs.entry(kit_id).or_insert(Some(Decimal::ZERO));
        *total = total
            .zip(component_cost)
            .map(|(sum, cost)| sum + cost * Decimal::from(quantity));
        let component_sku: String = crow.try_get("component_sku").map_err(TxErr::Db)?;
        let component_name: String = crow.try_get("component_name").map_err(TxErr::Db)?;
        let component_modality: String = crow.try_get("component_modality").map_err(TxErr::Db)?;
        let component_status: String = crow.try_get("component_status").map_err(TxErr::Db)?;
        let component_available_qty: i32 = crow
            .try_get::<i32, _>("component_available_qty")
            .map_err(TxErr::Db)?
            .max(0);

        single_sku_avail.insert(component_id, component_available_qty);
        let parsed_mod = parse_modality(&component_modality)?;
        kit_detail_map
            .entry(kit_id)
            .or_default()
            .push(KitComponentDetail {
                component_product_id: component_id,
                component_sku: component_sku.clone(),
                component_name: component_name.clone(),
                component_modality,
                quantity,
            });
        kit_views_map
            .entry(kit_id)
            .or_default()
            .push(CartKitComponentView {
                component_id,
                sku: component_sku,
                commercial_name: component_name,
                modality: parsed_mod,
                quantity,
                is_active: component_status == "ACTIVE",
                available_qty: component_available_qty,
            });
    }

    let mut offers_map = HashMap::with_capacity(prod_rows.len());
    let mut unit_costs = HashMap::with_capacity(prod_rows.len());
    for prow in prod_rows {
        let id: Uuid = prow.try_get("id").map_err(TxErr::Db)?;
        let modality_str: String = prow.try_get("modality").map_err(TxErr::Db)?;
        let status_str: String = prow.try_get("status").map_err(TxErr::Db)?;
        let modality = parse_modality(&modality_str)?;
        let is_active = parse_status(&status_str)? == ProductStatus::Active;

        let price_regular: Option<Decimal> = prow.try_get("price_regular").map_err(TxErr::Db)?;
        let price_promo: Option<Decimal> = prow.try_get("price_promo").map_err(TxErr::Db)?;
        let promo_starts_at: Option<DateTime<Utc>> =
            prow.try_get("promo_starts_at").map_err(TxErr::Db)?;
        let promo_ends_at: Option<DateTime<Utc>> =
            prow.try_get("promo_ends_at").map_err(TxErr::Db)?;

        let promo_active = match (price_promo, promo_starts_at, promo_ends_at) {
            (Some(_), Some(s), Some(e)) => now >= s && now <= e,
            (Some(_), Some(s), None) => now >= s,
            (Some(_), None, Some(e)) => now <= e,
            (Some(_), None, None) => true,
            _ => false,
        };
        let current_unit_price = if promo_active {
            price_promo.or(price_regular)
        } else {
            price_regular
        };

        let (kit_components, kit_composition_hash, single_available_qty, effective_active) =
            if modality == ProductModality::Kit {
                let comps = kit_views_map.get(&id).cloned().unwrap_or_default();
                if comps.is_empty() {
                    (Vec::new(), None, 0, false)
                } else {
                    let all_active = comps.iter().all(|v| v.is_active);
                    let pairs: Vec<(Uuid, i32)> =
                        comps.iter().map(|v| (v.component_id, v.quantity)).collect();
                    let hash = compute_kit_composition_hash(&pairs);
                    (comps, Some(hash), 0, is_active && all_active)
                }
            } else {
                let avail: i32 = prow
                    .try_get::<i32, _>("available_qty")
                    .map_err(TxErr::Db)?
                    .max(0);
                single_sku_avail.insert(id, avail);
                (Vec::new(), None, avail, is_active)
            };

        let cost_price: Option<Decimal> = prow.try_get("cost_price").map_err(TxErr::Db)?;
        unit_costs.insert(
            id,
            cost_price.or_else(|| kit_costs.get(&id).copied().flatten()),
        );
        offers_map.insert(
            id,
            CurrentProductOffer {
                product_id: id,
                sku: prow.try_get("sku").map_err(TxErr::Db)?,
                slug: prow.try_get("slug").map_err(TxErr::Db)?,
                commercial_name: prow.try_get("commercial_name").map_err(TxErr::Db)?,
                modality,
                is_active: effective_active,
                current_unit_price,
                promo_applied: promo_active,
                promo_ends_at: if promo_active { promo_ends_at } else { None },
                kit_composition_hash,
                kit_components,
                single_available_qty,
                primary_image_storage_key: prow
                    .try_get("primary_image_storage_key")
                    .map_err(TxErr::Db)?,
            },
        );
    }

    // Build expanded physical SKU demands (expanding KIT components)
    let mut expanded_demands: Vec<(Uuid, i32, bool)> = Vec::new();
    for item in persisted_items {
        let Some(offer) = offers_map.get(&item.product_id) else {
            return Err(TxErr::Domain(CheckoutError::Conflict(
                "Produto do carrinho nao encontrado.".into(),
            )));
        };
        if offer.modality == ProductModality::Kit {
            let comps = kit_detail_map.get(&item.product_id).ok_or_else(|| {
                TxErr::Domain(CheckoutError::Conflict(
                    "Kit sem componentes ativos configurados.".into(),
                ))
            })?;
            for comp in comps {
                let total_qty = item.quantity.checked_mul(comp.quantity).ok_or_else(|| {
                    TxErr::Domain(CheckoutError::InvalidInput("quantity overflow".into()))
                })?;
                expanded_demands.push((
                    comp.component_product_id,
                    total_qty,
                    comp.component_modality == "UNIQUE",
                ));
            }
        } else {
            expanded_demands.push((
                item.product_id,
                item.quantity,
                offer.modality == ProductModality::Unique,
            ));
        }
    }

    Ok(LiveOffersBundle {
        offers_map,
        unit_costs,
        single_sku_avail,
        kit_detail_map,
        expanded_demands,
    })
}

async fn fetch_confirmation_key_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    customer_id: Uuid,
    idempotency_key: &str,
) -> Result<Option<(String, Uuid)>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT request_hash, order_id
         FROM confirmation_keys
         WHERE customer_id = $1 AND idempotency_key = $2",
    )
    .bind(customer_id)
    .bind(idempotency_key)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(r) => Ok(Some((r.try_get("request_hash")?, r.try_get("order_id")?))),
        None => Ok(None),
    }
}

async fn find_customer_open_reservation_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    customer_id: Uuid,
) -> Result<Option<(Uuid, Option<String>)>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT sr.order_id, pa.checkout_url
         FROM stock_reservations sr
         LEFT JOIN payment_intents pi ON pi.order_id = sr.order_id
         LEFT JOIN payment_attempts pa ON pa.id = pi.active_attempt_id
         WHERE sr.customer_id = $1 AND sr.status IN ('ACTIVE', 'RECONCILING')
         LIMIT 1",
    )
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(r) => Ok(Some((r.try_get("order_id")?, r.try_get("checkout_url")?))),
        None => Ok(None),
    }
}

async fn load_confirmed_summary_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    order_id: Uuid,
) -> Result<ConfirmedOrderSummary, CheckoutError> {
    let row = sqlx::query(
        "SELECT o.id, o.public_number, o.status::text AS status, o.currency,
                o.items_subtotal, o.shipping_amount, o.total_amount,
                sr.id AS reservation_id, sr.status::text AS reservation_status,
                sr.expires_at AS reservation_expires_at
         FROM orders o
         INNER JOIN stock_reservations sr ON sr.order_id = o.id
         WHERE o.id = $1",
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| CheckoutError::Internal(format!("failed to load confirmed order summary: {e}")))?;

    let currency: String = row
        .try_get("currency")
        .map_err(|e| CheckoutError::Internal(e.to_string()))?;
    let items_subtotal: Decimal = row
        .try_get("items_subtotal")
        .map_err(|e| CheckoutError::Internal(e.to_string()))?;
    let shipping_amount: Decimal = row
        .try_get("shipping_amount")
        .map_err(|e| CheckoutError::Internal(e.to_string()))?;
    let total_amount: Decimal = row
        .try_get("total_amount")
        .map_err(|e| CheckoutError::Internal(e.to_string()))?;

    Ok(ConfirmedOrderSummary {
        order_id: row
            .try_get("id")
            .map_err(|e| CheckoutError::Internal(e.to_string()))?,
        public_number: row
            .try_get("public_number")
            .map_err(|e| CheckoutError::Internal(e.to_string()))?,
        status: row
            .try_get("status")
            .map_err(|e| CheckoutError::Internal(e.to_string()))?,
        currency: currency.trim().to_string(),
        items_subtotal: format_brl(items_subtotal),
        shipping_amount: format_brl(shipping_amount),
        total_amount: format_brl(total_amount),
        reservation_id: row
            .try_get("reservation_id")
            .map_err(|e| CheckoutError::Internal(e.to_string()))?,
        reservation_status: row
            .try_get("reservation_status")
            .map_err(|e| CheckoutError::Internal(e.to_string()))?,
        reservation_expires_at: row
            .try_get("reservation_expires_at")
            .map_err(|e| CheckoutError::Internal(e.to_string()))?,
    })
}

fn modality_to_db(m: ProductModality) -> &'static str {
    match m {
        ProductModality::Standard => "STANDARD",
        ProductModality::Unique => "UNIQUE",
        ProductModality::Kit => "KIT",
    }
}

fn parse_modality(s: &str) -> Result<ProductModality, TxErr> {
    match s {
        "STANDARD" => Ok(ProductModality::Standard),
        "UNIQUE" => Ok(ProductModality::Unique),
        "KIT" => Ok(ProductModality::Kit),
        other => Err(TxErr::Domain(CheckoutError::Internal(format!(
            "unknown modality: {other}"
        )))),
    }
}

fn parse_status(s: &str) -> Result<ProductStatus, TxErr> {
    match s {
        "DRAFT" => Ok(ProductStatus::Draft),
        "ACTIVE" => Ok(ProductStatus::Active),
        "INACTIVE" => Ok(ProductStatus::Inactive),
        "ARCHIVED" => Ok(ProductStatus::Archived),
        other => Err(TxErr::Domain(CheckoutError::Internal(format!(
            "unknown status: {other}"
        )))),
    }
}

fn map_inv_err(err: InventoryError) -> CheckoutError {
    match err {
        InventoryError::InvalidInput(m) => CheckoutError::InvalidInput(m),
        InventoryError::NotFound(m) => CheckoutError::NotFound(m),
        InventoryError::Conflict(m) | InventoryError::LatePaymentAfterRelease(m) => {
            CheckoutError::Conflict(m)
        }
        InventoryError::KitHasNoOwnStock => {
            CheckoutError::Conflict("kit has no direct inventory".into())
        }
        InventoryError::Forbidden(m) => CheckoutError::Conflict(m),
        InventoryError::Internal(m) => CheckoutError::Internal(m),
    }
}
