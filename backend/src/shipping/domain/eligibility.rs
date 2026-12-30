use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::shipping::domain::{BARE_ROOT_NOTICE, ShippingError};

/// LOG-01 / LOG-03: Lightweight operational guardrails for nationwide bare-root shipping.
/// Default is nationwide open (all Brazilian states and all active provider services),
/// allowing optional transit-day limits and service allow/block filters without blocking by state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShippingPolicy {
    pub allowed_service_codes: Vec<String>,
    pub blocked_service_codes: Vec<String>,
    pub max_transit_days: Option<i32>,
}

impl ShippingPolicy {
    pub fn allows_service_code(&self, service_code: &str) -> bool {
        let code = service_code.trim();
        if code.is_empty() {
            return false;
        }
        if self
            .blocked_service_codes
            .iter()
            .any(|b| b.trim().eq_ignore_ascii_case(code))
        {
            return false;
        }
        if !self.allowed_service_codes.is_empty()
            && !self
                .allowed_service_codes
                .iter()
                .any(|a| a.trim().eq_ignore_ascii_case(code))
        {
            return false;
        }
        true
    }

    pub fn allows_delivery_days(&self, delivery_days: i32) -> bool {
        if delivery_days <= 0 {
            return false;
        }
        self.max_transit_days
            .is_none_or(|max_days| delivery_days <= max_days)
    }

    /// Returns explicit service codes to pass to the provider, or an empty `Vec` when the
    /// provider should quote all active services on the merchant account.
    pub fn effective_provider_service_codes(&self) -> Result<Vec<String>, ShippingError> {
        if self.allowed_service_codes.is_empty() {
            return Ok(Vec::new());
        }
        let mut codes = BTreeSet::new();
        for code in &self.allowed_service_codes {
            let trimmed = code.trim();
            if !trimmed.is_empty() && self.allows_service_code(trimmed) {
                codes.insert(trimmed.to_string());
            }
        }
        if codes.is_empty() {
            return Err(ShippingError::Unprocessable(
                "Nenhuma modalidade de frete esta habilitada na configuracao atual de envio."
                    .into(),
            ));
        }
        Ok(codes.into_iter().collect())
    }
}

/// Optional route/service rule from `shipping_eligibility_rules` (overrides open nationwide mode
/// only when explicit active rules are configured for the provider and origin state).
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

/// Computes the provider service codes to request for `(origin_state -> destination_state)`.
/// - When `rules` is empty (default nationwide open mode), applies `policy` and returns an empty
///   `Vec` unless `policy.allowed_service_codes` restricts the request.
/// - When explicit `rules` exist, enforces those rules intersected with `policy`.
pub fn resolve_provider_service_codes(
    rules: &[ShippingEligibilityRule],
    policy: &ShippingPolicy,
    provider_code: &str,
    origin_state: &str,
    destination_state: &str,
) -> Result<Vec<String>, ShippingError> {
    if rules.is_empty() {
        return policy.effective_provider_service_codes();
    }

    let allowed: Vec<String> =
        eligible_service_codes_for_route(rules, provider_code, origin_state, destination_state)
            .into_iter()
            .filter(|code| policy.allows_service_code(code))
            .collect();

    if allowed.is_empty() {
        return Err(ShippingError::Unprocessable(format!(
            "Nenhuma modalidade homologada para envio em raiz nua atende o destino {destination_state} no momento (LOG-01)."
        )));
    }

    Ok(allowed)
}

/// LOG-01 / LOG-03: Filters raw provider quotes using optional lightweight `ShippingPolicy`
/// guardrails in nationwide open mode, or explicit `rules` when configured in the database.
pub fn filter_quote_options(
    raw_options: &[RawShippingOption],
    rules: &[ShippingEligibilityRule],
    policy: &ShippingPolicy,
    provider_code: &str,
    origin_state: &str,
    destination_state: &str,
) -> Vec<EligibleShippingOption> {
    if !rules.is_empty() {
        return filter_eligible_options(
            raw_options,
            rules,
            provider_code,
            origin_state,
            destination_state,
        )
        .into_iter()
        .filter(|opt| {
            policy.allows_service_code(&opt.service_code)
                && policy.allows_delivery_days(opt.delivery_days)
        })
        .collect();
    }

    let mut result: Vec<(Decimal, EligibleShippingOption)> = Vec::new();

    for opt in raw_options {
        if opt.price.is_sign_negative() || !policy.allows_delivery_days(opt.delivery_days) {
            continue;
        }
        if !policy.allows_service_code(&opt.service_code) {
            continue;
        }

        let rounded_price = opt
            .price
            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);

        let service_name = if opt.service_name.trim().is_empty() {
            format!("Servico {}", opt.service_code)
        } else {
            opt.service_name.trim().to_string()
        };

        let conditions = match policy.max_transit_days {
            Some(max_days) => format!(
                "Prazo estimado de {} dia(s) util(eis) (limite de transito para plantas vivas: {} dia(s)). Sem garantia de data fixa.",
                opt.delivery_days, max_days
            ),
            None => format!(
                "Prazo estimado de {} dia(s) util(eis). Sem garantia de data fixa.",
                opt.delivery_days
            ),
        };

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

    #[test]
    fn nationwide_open_mode_allows_any_brazilian_state_and_applies_lightweight_guardrails() {
        let raw = vec![
            RawShippingOption {
                service_code: "1".into(),
                service_name: "PAC".into(),
                carrier: "Correios".into(),
                price: Decimal::new(2250, 2),
                delivery_days: 9,
                provider_expires_at: None,
            },
            RawShippingOption {
                service_code: "2".into(),
                service_name: "SEDEX".into(),
                carrier: "Correios".into(),
                price: Decimal::new(3490, 2),
                delivery_days: 3,
                provider_expires_at: None,
            },
            RawShippingOption {
                service_code: "31".into(),
                service_name: "Standard".into(),
                carrier: "J&T Express".into(),
                price: Decimal::new(1990, 2),
                delivery_days: 5,
                provider_expires_at: None,
            },
            RawShippingOption {
                service_code: "99".into(),
                service_name: "Invalido".into(),
                carrier: "Fake".into(),
                price: Decimal::new(-100, 2),
                delivery_days: 2,
                provider_expires_at: None,
            },
        ];

        // 1. Default open policy: omits services filter and keeps all valid options nationwide (e.g. MG -> AM)
        let open_policy = ShippingPolicy::default();
        assert_eq!(
            resolve_provider_service_codes(&[], &open_policy, "MELHOR_ENVIO", "MG", "AM").unwrap(),
            Vec::<String>::new()
        );
        let all_valid = filter_quote_options(&raw, &[], &open_policy, "MELHOR_ENVIO", "MG", "AM");
        assert_eq!(all_valid.len(), 3);
        assert_eq!(all_valid[0].service_code, "31");
        assert_eq!(all_valid[1].service_code, "1");
        assert_eq!(all_valid[2].service_code, "2");
        assert!(all_valid[0].bare_root_notice.contains("raiz nua"));

        // 2. Lightweight guardrails: block service 31 and cap transit days at 6 -> only SEDEX survives
        let guarded = ShippingPolicy {
            allowed_service_codes: vec![],
            blocked_service_codes: vec!["31".into()],
            max_transit_days: Some(6),
        };
        let filtered = filter_quote_options(&raw, &[], &guarded, "MELHOR_ENVIO", "MG", "AM");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].service_code, "2");
        assert!(filtered[0].conditions.contains("6 dia(s)"));

        // 3. Explicit allowed_service_codes passes CSV filter to provider
        let allowlisted = ShippingPolicy {
            allowed_service_codes: vec!["2".into(), "1".into(), "31".into()],
            blocked_service_codes: vec!["31".into()],
            max_transit_days: None,
        };
        assert_eq!(
            resolve_provider_service_codes(&[], &allowlisted, "MELHOR_ENVIO", "MG", "RS").unwrap(),
            vec!["1".to_string(), "2".to_string()]
        );
    }
}
