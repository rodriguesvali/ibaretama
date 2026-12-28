use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::payments::{
    application::ports::{
        CreateCheckoutSessionRequest, CreateProviderRefundRequest, CreatedCheckoutSession,
        PaymentProvider, ProviderRefundRecord, ProviderRefundVerdict,
    },
    domain::{MERCADO_PAGO_PROVIDER_CODE, MercadoPagoMode, OfficialPaymentVerdict, PaymentError},
};

pub const DEFAULT_MERCADO_PAGO_BASE_URL: &str = "https://api.mercadopago.com";
pub const MAX_CARD_INSTALLMENTS: i32 = 3;

/// Fail-closed stub used when MERCADOPAGO_ACCESS_TOKEN is not configured.
/// Never approves or cancels orders on its own (COM-06 / COM-08).
#[derive(Debug, Clone, Copy)]
pub struct UnconfiguredPaymentProvider {
    pub mode: MercadoPagoMode,
}

impl Default for UnconfiguredPaymentProvider {
    fn default() -> Self {
        Self {
            mode: MercadoPagoMode::Orders,
        }
    }
}

impl PaymentProvider for UnconfiguredPaymentProvider {
    fn provider_code(&self) -> &'static str {
        MERCADO_PAGO_PROVIDER_CODE
    }

    fn mode(&self) -> MercadoPagoMode {
        self.mode
    }

    async fn create_checkout_session(
        &self,
        _req: &CreateCheckoutSessionRequest,
    ) -> Result<CreatedCheckoutSession, PaymentError> {
        Err(PaymentError::ProviderUnavailable(
            "Mercado Pago access token is not configured".into(),
        ))
    }

    async fn query_by_resource(
        &self,
        _event_type: &str,
        _resource_id: &str,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        Ok(OfficialPaymentVerdict::Uncertain {
            reason: "Mercado Pago access token is not configured".into(),
        })
    }

    async fn query_by_external_reference(
        &self,
        _order_id: Uuid,
        _order_created_at: DateTime<Utc>,
        _now: DateTime<Utc>,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        Ok(OfficialPaymentVerdict::Uncertain {
            reason: "Mercado Pago access token is not configured".into(),
        })
    }

    async fn cancel_checkout_session(
        &self,
        _provider_reference: &str,
        _idempotency_key: &str,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        Ok(OfficialPaymentVerdict::Uncertain {
            reason: "Mercado Pago access token is not configured".into(),
        })
    }

    async fn create_refund(
        &self,
        _req: &CreateProviderRefundRequest,
    ) -> Result<ProviderRefundVerdict, PaymentError> {
        Err(PaymentError::ProviderUnavailable(
            "Mercado Pago access token is not configured".into(),
        ))
    }

    async fn list_refunds(
        &self,
        _provider_payment_id: &str,
        _provider_order_id: Option<&str>,
    ) -> Result<Vec<ProviderRefundRecord>, PaymentError> {
        Err(PaymentError::ProviderUnavailable(
            "Mercado Pago access token is not configured".into(),
        ))
    }
}

/// Official Mercado Pago Checkout Pro adapter supporting both `POST /v1/orders` (primary)
/// and `POST /checkout/preferences` (classic fallback) per COM-06 / ADR-003.
/// Strictly decimal-safe (`rust_decimal::Decimal`), explicit timeouts, never logs tokens.
#[derive(Clone)]
pub struct MercadoPagoPaymentAdapter {
    client: reqwest::Client,
    base_url: String,
    access_token: String,
    mode: MercadoPagoMode,
    use_sandbox_init_point: bool,
}

impl MercadoPagoPaymentAdapter {
    pub fn new(
        base_url: impl Into<String>,
        access_token: impl Into<String>,
        mode: MercadoPagoMode,
        use_sandbox_init_point: bool,
    ) -> Result<Self, PaymentError> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        let access_token = access_token.into().trim().to_string();
        if base_url.is_empty() || access_token.is_empty() {
            return Err(PaymentError::InvalidInput(
                "Mercado Pago base_url and access_token must be non-empty".into(),
            ));
        }

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| PaymentError::Internal(format!("failed to build reqwest client: {e}")))?;

        Ok(Self {
            client,
            base_url,
            access_token,
            mode,
            use_sandbox_init_point,
        })
    }

    async fn create_via_orders_api(
        &self,
        req: &CreateCheckoutSessionRequest,
    ) -> Result<CreatedCheckoutSession, PaymentError> {
        let url = format!("{}/v1/orders", self.base_url);
        let return_url = format!(
            "{}/checkout/retorno?order_id={}",
            req.return_base_url.trim_end_matches('/'),
            req.order_id
        );

        let mut items_json: Vec<Value> = req
            .items
            .iter()
            .map(|item| {
                json!({
                    "title": item.title,
                    "unit_price": format!("{:.2}", item.unit_price),
                    "quantity": item.quantity,
                    "external_code": item.sku,
                })
            })
            .collect();

        if req.shipping_amount > Decimal::ZERO {
            items_json.push(json!({
                "title": format!("Frete envio raiz nua ({})", req.public_number),
                "unit_price": format!("{:.2}", req.shipping_amount),
                "quantity": 1,
                "external_code": "SHIPPING",
            }));
        }

        let is_https_return = req
            .return_base_url
            .trim()
            .to_ascii_lowercase()
            .starts_with("https://");
        let exp_minutes = (((req.expires_at - Utc::now()).num_seconds() + 59) / 60).clamp(1, 30);

        let mut online_cfg = json!({
            "success_url": format!("{return_url}&status=success"),
            "failure_url": format!("{return_url}&status=failure"),
            "pending_url": format!("{return_url}&status=pending"),
        });
        if is_https_return {
            online_cfg["auto_return"] = json!("approved");
        }

        let mut payload = json!({
            "type": "online",
            "processing_mode": "manual",
            "expiration_time": format!("PT{exp_minutes}M"),
            "external_reference": req.order_id.to_string(),
            "total_amount": format!("{:.2}", req.total_amount),
            "description": format!("Pedido Ibaretama {}", req.public_number),
            "items": items_json,
            "config": {
                "online": online_cfg,
                "payment_method": {
                    "max_installments": MAX_CARD_INSTALLMENTS,
                    "not_allowed_types": ["ticket"],
                }
            }
        });

        if let Some(email) = req.payer_email.as_deref().filter(|s| !s.trim().is_empty()) {
            payload["payer"] = json!({ "email": email.trim() });
        }

        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.access_token)
            .header("Accept", "application/json")
            .header("X-Idempotency-Key", &req.idempotency_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| PaymentError::ProviderUnavailable(format!("MP orders HTTP error: {e}")))?;

        let status = response.status();
        let body_bytes = response
            .bytes()
            .await
            .map_err(|e| PaymentError::ProviderUnavailable(format!("MP orders read error: {e}")))?;

        if !status.is_success() {
            return Err(PaymentError::ProviderUnavailable(format!(
                "MP orders returned HTTP {}",
                status.as_u16()
            )));
        }

        let parsed: Value = serde_json::from_slice(&body_bytes).map_err(|e| {
            PaymentError::ProviderUnavailable(format!("invalid MP orders JSON: {e}"))
        })?;

        let provider_ref = parsed["id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                PaymentError::ProviderUnavailable("MP orders response missing id".into())
            })?
            .to_string();

        let checkout_url =
            extract_checkout_url(&parsed, self.use_sandbox_init_point).ok_or_else(|| {
                PaymentError::ProviderUnavailable(
                    "MP orders response missing checkout_url/init_point".into(),
                )
            })?;

        Ok(CreatedCheckoutSession {
            provider_code: MERCADO_PAGO_PROVIDER_CODE.to_string(),
            provider_mode: MercadoPagoMode::Orders,
            provider_reference: provider_ref,
            checkout_url,
            expires_at: req.expires_at,
        })
    }

    async fn create_via_preferences_api(
        &self,
        req: &CreateCheckoutSessionRequest,
    ) -> Result<CreatedCheckoutSession, PaymentError> {
        let url = format!("{}/checkout/preferences", self.base_url);
        let return_url = format!(
            "{}/checkout/retorno?order_id={}",
            req.return_base_url.trim_end_matches('/'),
            req.order_id
        );

        let mut items_json: Vec<Value> = req
            .items
            .iter()
            .map(|item| {
                // Preferences API expects numeric JSON unit_price; serialize from exact Decimal string via serde_json::Number
                let price_num: Value = serde_json::from_str(&format!("{:.2}", item.unit_price))
                    .unwrap_or_else(|_| json!(0));
                json!({
                    "id": item.sku,
                    "title": item.title,
                    "quantity": item.quantity,
                    "currency_id": "BRL",
                    "unit_price": price_num,
                })
            })
            .collect();

        if req.shipping_amount > Decimal::ZERO {
            let ship_num: Value = serde_json::from_str(&format!("{:.2}", req.shipping_amount))
                .unwrap_or_else(|_| json!(0));
            items_json.push(json!({
                "id": "SHIPPING",
                "title": format!("Frete envio raiz nua ({})", req.public_number),
                "quantity": 1,
                "currency_id": "BRL",
                "unit_price": ship_num,
            }));
        }

        let is_https_return = req
            .return_base_url
            .trim()
            .to_ascii_lowercase()
            .starts_with("https://");

        let mut payload = json!({
            "items": items_json,
            "external_reference": req.order_id.to_string(),
            "payment_methods": {
                "excluded_payment_types": [
                    { "id": "ticket" }
                ],
                "installments": MAX_CARD_INSTALLMENTS,
            },
            "back_urls": {
                "success": format!("{return_url}&status=success"),
                "failure": format!("{return_url}&status=failure"),
                "pending": format!("{return_url}&status=pending"),
            },
            "expires": true,
            "expiration_date_to": req.expires_at.to_rfc3339(),
        });

        if is_https_return {
            payload["auto_return"] = json!("approved");
        }

        if let Some(email) = req.payer_email.as_deref().filter(|s| !s.trim().is_empty()) {
            payload["payer"] = json!({ "email": email.trim() });
        }
        if let Some(notif) = req
            .notification_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            payload["notification_url"] = json!(notif.trim());
        }

        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.access_token)
            .header("Accept", "application/json")
            .header("X-Idempotency-Key", &req.idempotency_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| {
                PaymentError::ProviderUnavailable(format!("MP preferences HTTP error: {e}"))
            })?;

        let status = response.status();
        let body_bytes = response.bytes().await.map_err(|e| {
            PaymentError::ProviderUnavailable(format!("MP preferences read error: {e}"))
        })?;

        if !status.is_success() {
            return Err(PaymentError::ProviderUnavailable(format!(
                "MP preferences returned HTTP {}",
                status.as_u16()
            )));
        }

        let parsed: Value = serde_json::from_slice(&body_bytes).map_err(|e| {
            PaymentError::ProviderUnavailable(format!("invalid MP preferences JSON: {e}"))
        })?;

        let provider_ref = parsed["id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                PaymentError::ProviderUnavailable("MP preferences response missing id".into())
            })?
            .to_string();

        let checkout_url =
            extract_checkout_url(&parsed, self.use_sandbox_init_point).ok_or_else(|| {
                PaymentError::ProviderUnavailable(
                    "MP preferences response missing init_point/sandbox_init_point".into(),
                )
            })?;

        Ok(CreatedCheckoutSession {
            provider_code: MERCADO_PAGO_PROVIDER_CODE.to_string(),
            provider_mode: MercadoPagoMode::Preferences,
            provider_reference: provider_ref,
            checkout_url,
            expires_at: req.expires_at,
        })
    }

    async fn create_order_refund(
        &self,
        order_ref: &str,
        payment_id: &str,
        req: &CreateProviderRefundRequest,
    ) -> Result<ProviderRefundVerdict, PaymentError> {
        let url = format!("{}/v1/orders/{order_ref}/refund", self.base_url);
        let mut builder = self
            .client
            .post(&url)
            .bearer_auth(&self.access_token)
            .header("Accept", "application/json")
            .header("X-Idempotency-Key", &req.idempotency_key);

        if let Some(amt) = req.amount {
            builder = builder.json(&json!({
                "transactions": [
                    {
                        "id": payment_id,
                        "amount": format!("{:.2}", amt),
                    }
                ]
            }));
        }

        let response = match builder.send().await {
            Ok(resp) => resp,
            Err(err) => {
                return Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP order refund HTTP transport error: {err}"),
                });
            }
        };

        let status = response.status();
        let body_bytes = match response.bytes().await {
            Ok(b) => b,
            Err(err) => {
                return Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP order refund body read error: {err}"),
                });
            }
        };

        if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Ok(ProviderRefundVerdict::Uncertain {
                reason: format!("MP order refund transient HTTP {}", status.as_u16()),
            });
        }
        if !status.is_success() {
            let msg = serde_json::from_slice::<Value>(&body_bytes)
                .ok()
                .and_then(|v| {
                    v["message"]
                        .as_str()
                        .or_else(|| v["errors"][0]["message"].as_str())
                        .map(ToString::to_string)
                })
                .unwrap_or_else(|| {
                    format!("MP order refund rejected with HTTP {}", status.as_u16())
                });
            return Ok(ProviderRefundVerdict::Failed { reason: msg });
        }

        let parsed: Value = match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(err) => {
                return Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP order refund invalid JSON: {err}"),
                });
            }
        };

        let records = extract_order_refund_records(&parsed);
        let picked = match req.amount {
            Some(target) => records
                .iter()
                .rev()
                .find(|r| r.amount.normalize() == target.normalize())
                .or_else(|| records.last()),
            None => records.last(),
        };

        if let Some(rec) = picked {
            let amount = if rec.amount > Decimal::ZERO {
                rec.amount
            } else {
                req.amount.unwrap_or(Decimal::ZERO)
            };
            return match rec.status.as_str() {
                "refunded" | "approved" | "processed" => Ok(ProviderRefundVerdict::Confirmed {
                    provider_refund_id: rec.provider_refund_id.clone(),
                    amount,
                    provider_status: rec.status.clone(),
                }),
                "rejected" | "cancelled" | "canceled" | "failed" => {
                    Ok(ProviderRefundVerdict::Failed {
                        reason: format!("MP order refund returned status '{}'", rec.status),
                    })
                }
                other => Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP order refund returned ambiguous status '{other}'"),
                }),
            };
        }

        Ok(ProviderRefundVerdict::Uncertain {
            reason: "MP order refund response missing refund transaction record".into(),
        })
    }

    async fn fetch_json(&self, url: &str) -> Result<Option<Value>, PaymentError> {
        let resp = self
            .client
            .get(url)
            .bearer_auth(&self.access_token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| PaymentError::ProviderUnavailable(format!("MP GET error: {e}")))?;

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(PaymentError::ProviderUnavailable(format!(
                "MP GET returned HTTP {}",
                status.as_u16()
            )));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| PaymentError::ProviderUnavailable(format!("MP GET read error: {e}")))?;
        let val: Value = serde_json::from_slice(&bytes)
            .map_err(|e| PaymentError::ProviderUnavailable(format!("invalid MP JSON: {e}")))?;
        Ok(Some(val))
    }
}

impl PaymentProvider for MercadoPagoPaymentAdapter {
    fn provider_code(&self) -> &'static str {
        MERCADO_PAGO_PROVIDER_CODE
    }

    fn mode(&self) -> MercadoPagoMode {
        self.mode
    }

    async fn create_checkout_session(
        &self,
        req: &CreateCheckoutSessionRequest,
    ) -> Result<CreatedCheckoutSession, PaymentError> {
        match self.mode {
            MercadoPagoMode::Orders => self.create_via_orders_api(req).await,
            MercadoPagoMode::Preferences => self.create_via_preferences_api(req).await,
        }
    }

    async fn query_by_resource(
        &self,
        event_type: &str,
        resource_id: &str,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        let clean_id = resource_id.trim();
        if clean_id.is_empty() {
            return Ok(OfficialPaymentVerdict::Uncertain {
                reason: "empty provider resource id".into(),
            });
        }

        let normalized_type = event_type.trim().to_ascii_lowercase();
        let url = if normalized_type.contains("order") {
            format!("{}/v1/orders/{clean_id}", self.base_url)
        } else {
            format!("{}/v1/payments/{clean_id}", self.base_url)
        };

        let Some(body) = self.fetch_json(&url).await? else {
            return Ok(OfficialPaymentVerdict::Uncertain {
                reason: format!("provider resource {clean_id} not found (404)"),
            });
        };

        if normalized_type.contains("order") {
            Ok(parse_order_verdict(&body, None))
        } else {
            Ok(parse_payment_verdict(&body))
        }
    }

    async fn query_by_external_reference(
        &self,
        order_id: Uuid,
        order_created_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        let ext_ref = order_id.to_string();

        if self.mode == MercadoPagoMode::Orders {
            let begin = (order_created_at - chrono::Duration::hours(1)).to_rfc3339();
            let end = (now + chrono::Duration::hours(1)).to_rfc3339();
            let url = format!(
                "{}/v1/orders?external_reference={ext_ref}&begin_date={}&end_date={}&limit=10",
                self.base_url,
                url_encode_minimal(&begin),
                url_encode_minimal(&end)
            );
            match self.fetch_json(&url).await {
                Ok(Some(val)) => {
                    if let Some(arr) = val["data"].as_array().or_else(|| val["results"].as_array())
                        && !arr.is_empty()
                    {
                        return Ok(combine_verdicts(
                            arr.iter().map(|o| parse_order_verdict(o, Some(&ext_ref))),
                            &ext_ref,
                        ));
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    return Ok(OfficialPaymentVerdict::Uncertain {
                        reason: format!(
                            "orders lookup failed in Orders mode (refusing fallback): {err}"
                        ),
                    });
                }
            }
        }

        // Classic / universal search by external_reference on Payments API
        let search_url = format!(
            "{}/v1/payments/search?external_reference={ext_ref}&sort=date_created&criteria=desc",
            self.base_url
        );
        let Some(body) = self.fetch_json(&search_url).await? else {
            return Ok(OfficialPaymentVerdict::Uncertain {
                reason: "payment search returned 404".into(),
            });
        };

        let Some(results) = body["results"].as_array() else {
            return Ok(OfficialPaymentVerdict::Uncertain {
                reason: "payment search response missing results array".into(),
            });
        };

        Ok(combine_verdicts(
            results.iter().map(parse_payment_verdict),
            &ext_ref,
        ))
    }

    async fn cancel_checkout_session(
        &self,
        provider_reference: &str,
        idempotency_key: &str,
    ) -> Result<OfficialPaymentVerdict, PaymentError> {
        let clean_ref = provider_reference.trim();
        if self.mode != MercadoPagoMode::Orders || clean_ref.is_empty() {
            return Ok(OfficialPaymentVerdict::Uncertain {
                reason: "session cancellation is only supported in Mercado Pago Orders mode".into(),
            });
        }

        let url = format!("{}/v1/orders/{clean_ref}/cancel", self.base_url);
        let response = match self
            .client
            .post(&url)
            .bearer_auth(&self.access_token)
            .header("Accept", "application/json")
            .header("X-Idempotency-Key", idempotency_key)
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                return Ok(OfficialPaymentVerdict::Uncertain {
                    reason: format!("MP order cancel HTTP error: {err}"),
                });
            }
        };

        let status = response.status();
        let body_bytes = match response.bytes().await {
            Ok(b) => b,
            Err(err) => {
                return Ok(OfficialPaymentVerdict::Uncertain {
                    reason: format!("MP order cancel read error: {err}"),
                });
            }
        };

        if !status.is_success() {
            return Ok(OfficialPaymentVerdict::Uncertain {
                reason: format!("MP order cancel returned HTTP {}", status.as_u16()),
            });
        }

        let parsed: Value = match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(err) => {
                return Ok(OfficialPaymentVerdict::Uncertain {
                    reason: format!("invalid MP order cancel JSON: {err}"),
                });
            }
        };

        Ok(parse_order_verdict(&parsed, None))
    }

    async fn create_refund(
        &self,
        req: &CreateProviderRefundRequest,
    ) -> Result<ProviderRefundVerdict, PaymentError> {
        let clean_payment_id = req.provider_payment_id.trim();
        if clean_payment_id.is_empty() {
            return Err(PaymentError::InvalidInput(
                "provider_payment_id must not be empty for refund".into(),
            ));
        }

        if self.mode == MercadoPagoMode::Orders
            && let Some(order_ref) = req
                .provider_order_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            return self
                .create_order_refund(order_ref, clean_payment_id, req)
                .await;
        }

        let url = format!("{}/v1/payments/{clean_payment_id}/refunds", self.base_url);
        let payload = match req.amount {
            Some(amt) => {
                let amount_num: Value =
                    serde_json::from_str(&format!("{:.2}", amt)).unwrap_or_else(|_| json!(0));
                json!({ "amount": amount_num })
            }
            None => json!({}),
        };

        let response = match self
            .client
            .post(&url)
            .bearer_auth(&self.access_token)
            .header("Accept", "application/json")
            .header("X-Idempotency-Key", &req.idempotency_key)
            .json(&payload)
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                return Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP refund HTTP transport error: {err}"),
                });
            }
        };

        let status = response.status();
        let body_bytes = match response.bytes().await {
            Ok(b) => b,
            Err(err) => {
                return Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP refund body read error: {err}"),
                });
            }
        };

        if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Ok(ProviderRefundVerdict::Uncertain {
                reason: format!("MP refund transient HTTP {}", status.as_u16()),
            });
        }
        if !status.is_success() {
            let msg = serde_json::from_slice::<Value>(&body_bytes)
                .ok()
                .and_then(|v| v["message"].as_str().map(ToString::to_string))
                .unwrap_or_else(|| format!("MP refund rejected with HTTP {}", status.as_u16()));
            return Ok(ProviderRefundVerdict::Failed { reason: msg });
        }

        let parsed: Value = match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(err) => {
                return Ok(ProviderRefundVerdict::Uncertain {
                    reason: format!("MP refund invalid JSON: {err}"),
                });
            }
        };

        let refund_id = parse_id_field(&parsed["id"]);
        let provider_status = parsed["status"]
            .as_str()
            .unwrap_or("unknown")
            .trim()
            .to_ascii_lowercase();
        let amount = parse_decimal_field(&parsed["amount"])
            .or(req.amount)
            .unwrap_or(Decimal::ZERO);

        match (refund_id, provider_status.as_str()) {
            (Some(rid), "approved" | "refunded" | "processed") => {
                Ok(ProviderRefundVerdict::Confirmed {
                    provider_refund_id: rid,
                    amount,
                    provider_status,
                })
            }
            (Some(_), "rejected" | "cancelled" | "canceled" | "failed") => {
                Ok(ProviderRefundVerdict::Failed {
                    reason: format!("MP refund returned status '{provider_status}'"),
                })
            }
            _ => Ok(ProviderRefundVerdict::Uncertain {
                reason: format!("MP refund returned ambiguous status '{provider_status}'"),
            }),
        }
    }

    async fn list_refunds(
        &self,
        provider_payment_id: &str,
        provider_order_id: Option<&str>,
    ) -> Result<Vec<ProviderRefundRecord>, PaymentError> {
        if self.mode == MercadoPagoMode::Orders
            && let Some(order_ref) = provider_order_id.map(str::trim).filter(|s| !s.is_empty())
        {
            let url = format!("{}/v1/orders/{order_ref}", self.base_url);
            let Some(body) = self.fetch_json(&url).await? else {
                return Ok(Vec::new());
            };
            return Ok(extract_order_refund_records(&body));
        }

        let clean_payment_id = provider_payment_id.trim();
        if clean_payment_id.is_empty() {
            return Ok(Vec::new());
        }

        let url = format!("{}/v1/payments/{clean_payment_id}/refunds", self.base_url);
        let Some(body) = self.fetch_json(&url).await? else {
            return Ok(Vec::new());
        };

        let Some(arr) = body.as_array() else {
            return Ok(Vec::new());
        };

        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let Some(provider_refund_id) = parse_id_field(&item["id"]) else {
                continue;
            };
            let amount = parse_decimal_field(&item["amount"]).unwrap_or(Decimal::ZERO);
            let status = item["status"]
                .as_str()
                .unwrap_or("unknown")
                .trim()
                .to_ascii_lowercase();
            out.push(ProviderRefundRecord {
                provider_refund_id,
                amount,
                status,
            });
        }
        Ok(out)
    }
}

fn extract_checkout_url(parsed: &Value, prefer_sandbox: bool) -> Option<String> {
    let candidates: &[Option<&str>] = if prefer_sandbox {
        &[
            parsed["sandbox_init_point"].as_str(),
            parsed["checkout_url"].as_str(),
            parsed["init_point"].as_str(),
            parsed["integration_data"]["checkout_url"].as_str(),
        ]
    } else {
        &[
            parsed["checkout_url"].as_str(),
            parsed["init_point"].as_str(),
            parsed["sandbox_init_point"].as_str(),
            parsed["integration_data"]["checkout_url"].as_str(),
        ]
    };

    candidates
        .iter()
        .flatten()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn parse_decimal_field(val: &Value) -> Option<Decimal> {
    if let Some(s) = val.as_str() {
        Decimal::from_str(s.trim()).ok()
    } else if val.is_number() {
        Decimal::from_str(&val.to_string()).ok()
    } else {
        None
    }
}

fn parse_id_field(val: &Value) -> Option<String> {
    val.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| val.as_i64().map(|n| n.to_string()))
        .or_else(|| val.as_u64().map(|n| n.to_string()))
}

fn extract_order_refund_records(order: &Value) -> Vec<ProviderRefundRecord> {
    let mut raw_items: Vec<&Value> = Vec::new();
    if let Some(arr) = order["transactions"]["refunds"].as_array() {
        raw_items.extend(arr.iter());
    }
    if let Some(txs) = order["transactions"].as_array() {
        for tx in txs {
            if let Some(arr) = tx["refunds"].as_array() {
                raw_items.extend(arr.iter());
            }
        }
    }
    if let Some(arr) = order["refunds"].as_array() {
        raw_items.extend(arr.iter());
    }

    let mut out = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        let Some(provider_refund_id) = parse_id_field(&item["id"]) else {
            continue;
        };
        let amount = parse_decimal_field(&item["amount"]).unwrap_or(Decimal::ZERO);
        let status = item["status"]
            .as_str()
            .unwrap_or("unknown")
            .trim()
            .to_ascii_lowercase();
        out.push(ProviderRefundRecord {
            provider_refund_id,
            amount,
            status,
        });
    }
    out
}

fn parse_payment_verdict(p: &Value) -> OfficialPaymentVerdict {
    let ext_ref = p["external_reference"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let payment_id = parse_id_field(&p["id"]);
    let collector_id = parse_id_field(&p["collector_id"]).or_else(|| parse_id_field(&p["user_id"]));
    let status = p["status"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let status_detail = p["status_detail"].as_str().map(|s| s.trim().to_string());
    let currency = p["currency_id"]
        .as_str()
        .unwrap_or("BRL")
        .trim()
        .to_ascii_uppercase();
    let amount = parse_decimal_field(&p["transaction_amount"]);

    match status.as_str() {
        "approved" => match (payment_id, amount) {
            (Some(pid), Some(amt)) => OfficialPaymentVerdict::Approved {
                provider_payment_id: pid,
                external_reference: ext_ref,
                collector_id,
                currency,
                amount: amt,
                provider_status: status,
                provider_status_detail: status_detail,
            },
            _ => OfficialPaymentVerdict::Uncertain {
                reason: "approved MP payment missing id or transaction_amount".into(),
            },
        },
        "pending" | "in_process" | "authorized" | "in_mediation" => {
            OfficialPaymentVerdict::Pending {
                provider_payment_id: payment_id,
                external_reference: ext_ref,
                provider_status: status,
                provider_status_detail: status_detail,
            }
        }
        "rejected" | "canceled" | "cancelled" | "expired" => {
            OfficialPaymentVerdict::DefinitivelyFailed {
                provider_payment_id: payment_id,
                external_reference: ext_ref,
                provider_status: status,
                provider_status_detail: status_detail,
            }
        }
        other => OfficialPaymentVerdict::Uncertain {
            reason: format!("unmapped MP payment status '{other}'"),
        },
    }
}

fn parse_order_verdict(order: &Value, fallback_ext_ref: Option<&str>) -> OfficialPaymentVerdict {
    let ext_ref = order["external_reference"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(fallback_ext_ref)
        .unwrap_or_default()
        .to_string();

    let order_id = order["id"].as_str().map(|s| s.trim().to_string());
    let order_collector_id =
        parse_id_field(&order["user_id"]).or_else(|| parse_id_field(&order["collector_id"]));
    let status = order["status"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let status_detail = order["status_detail"]
        .as_str()
        .map(|s| s.trim().to_string());

    let closed_checkout = || {
        let provider_order_id = order_id.as_ref().filter(|id| !id.is_empty())?;
        if ext_ref.is_empty() || !matches!(status.as_str(), "canceled" | "cancelled" | "expired") {
            return None;
        }
        Some(OfficialPaymentVerdict::ClosedCheckout {
            provider_order_id: provider_order_id.clone(),
            external_reference: ext_ref.clone(),
            provider_status: status.clone(),
            provider_status_detail: status_detail.clone(),
        })
    };

    let transactions = &order["transactions"];
    let payments = &transactions["payments"];
    if (!transactions.is_null() && !transactions.is_object())
        || (!payments.is_null() && !payments.is_array())
    {
        return OfficialPaymentVerdict::Uncertain {
            reason: "invalid payments in Mercado Pago order".into(),
        };
    }
    if let Some(payments) = payments.as_array()
        && !payments.is_empty()
    {
        let mut mapped = Vec::with_capacity(payments.len());
        for pay in payments {
            if !pay.is_object() {
                mapped.push(OfficialPaymentVerdict::Uncertain {
                    reason: "invalid payment in Mercado Pago order".into(),
                });
                continue;
            }
            let mut p = pay.clone();
            if p.get("external_reference").is_none() {
                p["external_reference"] = json!(&ext_ref);
            }
            if p.get("transaction_amount").is_none()
                && let Some(amt) = p
                    .get("amount")
                    .cloned()
                    .or_else(|| order.get("total_amount").cloned())
            {
                p["transaction_amount"] = amt;
            }
            if p.get("currency_id").is_none() {
                p["currency_id"] = order
                    .get("currency")
                    .cloned()
                    .unwrap_or_else(|| json!("BRL"));
            }
            if p.get("collector_id").is_none()
                && p.get("user_id").is_none()
                && let Some(cid) = order_collector_id.as_deref()
            {
                p["collector_id"] = json!(cid);
            }
            mapped.push(parse_payment_verdict(&p));
        }
        let verdict = combine_verdicts(mapped.into_iter(), &ext_ref);
        return match verdict {
            OfficialPaymentVerdict::DefinitivelyFailed { .. } => {
                closed_checkout().unwrap_or_else(|| OfficialPaymentVerdict::Uncertain {
                    reason:
                        "rejected payments do not establish that the checkout session is closed"
                            .into(),
                })
            }
            verdict => verdict,
        };
    }
    if let Some(closed) = closed_checkout() {
        return closed;
    }

    let currency = order["currency"]
        .as_str()
        .unwrap_or("BRL")
        .trim()
        .to_ascii_uppercase();
    let amount = parse_decimal_field(&order["total_paid_amount"])
        .or_else(|| parse_decimal_field(&order["total_amount"]));

    match status.as_str() {
        "processed" | "paid" | "approved" => match (order_id, amount) {
            (Some(pid), Some(amt)) => OfficialPaymentVerdict::Approved {
                provider_payment_id: pid,
                external_reference: ext_ref,
                collector_id: order_collector_id,
                currency,
                amount: amt,
                provider_status: status,
                provider_status_detail: status_detail,
            },
            _ => OfficialPaymentVerdict::Uncertain {
                reason: "processed MP order missing id or amount".into(),
            },
        },
        "created" | "action_required" | "pending" | "in_process" => {
            OfficialPaymentVerdict::Pending {
                provider_payment_id: order_id,
                external_reference: ext_ref,
                provider_status: status,
                provider_status_detail: status_detail,
            }
        }
        "failed" | "rejected" => OfficialPaymentVerdict::DefinitivelyFailed {
            provider_payment_id: order_id,
            external_reference: ext_ref,
            provider_status: status,
            provider_status_detail: status_detail,
        },
        other => OfficialPaymentVerdict::Uncertain {
            reason: format!("unmapped MP order status '{other}'"),
        },
    }
}

/// COM-07 / COM-08 precedence across multiple provider records for the same external_reference:
/// Approved, pending and uncertain records take precedence over terminal outcomes.
fn combine_verdicts(
    verdicts: impl Iterator<Item = OfficialPaymentVerdict>,
    ext_ref: &str,
) -> OfficialPaymentVerdict {
    let mut pending: Option<OfficialPaymentVerdict> = None;
    let mut uncertain: Option<OfficialPaymentVerdict> = None;
    let mut failed: Option<OfficialPaymentVerdict> = None;

    for v in verdicts {
        match v {
            OfficialPaymentVerdict::Approved { .. } => return v,
            OfficialPaymentVerdict::Pending { .. } => {
                if pending.is_none() {
                    pending = Some(v);
                }
            }
            OfficialPaymentVerdict::Uncertain { .. } => {
                if uncertain.is_none() {
                    uncertain = Some(v);
                }
            }
            OfficialPaymentVerdict::DefinitivelyFailed { .. }
            | OfficialPaymentVerdict::ClosedCheckout { .. } => {
                if failed.is_none() {
                    failed = Some(v);
                }
            }
        }
    }

    pending
        .or(uncertain)
        .or(failed)
        .unwrap_or_else(|| OfficialPaymentVerdict::Uncertain {
            reason: format!("no verdicts available for external_reference {ext_ref}"),
        })
}

fn url_encode_minimal(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
