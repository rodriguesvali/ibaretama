pub mod fulfillment_ports;
pub mod ports;
pub mod shipment_service;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde_json::json;
use uuid::Uuid;

use crate::checkout::{application::ports::CartOwner, domain::cart::round_brl};
use crate::shipping::{
    application::ports::{
        CheckoutQuoteRecord, NewCheckoutQuote, NewShippingQuote, SharedShippingProvider,
        ShippingQuoteProviderRequest, ShippingQuoteRecord, ShippingRepository,
    },
    domain::{
        BARE_ROOT_NOTICE, ShippingError, compute_quote_expiration,
        eligibility::{
            compute_checkout_quote_hash, eligible_service_codes_for_route, filter_eligible_options,
        },
        infer_brazilian_state_from_postal_code, normalize_postal_code,
        packaging::select_single_volume_box,
    },
};

#[derive(Clone)]
pub struct ShippingQuoteService<R> {
    repository: R,
    provider: SharedShippingProvider,
    origin_postal_code: String,
    origin_state: String,
}

impl<R: ShippingRepository> ShippingQuoteService<R> {
    pub fn new(
        repository: R,
        provider: SharedShippingProvider,
        origin_postal_code: impl Into<String>,
        origin_state: impl Into<String>,
    ) -> Self {
        Self {
            repository,
            provider,
            origin_postal_code: origin_postal_code.into(),
            origin_state: origin_state.into(),
        }
    }

    /// Public or authenticated estimated shipping quote by CEP for the caller's active cart (LOG-01/02/03).
    /// External provider HTTP call runs strictly outside any database transaction/lock (DOM-10).
    pub async fn quote_cart_by_postal_code(
        &self,
        owner: &CartOwner,
        raw_postal_code: &str,
        explicit_state: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<ShippingQuoteRecord, ShippingError> {
        let dest_cep = normalize_postal_code(raw_postal_code)?;
        let dest_state = match explicit_state {
            Some(st) if st.trim().len() == 2 => st.trim().to_ascii_uppercase(),
            _ => infer_brazilian_state_from_postal_code(&dest_cep)
                .ok_or_else(|| {
                    ShippingError::Unprocessable(
                        "CEP fora das faixas atendidas para envio nacional em raiz nua.".into(),
                    )
                })?
                .to_string(),
        };

        let ctx = self
            .repository
            .load_cart_logistics_context(owner, now)
            .await?
            .ok_or_else(|| {
                ShippingError::Conflict(
                    "Adicione ao menos um item ao carrinho antes de cotar frete.".into(),
                )
            })?;

        if ctx.evaluated.items.is_empty() {
            return Err(ShippingError::Conflict(
                "Adicione ao menos um item ao carrinho antes de cotar frete.".into(),
            ));
        }

        let boxes = self.repository.list_active_box_profiles().await?;
        let package = select_single_volume_box(&ctx.physical_specs, &boxes)?;

        let provider_code = self.provider.provider_code();
        let rules = self
            .repository
            .list_active_eligibility_rules(provider_code, &self.origin_state)
            .await?;

        let allowed_services = eligible_service_codes_for_route(
            &rules,
            provider_code,
            &self.origin_state,
            &dest_state,
        );
        if allowed_services.is_empty() {
            return Err(ShippingError::Unprocessable(format!(
                "Nenhuma modalidade homologada para envio em raiz nua atende o destino {dest_state} no momento (LOG-01)."
            )));
        }

        // Network call strictly outside any DB transaction/lock (DOM-10)
        let raw_options = self
            .provider
            .quote(&ShippingQuoteProviderRequest {
                origin_postal_code: self.origin_postal_code.clone(),
                destination_postal_code: dest_cep.clone(),
                service_codes: allowed_services,
                package: package.clone(),
                declared_value: ctx.evaluated.subtotal,
            })
            .await?;

        let earliest_provider_exp = raw_options
            .iter()
            .filter_map(|o| o.provider_expires_at)
            .min();

        let eligible = filter_eligible_options(
            &raw_options,
            &rules,
            provider_code,
            &self.origin_state,
            &dest_state,
        );
        if eligible.is_empty() {
            return Err(ShippingError::Unprocessable(format!(
                "Nenhuma transportadora elegivel retornou prazo compativel com plantas vivas em raiz nua para {dest_state}."
            )));
        }

        let expires_at = compute_quote_expiration(now, earliest_provider_exp);

        self.repository
            .save_shipping_quote(&NewShippingQuote {
                cart_id: Some(ctx.cart_id),
                customer_id: ctx.customer_id,
                origin_postal_code: self.origin_postal_code.clone(),
                destination_postal_code: dest_cep,
                destination_state: Some(dest_state),
                package,
                options: eligible,
                provider_code: provider_code.to_string(),
                expires_at,
                now,
            })
            .await
    }

    /// Authenticated definitive checkout quote binding customer address, validated cart (zero pending
    /// divergences), eligible shipping service, and versioned SHA-256 `quote_hash` (COM-03 / LOG-03).
    pub async fn create_checkout_quote(
        &self,
        customer_id: Uuid,
        address_id: Uuid,
        selected_service_code: &str,
        shipping_quote_id: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<CheckoutQuoteRecord, ShippingError> {
        let service_code = selected_service_code.trim();
        if service_code.is_empty() {
            return Err(ShippingError::InvalidInput(
                "selected_service_code is required".into(),
            ));
        }

        let address = self
            .repository
            .find_customer_address(customer_id, address_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound("address not found for customer".into()))?;

        let owner = CartOwner::Customer(customer_id);
        let ctx = self
            .repository
            .load_cart_logistics_context(&owner, now)
            .await?
            .ok_or_else(|| ShippingError::Conflict("active cart not found".into()))?;

        if ctx.evaluated.items.is_empty() {
            return Err(ShippingError::Conflict(
                "cart is empty and cannot generate a checkout quote".into(),
            ));
        }
        if ctx.evaluated.has_blocking_divergences || ctx.evaluated.requires_acceptance {
            return Err(ShippingError::Conflict(
                "cart has unresolved divergences or unaccepted price/composition changes; review and accept them before quoting checkout (COM-01/COM-03)".into(),
            ));
        }

        let boxes = self.repository.list_active_box_profiles().await?;
        let current_package = select_single_volume_box(&ctx.physical_specs, &boxes)?;

        // Reuse an existing non-expired ShippingQuote only if it matches the exact cart, destination
        // address postal code/state, and computed package; otherwise re-quote live with real address (COM-03).
        let reusable_quote = match shipping_quote_id {
            Some(sq_id) => {
                let maybe_sq = self.repository.find_shipping_quote_by_id(sq_id).await?;
                maybe_sq.filter(|sq| {
                    sq.expires_at > now
                        && sq.cart_id == Some(ctx.cart_id)
                        && sq.destination_postal_code == address.postal_code
                        && sq.destination_state.as_deref() == Some(address.state.as_str())
                        && sq.box_profile_id == current_package.box_profile_id
                        && sq.package.gross_weight_grams == current_package.gross_weight_grams
                })
            }
            None => None,
        };

        let shipping_quote = match reusable_quote {
            Some(sq) => sq,
            None => {
                self.quote_cart_by_postal_code(
                    &owner,
                    &address.postal_code,
                    Some(&address.state),
                    now,
                )
                .await?
            }
        };

        let selected_option = shipping_quote
            .options
            .iter()
            .find(|opt| opt.service_code == service_code)
            .cloned()
            .ok_or_else(|| {
                ShippingError::Unprocessable(format!(
                    "servico de frete '{service_code}' nao e elegivel ou nao esta disponivel para este endereco"
                ))
            })?;

        let shipping_amount = selected_option.price_decimal().ok_or_else(|| {
            ShippingError::Internal("invalid stored shipping option price".into())
        })?;
        let items_subtotal = round_brl(ctx.evaluated.subtotal);
        let shipping_amount = round_brl(shipping_amount);
        let total_amount = round_brl(items_subtotal + shipping_amount);

        let kit_hash_map: HashMap<Uuid, Option<&str>> = ctx
            .item_kit_hashes
            .iter()
            .map(|(pid, h)| (*pid, h.as_deref()))
            .collect();

        let fingerprints: Vec<(Uuid, i32, Decimal, Option<&str>)> = ctx
            .evaluated
            .items
            .iter()
            .map(|item| {
                let unit = item.current_unit_price.unwrap_or(item.seen_unit_price);
                let kh = kit_hash_map.get(&item.product_id).copied().flatten();
                (item.product_id, item.quantity, unit, kh)
            })
            .collect();

        let quote_hash = compute_checkout_quote_hash(
            ctx.cart_id,
            ctx.cart_version,
            customer_id,
            address.id,
            shipping_quote.id,
            &selected_option.service_code,
            items_subtotal,
            shipping_amount,
            total_amount,
            &fingerprints,
        );

        let expires_at = compute_quote_expiration(now, Some(shipping_quote.expires_at));
        let commercial_snapshot = json!({
            "currency": "BRL",
            "bare_root_notice": BARE_ROOT_NOTICE,
            "address": address,
            "package": shipping_quote.package,
            "shipping_option": selected_option,
            "items": ctx.evaluated.items.iter().map(|item| json!({
                "product_id": item.product_id,
                "sku": item.sku,
                "commercial_name": item.commercial_name,
                "modality": item.modality,
                "quantity": item.quantity,
                "unit_price": format!("{:.2}", item.current_unit_price.unwrap_or(item.seen_unit_price)),
                "line_subtotal": format!("{:.2}", item.line_subtotal),
                "kit_components": item.kit_components,
                "primary_image_storage_key": item.primary_image_storage_key,
            })).collect::<Vec<_>>(),
        });

        self.repository
            .save_checkout_quote(&NewCheckoutQuote {
                cart_id: ctx.cart_id,
                cart_version: ctx.cart_version,
                customer_id,
                address,
                shipping_quote_id: shipping_quote.id,
                selected_option,
                package: shipping_quote.package,
                items_subtotal,
                shipping_amount,
                total_amount,
                quote_hash,
                commercial_snapshot,
                expires_at,
                now,
            })
            .await
    }
}
