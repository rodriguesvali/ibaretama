use std::str::FromStr;
use std::time::Duration;

use reqwest::Client;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::shipping::{
    application::ports::{ShippingProvider, ShippingQuoteProviderRequest},
    domain::{ShippingError, eligibility::RawShippingOption},
};

pub const MELHOR_ENVIO_PROVIDER_CODE: &str = "MELHOR_ENVIO";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Official Melhor Envio API v2 calculator adapter (`POST {base_url}/api/v2/me/shipment/calculate`).
/// Uses the `volumes[]` payload format to match Ibaretama's single-volume box plan (LOG-02),
/// sends mandatory `Authorization: Bearer`, `User-Agent`, `Accept` and `Content-Type` headers,
/// parses prices strictly via `rust_decimal::Decimal` (zero floating-point arithmetic), and never logs tokens.
#[derive(Debug, Clone)]
pub struct MelhorEnvioShippingAdapter {
    client: Client,
    base_url: String,
    api_token: String,
    user_agent: String,
}

impl MelhorEnvioShippingAdapter {
    pub fn new(
        base_url: impl Into<String>,
        api_token: impl Into<String>,
        user_agent: impl Into<String>,
    ) -> Result<Self, ShippingError> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        let api_token = api_token.into().trim().to_string();
        let user_agent = user_agent.into().trim().to_string();

        if base_url.is_empty() || api_token.is_empty() || user_agent.is_empty() {
            return Err(ShippingError::InvalidInput(
                "Melhor Envio base_url, api_token, and user_agent are required".into(),
            ));
        }

        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| ShippingError::Internal(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            client,
            base_url,
            api_token,
            user_agent,
        })
    }
}

#[derive(Debug, Deserialize)]
struct MelhorEnvioCompany {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MelhorEnvioDeliveryRange {
    max: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct MelhorEnvioServiceResponse {
    id: Value,
    name: Option<String>,
    price: Option<Value>,
    custom_price: Option<Value>,
    delivery_time: Option<i32>,
    custom_delivery_time: Option<i32>,
    delivery_range: Option<MelhorEnvioDeliveryRange>,
    custom_delivery_range: Option<MelhorEnvioDeliveryRange>,
    company: Option<MelhorEnvioCompany>,
    error: Option<Value>,
}

fn decimal_to_json_number(value: Decimal) -> Value {
    serde_json::from_str::<Value>(&value.normalize().to_string())
        .unwrap_or_else(|_| Value::String(value.to_string()))
}

fn decimal_str_to_json_number(raw: &str) -> Value {
    Decimal::from_str(raw)
        .map(decimal_to_json_number)
        .unwrap_or_else(|_| Value::String(raw.to_string()))
}

fn parse_service_id(val: &Value) -> Option<String> {
    match val {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

fn parse_decimal_value(val: &Value) -> Option<Decimal> {
    match val {
        Value::String(s) => Decimal::from_str(s.trim()).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn has_provider_error(item: &MelhorEnvioServiceResponse) -> bool {
    match &item.error {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(_) => true,
    }
}

impl ShippingProvider for MelhorEnvioShippingAdapter {
    fn provider_code(&self) -> &'static str {
        MELHOR_ENVIO_PROVIDER_CODE
    }

    async fn quote(
        &self,
        req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        let endpoint = format!("{}/api/v2/me/shipment/calculate", self.base_url);
        let services_csv = req.service_codes.join(",");

        let payload = json!({
            "from": { "postal_code": req.origin_postal_code },
            "to": { "postal_code": req.destination_postal_code },
            "volumes": [
                {
                    "height": decimal_str_to_json_number(&req.package.outer_height_cm),
                    "width": decimal_str_to_json_number(&req.package.outer_width_cm),
                    "length": decimal_str_to_json_number(&req.package.outer_length_cm),
                    "weight": decimal_to_json_number(req.package.gross_weight_kg())
                }
            ],
            "options": {
                "receipt": false,
                "own_hand": false,
                "insurance_value": decimal_to_json_number(req.declared_value)
            },
            "services": services_csv
        });

        let response = self
            .client
            .post(&endpoint)
            .bearer_auth(&self.api_token)
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|err| {
                tracing::warn!(
                    provider = MELHOR_ENVIO_PROVIDER_CODE,
                    is_timeout = err.is_timeout(),
                    "shipping calculator HTTP request failed"
                );
                ShippingError::ProviderUnavailable(
                    "Servico de cotacao de frete indisponivel no momento. Tente novamente.".into(),
                )
            })?;

        let status = response.status();
        if !status.is_success() {
            tracing::warn!(
                provider = MELHOR_ENVIO_PROVIDER_CODE,
                status = %status.as_u16(),
                "shipping calculator returned non-success status"
            );
            return Err(ShippingError::ProviderUnavailable(
                "Servico de cotacao de frete retornou indisponibilidade temporaria.".into(),
            ));
        }

        let items: Vec<MelhorEnvioServiceResponse> = response.json().await.map_err(|err| {
            tracing::warn!(
                provider = MELHOR_ENVIO_PROVIDER_CODE,
                error = %err,
                "failed to parse shipping calculator response"
            );
            ShippingError::ProviderUnavailable(
                "Resposta inesperada do servico de cotacao de frete.".into(),
            )
        })?;

        let mut options = Vec::with_capacity(items.len());
        for item in items {
            if has_provider_error(&item) {
                continue;
            }
            let Some(service_code) = parse_service_id(&item.id) else {
                continue;
            };
            // Prefer custom_price when present (reflects account-specific Melhor Envio rules), else price.
            let Some(price) = item
                .custom_price
                .as_ref()
                .and_then(parse_decimal_value)
                .or_else(|| item.price.as_ref().and_then(parse_decimal_value))
            else {
                continue;
            };

            // Conservative transit-time selection for live plants: take highest reported upper bound.
            let conservative_days = [
                item.delivery_time,
                item.custom_delivery_time,
                item.delivery_range.as_ref().and_then(|r| r.max),
                item.custom_delivery_range.as_ref().and_then(|r| r.max),
            ]
            .into_iter()
            .flatten()
            .max();

            let Some(delivery_days) = conservative_days.filter(|d| *d > 0) else {
                continue;
            };

            options.push(RawShippingOption {
                service_code,
                service_name: item.name.unwrap_or_default(),
                carrier: item
                    .company
                    .and_then(|c| c.name)
                    .unwrap_or_else(|| "Transportadora".into()),
                price,
                delivery_days,
                provider_expires_at: None,
            });
        }

        Ok(options)
    }
}

/// Safe fail-closed provider used when Melhor Envio credentials are not configured in `.env`.
#[derive(Debug, Clone, Default)]
pub struct UnconfiguredShippingProvider;

impl ShippingProvider for UnconfiguredShippingProvider {
    fn provider_code(&self) -> &'static str {
        MELHOR_ENVIO_PROVIDER_CODE
    }

    async fn quote(
        &self,
        _req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        Err(ShippingError::ProviderUnavailable(
            "Cotacao de frete indisponivel: credenciais do Melhor Envio nao configuradas neste ambiente."
                .into(),
        ))
    }
}
