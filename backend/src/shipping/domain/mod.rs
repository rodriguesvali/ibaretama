pub mod eligibility;
pub mod packaging;
pub mod shipment;

use chrono::{DateTime, Duration, Utc};
use thiserror::Error;

/// LOG-03 / COM-03: Maximum commercial quote validity (10 minutes or shorter if provider requires).
pub const MAX_QUOTE_TTL_MINUTES: i64 = 10;

/// LOG-01: Mandatory bare-root shipping disclosure text.
pub const BARE_ROOT_NOTICE: &str = "Envio exclusivamente em raiz nua (sem terra ou substrato), com protecao individual e instrucoes de replantio.";

#[derive(Debug, Error)]
pub enum ShippingError {
    #[error("invalid shipping input: {0}")]
    InvalidInput(String),
    #[error("shipping resource not found: {0}")]
    NotFound(String),
    #[error("shipping conflict: {0}")]
    Conflict(String),
    #[error("shipping unavailable for request: {0}")]
    Unprocessable(String),
    #[error("shipping provider unavailable: {0}")]
    ProviderUnavailable(String),
    #[error("internal shipping error: {0}")]
    Internal(String),
}

/// Normalizes and validates an 8-digit Brazilian postal code (CEP).
pub fn normalize_postal_code(raw: &str) -> Result<String, ShippingError> {
    let digits: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '.')
        .collect();
    if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ShippingError::InvalidInput(
            "CEP invalido: informe exatamente 8 digitos numericos".into(),
        ));
    }
    Ok(digits)
}

/// Caps quote expiration at `min(now + 10 min, provider_expires_at)` (LOG-03 / COM-03).
pub fn compute_quote_expiration(
    now: DateTime<Utc>,
    provider_expires_at: Option<DateTime<Utc>>,
) -> DateTime<Utc> {
    let max_allowed = now + Duration::minutes(MAX_QUOTE_TTL_MINUTES);
    match provider_expires_at {
        Some(provider_exp) if provider_exp < max_allowed => provider_exp.max(now),
        _ => max_allowed,
    }
}

/// Official Brazilian Correios CEP prefix mapping to 2-letter UF.
/// Used to enforce LOG-01 destination-state allowlist even during public pre-login CEP estimates.
pub fn infer_brazilian_state_from_postal_code(postal_code: &str) -> Option<&'static str> {
    if postal_code.len() != 8 || !postal_code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let prefix5: u32 = postal_code[..5].parse().ok()?;
    match prefix5 {
        1000..=19999 => Some("SP"),
        20000..=28999 => Some("RJ"),
        29000..=29999 => Some("ES"),
        30000..=39999 => Some("MG"),
        40000..=48999 => Some("BA"),
        49000..=49999 => Some("SE"),
        50000..=56999 => Some("PE"),
        57000..=57999 => Some("AL"),
        58000..=58999 => Some("PB"),
        59000..=59999 => Some("RN"),
        60000..=63999 => Some("CE"),
        64000..=64999 => Some("PI"),
        65000..=65999 => Some("MA"),
        66000..=68899 => Some("PA"),
        68900..=68999 => Some("AP"),
        69000..=69299 | 69400..=69899 => Some("AM"),
        69300..=69399 => Some("RR"),
        69900..=69999 => Some("AC"),
        70000..=72799 | 73000..=73699 => Some("DF"),
        72800..=72999 | 73700..=76799 => Some("GO"),
        76800..=76999 => Some("RO"),
        77000..=77999 => Some("TO"),
        78000..=78899 => Some("MT"),
        79000..=79999 => Some("MS"),
        80000..=87999 => Some("PR"),
        88000..=89999 => Some("SC"),
        90000..=99999 => Some("RS"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_maps_brazilian_ceps() {
        assert_eq!(normalize_postal_code("30140-071").unwrap(), "30140071");
        assert_eq!(normalize_postal_code(" 01153.000 ").unwrap(), "01153000");
        assert!(normalize_postal_code("1234").is_err());
        assert!(normalize_postal_code("30140-07A").is_err());

        assert_eq!(
            infer_brazilian_state_from_postal_code("30140071"),
            Some("MG")
        );
        assert_eq!(
            infer_brazilian_state_from_postal_code("01153000"),
            Some("SP")
        );
        assert_eq!(
            infer_brazilian_state_from_postal_code("20020050"),
            Some("RJ")
        );
        assert_eq!(infer_brazilian_state_from_postal_code("00000000"), None);
    }

    #[test]
    fn caps_quote_expiration_at_10_minutes_or_provider_minimum() {
        let now = Utc::now();
        assert_eq!(
            compute_quote_expiration(now, None),
            now + Duration::minutes(10)
        );
        assert_eq!(
            compute_quote_expiration(now, Some(now + Duration::minutes(30))),
            now + Duration::minutes(10)
        );
        assert_eq!(
            compute_quote_expiration(now, Some(now + Duration::minutes(4))),
            now + Duration::minutes(4)
        );
    }
}
