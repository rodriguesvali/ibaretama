use std::time::Duration;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::checkout::application::confirm_checkout::CheckoutPaymentSessionInfo;
use crate::identity::adapters::{
    inbound::{
        csrf::verify_csrf,
        session::{SessionPolicy, validate_and_touch_session},
    },
    outbound::pg_repository::PgIdentityRepository,
};
use crate::payments::{application::PaymentService, domain::PaymentError};
use crate::shared::{
    problem::{ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
};

/// Strict 64 KiB cap on Mercado Pago webhook payloads to prevent memory/DoS abuse (DAT-05 / COM-07).
pub const MAX_WEBHOOK_BODY_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct PaymentsHttpState {
    pub identity_repo: PgIdentityRepository,
    pub payment_service: PaymentService,
    pub session_policy: SessionPolicy,
    pub allowed_origins: Vec<String>,
    pub webhook_limiter: FixedWindowRateLimiter,
    pub retry_limiter: FixedWindowRateLimiter,
}

impl PaymentsHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        payment_service: PaymentService,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            payment_service,
            session_policy: SessionPolicy::default(),
            allowed_origins,
            webhook_limiter: FixedWindowRateLimiter::new(120, Duration::from_secs(60)),
            retry_limiter: FixedWindowRateLimiter::new(5, Duration::from_secs(60)),
        }
    }
}

pub fn payment_routes(state: PaymentsHttpState) -> Router {
    let webhook_route = Router::new()
        .route("/webhooks/mercado-pago", post(receive_mercadopago_webhook))
        .layer(DefaultBodyLimit::max(MAX_WEBHOOK_BODY_BYTES))
        .with_state(state.clone());

    let customer_routes = Router::new()
        .route(
            "/me/orders/{order_id}/retry-payment",
            post(retry_order_payment),
        )
        .with_state(state);

    webhook_route.merge(customer_routes)
}

#[derive(Debug, Deserialize)]
pub struct MercadoPagoWebhookQuery {
    #[serde(rename = "data.id")]
    pub data_id: Option<String>,
    #[serde(rename = "type")]
    pub event_type: Option<String>,
    pub topic: Option<String>,
    pub id: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookAckResponseDto {
    pub received: bool,
    pub inbox_id: Uuid,
    pub deduplicated: bool,
}

/// COM-07 / DAT-05: Mercado Pago official Webhook receiver.
/// - NO browser CSRF check (server-to-server signed webhook)
/// - Strict 64 KiB body limit (413 Payload Too Large)
/// - Mandatory HMAC-SHA256 `x-signature` verification (401 Unauthorized)
/// - Persists durably into `payment_inbox` BEFORE returning 200 OK
#[utoipa::path(
    post,
    path = "/api/v1/webhooks/mercado-pago",
    tag = "payments",
    request_body(content = String, description = "Notificação JSON assinada do Mercado Pago", content_type = "application/json"),
    responses(
        (status = 200, description = "Webhook autenticado e persistido de forma durável em payment_inbox", body = WebhookAckResponseDto),
        (status = 400, description = "Payload JSON ou identificador inválido", body = ProblemDetails),
        (status = 401, description = "Assinatura HMAC-SHA256 x-signature inválida ou ausente", body = ProblemDetails),
        (status = 413, description = "Corpo excede o limite de 64 KiB", body = ProblemDetails),
        (status = 429, description = "Limite de taxa excedido", body = ProblemDetails)
    )
)]
pub async fn receive_mercadopago_webhook(
    State(state): State<PaymentsHttpState>,
    headers: HeaderMap,
    Query(query): Query<MercadoPagoWebhookQuery>,
    body: Bytes,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);

    if body.len() > MAX_WEBHOOK_BODY_BYTES {
        return Err(ProblemDetails::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PAYLOAD_TOO_LARGE",
            "Payload Too Large",
            "Webhook payload exceeds maximum allowed size.",
        )
        .with_request_id(request_id)
        .into_response());
    }

    let rate_key = format!("mp_webhook:ip:{}", client_ip_key(&headers));
    if let Err(retry_after) = state.webhook_limiter.check(&rate_key) {
        return Err(rate_limit_response(retry_after, request_id));
    }

    let payload: Value = serde_json::from_slice(&body).map_err(|_| {
        ProblemDetails::bad_request("INVALID_WEBHOOK_JSON", "Malformed JSON webhook body.")
            .with_request_id(request_id.clone())
            .into_response()
    })?;

    let x_signature = headers.get("x-signature").and_then(|v| v.to_str().ok());
    let x_request_id = headers.get("x-request-id").and_then(|v| v.to_str().ok());

    let query_data_id = query.data_id.as_deref().or(query.id.as_deref());
    let body_data_id_owned = payload["data"]["id"]
        .as_str()
        .map(ToString::to_string)
        .or_else(|| payload["data"]["id"].as_i64().map(|n| n.to_string()))
        .or_else(|| payload["data"]["id"].as_u64().map(|n| n.to_string()));

    let event_type = query
        .event_type
        .as_deref()
        .or(query.topic.as_deref())
        .or_else(|| payload["type"].as_str())
        .or_else(|| payload["topic"].as_str())
        .unwrap_or("payment");

    let (inbox_id, is_new) = state
        .payment_service
        .receive_mercadopago_webhook(
            x_signature,
            x_request_id,
            query_data_id,
            event_type,
            body_data_id_owned.as_deref(),
            &payload,
            Utc::now(),
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok((
        StatusCode::OK,
        Json(WebhookAckResponseDto {
            received: true,
            inbox_id,
            deduplicated: !is_new,
        }),
    )
        .into_response())
}

#[utoipa::path(
    post,
    path = "/api/v1/me/orders/{order_id}/retry-payment",
    tag = "payments",
    params(("order_id" = Uuid, Path, description = "ID do pedido pendente de pagamento")),
    responses(
        (status = 200, description = "Sessão de pagamento retomada ou conciliada com segurança", body = CheckoutPaymentSessionInfo),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado para o cliente", body = ProblemDetails),
        (status = 409, description = "Pedido não elegível para retomada de pagamento", body = ProblemDetails),
        (status = 503, description = "Provedor de pagamento temporariamente indisponível", body = ProblemDetails)
    )
)]
pub async fn retry_order_payment(
    State(state): State<PaymentsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();

    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|_| {
                ProblemDetails::unauthorized("Authentication required to retry payment.")
                    .with_request_id(request_id.clone())
                    .into_response()
            })?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let customer_id = auth.user.id.into_inner();
    let rate_key = format!("retry_payment:user:{customer_id}");
    if let Err(retry_after) = state.retry_limiter.check(&rate_key) {
        return Err(rate_limit_response(retry_after, request_id));
    }

    let info = state
        .payment_service
        .retry_payment_for_customer(customer_id, order_id, now)
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    let mut resp = (StatusCode::OK, Json(info)).into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

fn client_ip_key(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("direct")
        .to_string()
}

fn rate_limit_response(retry_after: u64, request_id: Option<String>) -> Response {
    let mut response =
        ProblemDetails::too_many_requests("Too many payment requests; try again soon.")
            .with_request_id(request_id)
            .into_response();
    if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

fn map_payment_error(err: PaymentError, request_id: Option<String>) -> ProblemDetails {
    let problem = match err {
        PaymentError::InvalidInput(msg) => {
            ProblemDetails::bad_request("INVALID_PAYMENT_INPUT", msg)
        }
        PaymentError::Unauthorized(msg) => ProblemDetails::unauthorized(msg),
        PaymentError::NotFound(msg) => ProblemDetails::not_found(msg),
        PaymentError::Conflict(msg) => ProblemDetails::conflict("PAYMENT_CONFLICT", msg),
        PaymentError::PayloadTooLarge => ProblemDetails::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PAYLOAD_TOO_LARGE",
            "Payload Too Large",
            "Webhook payload exceeds maximum allowed size.",
        ),
        PaymentError::ProviderUnavailable(msg) => {
            tracing::warn!(error = %msg, "payment provider unavailable");
            ProblemDetails::service_unavailable(
                "Provedor de pagamento temporariamente indisponivel. Tente retomar o pagamento em instantes.",
            )
        }
        PaymentError::Internal(msg) => {
            tracing::error!(error = %msg, "internal payment error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}
