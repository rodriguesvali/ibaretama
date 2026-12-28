pub mod financial;
pub mod refund;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use utoipa::ToSchema;
use uuid::Uuid;

pub const MERCADO_PAGO_PROVIDER_CODE: &str = "MERCADO_PAGO";

#[derive(Debug, Error)]
pub enum PaymentError {
    #[error("invalid payment request: {0}")]
    InvalidInput(String),
    #[error("unauthorized webhook or credentials: {0}")]
    Unauthorized(String),
    #[error("payment resource not found: {0}")]
    NotFound(String),
    #[error("payment conflict: {0}")]
    Conflict(String),
    #[error("payment payload too large")]
    PayloadTooLarge,
    #[error("payment provider unavailable: {0}")]
    ProviderUnavailable(String),
    #[error("internal payment error: {0}")]
    Internal(String),
}

/// COM-06: Mercado Pago Checkout Pro integration mode selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MercadoPagoMode {
    Orders,
    Preferences,
}

impl MercadoPagoMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Orders => "orders",
            Self::Preferences => "preferences",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, PaymentError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "orders" => Ok(Self::Orders),
            "preferences" => Ok(Self::Preferences),
            other => Err(PaymentError::InvalidInput(format!(
                "invalid MERCADOPAGO_MODE '{other}'; expected 'orders' or 'preferences'"
            ))),
        }
    }
}

/// Official provider status verdict retrieved directly from Mercado Pago API (never from browser return URLs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfficialPaymentVerdict {
    Approved {
        provider_payment_id: String,
        external_reference: String,
        collector_id: Option<String>,
        currency: String,
        amount: Decimal,
        provider_status: String,
        provider_status_detail: Option<String>,
    },
    Pending {
        provider_payment_id: Option<String>,
        external_reference: String,
        provider_status: String,
        provider_status_detail: Option<String>,
    },
    DefinitivelyFailed {
        provider_payment_id: Option<String>,
        external_reference: String,
        provider_status: String,
        provider_status_detail: Option<String>,
    },
    /// A terminal checkout session with no approved, pending, or uncertain transactions.
    ClosedCheckout {
        provider_order_id: String,
        external_reference: String,
        provider_status: String,
        provider_status_detail: Option<String>,
    },
    Uncertain {
        reason: String,
    },
}

/// RFC 2104 HMAC-SHA256 over `sha2::Sha256` (zero extra crate bloat).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;

    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_digest);
    out
}

/// Official Mercado Pago Webhook HMAC-SHA256 signature verification (COM-07 / ADR-003).
/// Manifest template per Mercado Pago Developers docs:
///   `id:<lowercase(data_id)>;request-id:<x_request_id>;ts:<ts>;`
/// Missing `data_id` or `x_request_id` fields are omitted per official spec; `ts` and `v1` are mandatory.
/// Uses constant-time comparison (`subtle::ConstantTimeEq`) to prevent timing attacks.
pub fn verify_mercadopago_signature(
    x_signature: &str,
    x_request_id: Option<&str>,
    data_id: Option<&str>,
    webhook_secret: &str,
) -> Result<(), PaymentError> {
    let secret = webhook_secret.trim();
    if secret.is_empty() {
        return Err(PaymentError::Unauthorized(
            "webhook secret is not configured".into(),
        ));
    }

    let mut ts: Option<&str> = None;
    let mut v1_hex: Option<&str> = None;
    for part in x_signature.split(',') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "ts" => ts = Some(v.trim()),
                "v1" => v1_hex = Some(v.trim()),
                _ => {}
            }
        }
    }

    let ts = ts
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| PaymentError::Unauthorized("missing or invalid ts in x-signature".into()))?;
    let v1_hex = v1_hex
        .filter(|v| v.len() == 64)
        .ok_or_else(|| PaymentError::Unauthorized("missing or invalid v1 in x-signature".into()))?;

    let provided_bytes = hex::decode(v1_hex)
        .map_err(|_| PaymentError::Unauthorized("malformed hex v1 in x-signature".into()))?;

    let mut manifest = String::new();
    if let Some(id) = data_id.map(str::trim).filter(|v| !v.is_empty()) {
        manifest.push_str("id:");
        manifest.push_str(&id.to_ascii_lowercase());
        manifest.push(';');
    }
    if let Some(req_id) = x_request_id.map(str::trim).filter(|v| !v.is_empty()) {
        manifest.push_str("request-id:");
        manifest.push_str(req_id);
        manifest.push(';');
    }
    manifest.push_str("ts:");
    manifest.push_str(ts);
    manifest.push(';');

    let expected = hmac_sha256(secret.as_bytes(), manifest.as_bytes());
    if expected.ct_eq(provided_bytes.as_slice()).unwrap_u8() != 1 {
        return Err(PaymentError::Unauthorized(
            "webhook x-signature HMAC-SHA256 verification failed".into(),
        ));
    }

    Ok(())
}

/// Validates monetary integrity, currency (BRL), collector account (COM-06),
/// and external_reference against the local Order (COM-07).
#[allow(clippy::too_many_arguments)]
pub fn validate_approved_payment_integrity(
    expected_order_id: Uuid,
    expected_currency: &str,
    expected_amount: Decimal,
    expected_collector_id: Option<&str>,
    external_reference: &str,
    received_collector_id: Option<&str>,
    currency: &str,
    amount: Decimal,
) -> Result<(), String> {
    if external_reference.trim() != expected_order_id.to_string() {
        return Err(format!(
            "external_reference mismatch: expected '{expected_order_id}', got '{external_reference}'"
        ));
    }
    if let Some(expected_collector) = expected_collector_id
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let received = received_collector_id
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("collector_id missing: expected '{expected_collector}'"))?;
        if received != expected_collector {
            return Err(format!(
                "collector_id mismatch: expected '{expected_collector}', got '{received}'"
            ));
        }
    }
    if !currency
        .trim()
        .eq_ignore_ascii_case(expected_currency.trim())
    {
        return Err(format!(
            "currency mismatch: expected '{expected_currency}', got '{currency}'"
        ));
    }
    if amount.normalize() != expected_amount.normalize() {
        return Err(format!(
            "amount mismatch: expected '{expected_amount:.2}', got '{amount:.2}'"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc4231_test_case_2() {
        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex::encode(mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn verifies_official_mercadopago_x_signature_and_rejects_tampering() {
        let secret = "mp-webhook-secret-test-key";
        let data_id = "ORD01ABC999"; // uppercase must be lowercased in manifest
        let req_id = "bb56a2f1-6aae-46ac-982e-9dcd3581d08e";
        let ts = "1742505638683";

        let manifest = format!("id:ord01abc999;request-id:{req_id};ts:{ts};");
        let sig_hex = hex::encode(hmac_sha256(secret.as_bytes(), manifest.as_bytes()));
        let header = format!("ts={ts},v1={sig_hex}");

        assert!(verify_mercadopago_signature(&header, Some(req_id), Some(data_id), secret).is_ok());

        // Tampered request-id fails
        assert!(
            verify_mercadopago_signature(&header, Some("other-req-id"), Some(data_id), secret)
                .is_err()
        );
        // Tampered data.id fails
        assert!(
            verify_mercadopago_signature(&header, Some(req_id), Some("99999"), secret).is_err()
        );
        // Wrong secret fails
        assert!(
            verify_mercadopago_signature(&header, Some(req_id), Some(data_id), "wrong-secret")
                .is_err()
        );
    }

    #[test]
    fn approved_payment_integrity_rejects_amount_currency_collector_or_reference_mismatch() {
        let order_id = Uuid::new_v4();
        assert!(
            validate_approved_payment_integrity(
                order_id,
                "BRL",
                Decimal::new(11200, 2),
                Some("3972722994"),
                &order_id.to_string(),
                Some("3972722994"),
                "BRL",
                Decimal::new(11200, 2),
            )
            .is_ok()
        );
        assert!(
            validate_approved_payment_integrity(
                order_id,
                "BRL",
                Decimal::new(11200, 2),
                Some("3972722994"),
                &order_id.to_string(),
                Some("9999999999"),
                "BRL",
                Decimal::new(11200, 2),
            )
            .is_err()
        );
        assert!(
            validate_approved_payment_integrity(
                order_id,
                "BRL",
                Decimal::new(11200, 2),
                Some("3972722994"),
                &order_id.to_string(),
                None,
                "BRL",
                Decimal::new(11200, 2),
            )
            .is_err()
        );
        assert!(
            validate_approved_payment_integrity(
                order_id,
                "BRL",
                Decimal::new(11200, 2),
                None,
                &order_id.to_string(),
                None,
                "USD",
                Decimal::new(11200, 2),
            )
            .is_err()
        );
        assert!(
            validate_approved_payment_integrity(
                order_id,
                "BRL",
                Decimal::new(11200, 2),
                None,
                &order_id.to_string(),
                None,
                "BRL",
                Decimal::new(11199, 2),
            )
            .is_err()
        );
        assert!(
            validate_approved_payment_integrity(
                order_id,
                "BRL",
                Decimal::new(11200, 2),
                None,
                &Uuid::new_v4().to_string(),
                None,
                "BRL",
                Decimal::new(11200, 2),
            )
            .is_err()
        );
    }
}
