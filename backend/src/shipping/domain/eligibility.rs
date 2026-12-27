use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::shipping::domain::BARE_ROOT_NOTICE;

/// LOG-01: Positive fail-closed eligibility rule for bare-root plant routes & carrier services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShippingEligibilityRule {
    pub id: Uuid,
    pub provider_code: String,
    pub service_code: String,
    pub service_name: String,
    pub allowed_origin_state: String,
    pub allowed_destination_states: Vec<String>,
    pub bare_root_confirmed: bool,
    pub max_transit_days: i32,
    pub is_active: bool,
    pub evidence_note: String,
}

impl ShippingEligibilityRule {
    pub fn allows_route(
        &self,
        provider_code: &str,
        origin_state: &str,
        destination_state: &str,
    ) -> bool {
        self.is_active
            && self.bare_root_confirmed
            && self.provider_code.eq_ignore_ascii_case(provider_code)
            && self.allowed_origin_state.eq_ignore_ascii_case(origin_state)
            && self
                .allowed_destination_states
                .iter()
                .any(|s| s.eq_ignore_ascii_case(destination_state))
    }
}

/// Raw quote option returned by a ShippingProvider adapter before LOG-01 eligibility filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawShippingOption {
    pub service_code: String,
    pub service_name: String,
    pub carrier: String,
    pub price: Decimal,
    pub delivery_days: i32,
    pub provider_expires_at: Option<DateTime<Utc>>,
}

/// Filtered, eligible shipping option safe to display to customers and bind to a CheckoutQuote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct EligibleShippingOption {
    pub service_code: String,
    pub service_name: String,
    pub carrier: String,
    pub price: String,
    pub delivery_days: i32,
    pub bare_root_notice: String,
    pub conditions: String,
}

impl EligibleShippingOption {
    pub fn price_decimal(&self) -> Option<Decimal> {
        self.price.parse::<Decimal>().ok()
    }
}

/// LOG-01: Computes the sorted list of carrier service codes explicitly authorized for `(origin_state -> destination_state)`.
/// Returns an empty list if no active bare-root-confirmed rule covers the route (fail-closed!).
pub fn eligible_service_codes_for_route(
    rules: &[ShippingEligibilityRule],
    provider_code: &str,
    origin_state: &str,
    destination_state: &str,
) -> Vec<String> {
    let mut codes = BTreeSet::new();
    for rule in rules {
        if rule.allows_route(provider_code, origin_state, destination_state) {
            codes.insert(rule.service_code.clone());
        }
    }
    codes.into_iter().collect()
}

/// LOG-01 / LOG-03: Filters raw provider quotes through the positive eligibility allowlist,
/// rejecting any unapproved service, negative/zero invalid price, or transit time exceeding `max_transit_days`.
pub fn filter_eligible_options(
    raw_options: &[RawShippingOption],
    rules: &[ShippingEligibilityRule],
    provider_code: &str,
    origin_state: &str,
    destination_state: &str,
) -> Vec<EligibleShippingOption> {
    let mut result: Vec<(Decimal, EligibleShippingOption)> = Vec::new();

    for opt in raw_options {
        if opt.price.is_sign_negative() || opt.delivery_days <= 0 {
            continue;
        }

        let Some(rule) = rules.iter().find(|r| {
            r.service_code == opt.service_code
                && r.allows_route(provider_code, origin_state, destination_state)
        }) else {
            continue;
        };

        if opt.delivery_days > rule.max_transit_days {
            continue;
        }

        let rounded_price = opt
            .price
            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);

        let service_name = if opt.service_name.trim().is_empty() {
            rule.service_name.clone()
        } else {
            opt.service_name.trim().to_string()
        };

        let conditions = format!(
            "Prazo estimado de {} dia(s) util(eis) (limite de transito para plantas vivas: {} dia(s)). Sem garantia de data fixa.",
            opt.delivery_days, rule.max_transit_days
        );

        result.push((
            rounded_price,
            EligibleShippingOption {
                service_code: opt.service_code.clone(),
                service_name,
                carrier: opt.carrier.trim().to_string(),
                price: format!("{rounded_price:.2}"),
                delivery_days: opt.delivery_days,
                bare_root_notice: BARE_ROOT_NOTICE.to_string(),
                conditions,
            },
        ));
    }

    result.sort_by(|(p_a, a), (p_b, b)| {
        p_a.cmp(p_b)
            .then_with(|| a.delivery_days.cmp(&b.delivery_days))
            .then_with(|| a.service_code.cmp(&b.service_code))
    });

    result.into_iter().map(|(_, opt)| opt).collect()
}

/// COM-03: Canonical SHA-256 fingerprint binding cart version, prices, kit composition hashes,
/// destination address, shipping quote, selected service, and exact decimal totals.
#[allow(clippy::too_many_arguments)]
pub fn compute_checkout_quote_hash(
    cart_id: Uuid,
    cart_version: i64,
    customer_id: Uuid,
    address_id: Uuid,
    shipping_quote_id: Uuid,
    service_code: &str,
    items_subtotal: Decimal,
    shipping_amount: Decimal,
    total_amount: Decimal,
    item_fingerprints: &[(Uuid, i32, Decimal, Option<&str>)],
) -> String {
    let mut sorted = item_fingerprints.to_vec();
    sorted.sort_by_key(|(pid, _, _, _)| *pid);

    let mut canonical = format!(
        "cart={cart_id}|v={cart_version}|cust={customer_id}|addr={address_id}|sq={shipping_quote_id}|svc={service_code}|sub={items_subtotal:.2}|ship={shipping_amount:.2}|tot={total_amount:.2}|items="
    );
    for (pid, qty, unit_price, kit_hash) in sorted {
        canonical.push_str(&format!(
            "{pid}:{qty}:{unit_price:.2}:{};",
            kit_hash.unwrap_or("-")
        ));
    }

    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rule(
        service_code: &str,
        max_days: i32,
        confirmed: bool,
        active: bool,
    ) -> ShippingEligibilityRule {
        ShippingEligibilityRule {
            id: Uuid::new_v4(),
            provider_code: "MELHOR_ENVIO".into(),
            service_code: service_code.into(),
            service_name: format!("Service {service_code}"),
            allowed_origin_state: "MG".into(),
            allowed_destination_states: vec!["MG".into(), "SP".into()],
            bare_root_confirmed: confirmed,
            max_transit_days: max_days,
            is_active: active,
            evidence_note: "Confirmed".into(),
        }
    }

    #[test]
    fn eligibility_is_fail_closed_for_unlisted_states_unconfirmed_rules_and_slow_services() {
        let rules = vec![
            sample_rule("2", 4, true, true), // SEDEX MG->MG/SP <= 4 days (eligible)
            sample_rule("1", 10, false, true), // PAC not bare-root confirmed (blocked!)
            sample_rule("17", 5, true, false), // Inactive (blocked!)
        ];

        assert_eq!(
            eligible_service_codes_for_route(&rules, "MELHOR_ENVIO", "MG", "SP"),
            vec!["2".to_string()]
        );
        // Unlisted state AM -> blocked fail-closed!
        assert!(eligible_service_codes_for_route(&rules, "MELHOR_ENVIO", "MG", "AM").is_empty());

        let raw = vec![
            RawShippingOption {
                service_code: "2".into(),
                service_name: "SEDEX".into(),
                carrier: "Correios".into(),
                price: Decimal::new(2850, 2),
                delivery_days: 2,
                provider_expires_at: None,
            },
            RawShippingOption {
                service_code: "1".into(),
                service_name: "PAC".into(),
                carrier: "Correios".into(),
                price: Decimal::new(1990, 2),
                delivery_days: 6,
                provider_expires_at: None,
            },
            RawShippingOption {
                // Approved service code but transit days exceed max_transit_days (4)
                service_code: "2".into(),
                service_name: "SEDEX Lento".into(),
                carrier: "Correios".into(),
                price: Decimal::new(2500, 2),
                delivery_days: 7,
                provider_expires_at: None,
            },
        ];

        let filtered = filter_eligible_options(&raw, &rules, "MELHOR_ENVIO", "MG", "SP");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].service_code, "2");
        assert_eq!(filtered[0].price, "28.50");
        assert!(filtered[0].bare_root_notice.contains("raiz nua"));
    }
}
