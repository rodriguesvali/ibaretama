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

pub const SUPERFRETE_PROVIDER_CODE: &str = "SUPERFRETE";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Official SuperFrete Calculator adapter (`POST {base_url}/api/v0/calculator`).
/// Sends mandatory `Authorization: Bearer` and `User-Agent` headers, never uses floating-point
/// arithmetic for money, and never logs the API token.
#[derive(Debug, Clone)]
pub struct SuperFreteShippingAdapter {
    client: Client,
    base_url: String,
    api_token: String,
    user_agent: String,
}

impl SuperFreteShippingAdapter {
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
                "SuperFrete base_url, api_token, and user_agent are required".into(),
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
struct SuperFreteCompany {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SuperFreteDeliveryRange {
    max: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct SuperFreteServiceResponse {
    id: Value,
    name: Option<String>,
    price: Option<Value>,
    delivery_time: Option<i32>,
    delivery_range: Option<SuperFreteDeliveryRange>,
    company: Option<SuperFreteCompany>,
    has_error: Option<bool>,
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

fn has_provider_error(item: &SuperFreteServiceResponse) -> bool {
    if item.has_error == Some(true) {
        return true;
    }
    match &item.error {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(_) => true,
    }
}

impl ShippingProvider for SuperFreteShippingAdapter {
    fn provider_code(&self) -> &'static str {
        SUPERFRETE_PROVIDER_CODE
    }

    async fn quote(
        &self,
        req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        let endpoint = format!("{}/api/v0/calculator", self.base_url);
        let services_csv = req.service_codes.join(",");

        let payload = json!({
            "from": { "postal_code": req.origin_postal_code },
            "to": { "postal_code": req.destination_postal_code },
            "services": services_csv,
            "options": {
                "own_hand": false,
                "receipt": false,
                "insurance_value": decimal_to_json_number(req.declared_value),
                "use_insurance_value": true
            },
            "package": {
                "height": decimal_str_to_json_number(&req.package.outer_height_cm),
                "width": decimal_str_to_json_number(&req.package.outer_width_cm),
                "length": decimal_str_to_json_number(&req.package.outer_length_cm),
                "weight": decimal_to_json_number(req.package.gross_weight_kg())
            }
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
                    provider = SUPERFRETE_PROVIDER_CODE,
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
                provider = SUPERFRETE_PROVIDER_CODE,
                status = %status.as_u16(),
                "shipping calculator returned non-success status"
            );
            return Err(ShippingError::ProviderUnavailable(
                "Servico de cotacao de frete retornou indisponibilidade temporaria.".into(),
            ));
        }

        let items: Vec<SuperFreteServiceResponse> = response.json().await.map_err(|err| {
            tracing::warn!(
                provider = SUPERFRETE_PROVIDER_CODE,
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
            let Some(price) = item.price.as_ref().and_then(parse_decimal_value) else {
                continue;
            };
            let conservative_days = match (
                item.delivery_time,
                item.delivery_range.as_ref().and_then(|r| r.max),
            ) {
                (Some(a), Some(b)) => a.max(b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => continue,
            };
            if conservative_days <= 0 {
                continue;
            }

            options.push(RawShippingOption {
                service_code,
                service_name: item.name.unwrap_or_default(),
                carrier: item
                    .company
                    .and_then(|c| c.name)
                    .unwrap_or_else(|| "Transportadora".into()),
                price,
                delivery_days: conservative_days,
                provider_expires_at: None,
            });
        }

        Ok(options)
    }
}

/// Safe fail-closed provider used when SuperFrete credentials are not configured in `.env`.
#[derive(Debug, Clone, Default)]
pub struct UnconfiguredShippingProvider;

impl ShippingProvider for UnconfiguredShippingProvider {
    fn provider_code(&self) -> &'static str {
        SUPERFRETE_PROVIDER_CODE
    }

    async fn quote(
        &self,
        _req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        Err(ShippingError::ProviderUnavailable(
            "Cotacao de frete indisponivel: credenciais do provedor nao configuradas neste ambiente."
                .into(),
        ))
    }
}
