use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::{Client, StatusCode};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::shipping::{
    adapters::outbound::pg_shipping_repository::PgShippingRepository,
    application::ports::{
        ProviderOAuthStatus, ProviderOAuthTokenRecord, ShippingOAuthTokenStore, ShippingProvider,
        ShippingQuoteProviderRequest,
    },
    domain::{ShippingError, eligibility::RawShippingOption},
};

pub const MELHOR_ENVIO_PROVIDER_CODE: &str = "MELHOR_ENVIO";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Proactive refresh threshold before the 30-day access_token expires.
const PROACTIVE_REFRESH_MARGIN_SECS: i64 = 300;
/// Official Melhor Envio refresh_token validity (45 days).
const REFRESH_TOKEN_TTL_DAYS: i64 = 45;

/// Minimal official Melhor Envio OAuth 2.0 scopes for Ibaretama (Onda 4 quote + Onda 5 shipment/tracking).
pub const MELHOR_ENVIO_OAUTH_SCOPES: &str = "shipping-calculate shipping-cancel shipping-checkout shipping-companies shipping-generate shipping-preview shipping-print shipping-share shipping-tracking cart-read cart-write orders-read";

#[derive(Debug, Clone)]
pub struct MelhorEnvioOAuthCredentials {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

#[derive(Clone)]
enum AuthStrategy {
    StaticToken(String),
    OAuth2 {
        credentials: MelhorEnvioOAuthCredentials,
        token_store: PgShippingRepository,
        refresh_lock: Arc<Mutex<()>>,
    },
}

/// Official Melhor Envio API v2 adapter (`POST {base_url}/api/v2/me/shipment/calculate` + OAuth 2.0).
/// Supports OAuth 2.0 (30d access_token + automatic 45d refresh_token renewal persisted in PostgreSQL)
/// as well as static Bearer token mode for isolated tests.
/// Uses `volumes[]` payload for single-volume bare-root packaging (LOG-02), parses prices strictly via
/// `rust_decimal::Decimal`, and never logs client secrets or access/refresh tokens.
#[derive(Clone)]
pub struct MelhorEnvioShippingAdapter {
    client: Client,
    base_url: String,
    user_agent: String,
    auth: AuthStrategy,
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

        let client = build_http_client()?;
        Ok(Self {
            client,
            base_url,
            user_agent,
            auth: AuthStrategy::StaticToken(api_token),
        })
    }

    pub fn with_oauth(
        base_url: impl Into<String>,
        credentials: MelhorEnvioOAuthCredentials,
        user_agent: impl Into<String>,
        token_store: PgShippingRepository,
    ) -> Result<Self, ShippingError> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        let user_agent = user_agent.into().trim().to_string();
        if base_url.is_empty()
            || user_agent.is_empty()
            || credentials.client_id.trim().is_empty()
            || credentials.client_secret.trim().is_empty()
            || credentials.redirect_uri.trim().is_empty()
        {
            return Err(ShippingError::InvalidInput(
                "Melhor Envio OAuth base_url, client_id, client_secret, redirect_uri, and user_agent are required".into(),
            ));
        }

        let client = build_http_client()?;
        Ok(Self {
            client,
            base_url,
            user_agent,
            auth: AuthStrategy::OAuth2 {
                credentials,
                token_store,
                refresh_lock: Arc::new(Mutex::new(())),
            },
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn is_oauth_configured(&self) -> bool {
        matches!(self.auth, AuthStrategy::OAuth2 { .. })
    }

    /// Builds the official Melhor Envio OAuth 2.0 `/oauth/authorize` URL with CSRF `state`.
    pub fn build_authorize_url(&self, state: &str) -> Result<String, ShippingError> {
        let AuthStrategy::OAuth2 { credentials, .. } = &self.auth else {
            return Err(ShippingError::Conflict(
                "Melhor Envio OAuth 2.0 credentials are not configured".into(),
            ));
        };

        let mut url = reqwest::Url::parse(&format!("{}/oauth/authorize", self.base_url))
            .map_err(|e| ShippingError::Internal(format!("invalid Melhor Envio base_url: {e}")))?;
        url.query_pairs_mut()
            .append_pair("client_id", &credentials.client_id)
            .append_pair("redirect_uri", &credentials.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("state", state)
            .append_pair("scope", MELHOR_ENVIO_OAUTH_SCOPES);

        Ok(url.to_string())
    }

    /// Exchanges the OAuth 2.0 `code` returned to `redirect_uri` for `access_token` + `refresh_token`
    /// and persists them in PostgreSQL. Never logs or returns secret token values.
    pub async fn exchange_authorization_code(
        &self,
        code: &str,
        actor_id: Option<Uuid>,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ProviderOAuthStatus, ShippingError> {
        let trimmed_code = code.trim();
        if trimmed_code.is_empty() {
            return Err(ShippingError::InvalidInput(
                "authorization code is required".into(),
            ));
        }

        let AuthStrategy::OAuth2 {
            credentials,
            token_store,
            ..
        } = &self.auth
        else {
            return Err(ShippingError::Conflict(
                "Melhor Envio OAuth 2.0 credentials are not configured".into(),
            ));
        };

        let endpoint = format!("{}/oauth/token", self.base_url);
        let payload = json!({
            "grant_type": "authorization_code",
            "client_id": credentials.client_id,
            "client_secret": credentials.client_secret,
            "redirect_uri": credentials.redirect_uri,
            "code": trimmed_code,
        });

        let token_resp = self
            .send_oauth_token_request(&endpoint, &payload, "authorization_code")
            .await?;

        let record = build_token_record(token_resp, now);
        token_store
            .save_oauth_token(&record, actor_id, request_id, "SHIPPING_OAUTH_CONNECTED")
            .await?;

        Ok(ProviderOAuthStatus {
            provider_code: MELHOR_ENVIO_PROVIDER_CODE.to_string(),
            configured: true,
            connected: true,
            base_url: Some(self.base_url.clone()),
            scopes: Some(record.scopes),
            expires_at: Some(record.expires_at),
            refresh_expires_at: Some(record.refresh_expires_at),
            updated_at: Some(record.updated_at),
        })
    }

    pub async fn oauth_status(&self) -> Result<ProviderOAuthStatus, ShippingError> {
        match &self.auth {
            AuthStrategy::StaticToken(_) => Ok(ProviderOAuthStatus {
                provider_code: MELHOR_ENVIO_PROVIDER_CODE.to_string(),
                configured: true,
                connected: true,
                base_url: Some(self.base_url.clone()),
                scopes: Some("static_token".to_string()),
                expires_at: None,
                refresh_expires_at: None,
                updated_at: None,
            }),
            AuthStrategy::OAuth2 { token_store, .. } => {
                let maybe = token_store
                    .load_oauth_token(MELHOR_ENVIO_PROVIDER_CODE)
                    .await?;
                Ok(match maybe {
                    Some(t) => ProviderOAuthStatus {
                        provider_code: MELHOR_ENVIO_PROVIDER_CODE.to_string(),
                        configured: true,
                        connected: true,
                        base_url: Some(self.base_url.clone()),
                        scopes: Some(t.scopes),
                        expires_at: Some(t.expires_at),
                        refresh_expires_at: Some(t.refresh_expires_at),
                        updated_at: Some(t.updated_at),
                    },
                    None => ProviderOAuthStatus {
                        provider_code: MELHOR_ENVIO_PROVIDER_CODE.to_string(),
                        configured: true,
                        connected: false,
                        base_url: Some(self.base_url.clone()),
                        scopes: None,
                        expires_at: None,
                        refresh_expires_at: None,
                        updated_at: None,
                    },
                })
            }
        }
    }

    async fn resolve_bearer_token(&self, now: DateTime<Utc>) -> Result<String, ShippingError> {
        match &self.auth {
            AuthStrategy::StaticToken(token) => Ok(token.clone()),
            AuthStrategy::OAuth2 { token_store, .. } => {
                let stored = token_store
                    .load_oauth_token(MELHOR_ENVIO_PROVIDER_CODE)
                    .await?
                    .ok_or_else(|| {
                        ShippingError::ProviderUnavailable(
                            "Conta Melhor Envio ainda nao autorizada via OAuth 2.0 pelo administrador."
                                .into(),
                        )
                    })?;

                if stored.expires_at <= now + ChronoDuration::seconds(PROACTIVE_REFRESH_MARGIN_SECS)
                {
                    return self.refresh_access_token(&stored.access_token, now).await;
                }

                Ok(stored.access_token)
            }
        }
    }

    async fn refresh_access_token(
        &self,
        failed_access_token: &str,
        now: DateTime<Utc>,
    ) -> Result<String, ShippingError> {
        let AuthStrategy::OAuth2 {
            credentials,
            token_store,
            refresh_lock,
        } = &self.auth
        else {
            return Err(ShippingError::ProviderUnavailable(
                "Token estatico do Melhor Envio recusado pelo provedor.".into(),
            ));
        };

        // Serialize concurrent refresh attempts to prevent thundering herd / invalidated refresh tokens.
        let _guard = refresh_lock.lock().await;

        let latest = token_store
            .load_oauth_token(MELHOR_ENVIO_PROVIDER_CODE)
            .await?
            .ok_or_else(|| {
                ShippingError::ProviderUnavailable(
                    "Conta Melhor Envio nao autorizada via OAuth 2.0.".into(),
                )
            })?;

        // Another concurrent task may already have refreshed the token while we waited for the lock.
        if latest.access_token != failed_access_token
            && latest.expires_at > now + ChronoDuration::seconds(PROACTIVE_REFRESH_MARGIN_SECS)
        {
            return Ok(latest.access_token);
        }

        let endpoint = format!("{}/oauth/token", self.base_url);
        let payload = json!({
            "grant_type": "refresh_token",
            "client_id": credentials.client_id,
            "client_secret": credentials.client_secret,
            "refresh_token": latest.refresh_token,
        });

        let refreshed = self
            .send_oauth_token_request(&endpoint, &payload, "refresh_token")
            .await?;

        let record = build_token_record(refreshed, now);
        let next_access = record.access_token.clone();
        token_store
            .save_oauth_token(&record, None, None, "SHIPPING_OAUTH_TOKEN_REFRESHED")
            .await?;

        Ok(next_access)
    }

    async fn send_oauth_token_request(
        &self,
        endpoint: &str,
        payload: &Value,
        grant_label: &'static str,
    ) -> Result<OAuthTokenResponse, ShippingError> {
        let response = self
            .client
            .post(endpoint)
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(payload)
            .send()
            .await
            .map_err(|err| {
                tracing::warn!(
                    provider = MELHOR_ENVIO_PROVIDER_CODE,
                    grant = grant_label,
                    is_timeout = err.is_timeout(),
                    "Melhor Envio OAuth token request failed"
                );
                ShippingError::ProviderUnavailable(
                    "Nao foi possivel autenticar no Melhor Envio no momento.".into(),
                )
            })?;

        let status = response.status();
        if !status.is_success() {
            tracing::warn!(
                provider = MELHOR_ENVIO_PROVIDER_CODE,
                grant = grant_label,
                status = %status.as_u16(),
                "Melhor Envio OAuth token endpoint rejected request"
            );
            return Err(ShippingError::ProviderUnavailable(
                "Autorizacao OAuth 2.0 do Melhor Envio recusada ou expirada; reconecte pelo painel admin.".into(),
            ));
        }

        response.json::<OAuthTokenResponse>().await.map_err(|err| {
            tracing::warn!(
                provider = MELHOR_ENVIO_PROVIDER_CODE,
                grant = grant_label,
                error = %err,
                "failed to parse Melhor Envio OAuth token response"
            );
            ShippingError::ProviderUnavailable(
                "Resposta inesperada do servidor OAuth 2.0 do Melhor Envio.".into(),
            )
        })
    }

    async fn send_calculate_request(
        &self,
        endpoint: &str,
        bearer_token: &str,
        payload: &Value,
    ) -> Result<reqwest::Response, ShippingError> {
        self.client
            .post(endpoint)
            .bearer_auth(bearer_token)
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(payload)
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
            })
    }
}

fn build_http_client() -> Result<Client, ShippingError> {
    Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| ShippingError::Internal(format!("failed to build HTTP client: {e}")))
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    token_type: Option<String>,
    expires_in: i64,
    access_token: String,
    refresh_token: String,
    scope: Option<String>,
}

fn build_token_record(resp: OAuthTokenResponse, now: DateTime<Utc>) -> ProviderOAuthTokenRecord {
    let expires_in_secs = resp.expires_in.max(60);
    ProviderOAuthTokenRecord {
        provider_code: MELHOR_ENVIO_PROVIDER_CODE.to_string(),
        access_token: resp.access_token,
        refresh_token: resp.refresh_token,
        token_type: resp.token_type.unwrap_or_else(|| "Bearer".to_string()),
        scopes: resp
            .scope
            .unwrap_or_else(|| MELHOR_ENVIO_OAUTH_SCOPES.to_string()),
        expires_at: now + ChronoDuration::seconds(expires_in_secs),
        refresh_expires_at: now + ChronoDuration::days(REFRESH_TOKEN_TTL_DAYS),
        updated_at: now,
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

        let now = Utc::now();
        let bearer = self.resolve_bearer_token(now).await?;
        let mut response = self
            .send_calculate_request(&endpoint, &bearer, &payload)
            .await?;

        // Official Melhor Envio OAuth 2.0 recovery: if access_token was rejected (401 Unauthenticated),
        // refresh automatically once using refresh_token and retry the calculate request.
        if response.status() == StatusCode::UNAUTHORIZED && self.is_oauth_configured() {
            let refreshed_bearer = self.refresh_access_token(&bearer, Utc::now()).await?;
            response = self
                .send_calculate_request(&endpoint, &refreshed_bearer, &payload)
                .await?;
        }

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
            let Some(price) = item
                .custom_price
                .as_ref()
                .and_then(parse_decimal_value)
                .or_else(|| item.price.as_ref().and_then(parse_decimal_value))
            else {
                continue;
            };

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
