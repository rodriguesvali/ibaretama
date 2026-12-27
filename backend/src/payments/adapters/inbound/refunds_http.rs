use std::str::FromStr;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::identity::{
    adapters::{
        inbound::{
            csrf::verify_csrf,
            session::{SessionPolicy, validate_and_touch_session},
        },
        outbound::pg_repository::PgIdentityRepository,
    },
    domain::{IdentityError, Role},
};
use crate::payments::{
    adapters::outbound::pg_refund_repository::{
        CancelOrderOutcome, CancelStockDestinationInput, OrderPostSaleSummary,
        RecordReturnInspectionOutcome,
    },
    application::refund_service::{CustomerCancelRequestOutcome, RefundService},
    domain::{
        PaymentError,
        refund::{PaymentDisputeRecord, RefundRequestRecord, ReturnInspectionDisposition},
    },
};
use crate::shared::problem::{ProblemDetails, extract_request_id};

#[derive(Clone)]
pub struct RefundsHttpState {
    pub identity_repo: PgIdentityRepository,
    pub refund_service: RefundService,
    pub session_policy: SessionPolicy,
    pub allowed_origins: Vec<String>,
}

impl RefundsHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        refund_service: RefundService,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            refund_service,
            session_policy: SessionPolicy::default(),
            allowed_origins,
        }
    }
}

pub fn refund_routes(state: RefundsHttpState) -> Router {
    Router::new()
        .route(
            "/me/orders/{order_id}/cancel-request",
            post(customer_cancel_request),
        )
        .route("/admin/orders/{order_id}/cancel", post(admin_cancel_order))
        .route(
            "/admin/orders/{order_id}/returns",
            post(admin_record_return_inspection),
        )
        .route(
            "/admin/orders/{order_id}/disputes",
            post(admin_record_payment_dispute),
        )
        .route(
            "/admin/orders/{order_id}/refunds",
            get(admin_get_order_post_sale).post(admin_create_refund_request),
        )
        .route(
            "/admin/refunds/{refund_id}/authorize",
            post(admin_authorize_refund),
        )
        .route(
            "/admin/refunds/{refund_id}/execute",
            post(admin_execute_refund),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CustomerCancelRequestDto {
    pub reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdminCancelOrderRequestDto {
    pub reason: String,
    #[serde(default = "default_true")]
    pub open_refund_request: bool,
    #[serde(default)]
    pub stock_destinations: Vec<CancelStockDestinationInput>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdminRecordReturnRequestDto {
    pub product_id: Uuid,
    pub quantity: i32,
    pub disposition: ReturnInspectionDisposition,
    #[serde(default)]
    pub is_same_unique_specimen: bool,
    pub condition_notes: String,
    pub refund_amount: Option<String>,
    pub refund_reason: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdminRecordDisputeRequestDto {
    pub provider_dispute_id: String,
    pub disputed_amount: String,
    pub reason: String,
    #[serde(default)]
    pub evidence_summary: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdminCreateRefundRequestDto {
    pub requested_amount: String,
    pub reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdminAuthorizeRefundRequestDto {
    #[serde(default)]
    pub authorization_note: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/me/orders/{order_id}/cancel-request",
    tag = "refunds",
    params(("order_id" = Uuid, Path, description = "ID do pedido do cliente")),
    request_body = CustomerCancelRequestDto,
    responses(
        (status = 200, description = "Solicitação de cancelamento ou devolução registrada", body = CustomerCancelRequestOutcome),
        (status = 400, description = "Motivo ausente ou inválido", body = ProblemDetails),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado", body = ProblemDetails),
        (status = 409, description = "Pedido já cancelado", body = ProblemDetails)
    )
)]
pub async fn customer_cancel_request(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<CustomerCancelRequestDto>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let outcome = state
        .refund_service
        .customer_request_cancellation(auth.user.id.into_inner(), order_id, &body.reason, now)
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, outcome))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/orders/{order_id}/cancel",
    tag = "refunds",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    request_body = AdminCancelOrderRequestDto,
    responses(
        (status = 200, description = "Pedido cancelado pré-despacho com destinação explícita do estoque e solicitação de estorno", body = CancelOrderOutcome),
        (status = 400, description = "Entrada inválida", body = ProblemDetails),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Pedido já expedido/cancelado ou pagamento em conciliação", body = ProblemDetails)
    )
)]
pub async fn admin_cancel_order(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<AdminCancelOrderRequestDto>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let actor_id = require_staff_write(
        &state,
        &headers,
        &session,
        &[Role::Manager, Role::Admin],
        now,
    )
    .await?;

    let outcome = state
        .refund_service
        .staff_cancel_order_pre_dispatch(
            order_id,
            actor_id,
            &body.reason,
            body.open_refund_request,
            body.stock_destinations,
            request_id.clone(),
            now,
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, outcome))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/orders/{order_id}/returns",
    tag = "refunds",
    params(("order_id" = Uuid, Path, description = "ID do pedido expedido/entregue")),
    request_body = AdminRecordReturnRequestDto,
    responses(
        (status = 201, description = "Inspeção de devolução registrada (RETURN apenas se apta; LOSS nunca restaura estoque)", body = RecordReturnInspectionOutcome),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Violação de regra de devolução/UNIQUE ou teto de estorno", body = ProblemDetails)
    )
)]
pub async fn admin_record_return_inspection(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<AdminRecordReturnRequestDto>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let actor_id = require_staff_write(
        &state,
        &headers,
        &session,
        &[Role::Manager, Role::Admin],
        now,
    )
    .await?;

    let refund_amount = match body.refund_amount.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(
            parse_money_str(raw, "refund_amount")
                .map_err(|err| map_payment_error(err, request_id.clone()).into_response())?,
        ),
        _ => None,
    };

    let outcome = state
        .refund_service
        .record_return_inspection(
            order_id,
            body.product_id,
            body.quantity,
            body.disposition,
            body.is_same_unique_specimen,
            body.condition_notes,
            refund_amount,
            body.refund_reason,
            actor_id,
            request_id.clone(),
            now,
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, outcome))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/orders/{order_id}/disputes",
    tag = "refunds",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    request_body = AdminRecordDisputeRequestDto,
    responses(
        (status = 201, description = "Disputa/chargeback registrada e despacho bloqueado quando pré-envio", body = PaymentDisputeRecord),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Disputa duplicada", body = ProblemDetails)
    )
)]
pub async fn admin_record_payment_dispute(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<AdminRecordDisputeRequestDto>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let actor_id = require_staff_write(
        &state,
        &headers,
        &session,
        &[Role::Manager, Role::Admin],
        now,
    )
    .await?;

    let disputed_amount = parse_money_str(&body.disputed_amount, "disputed_amount")
        .map_err(|err| map_payment_error(err, request_id.clone()).into_response())?;

    let record = state
        .refund_service
        .record_payment_dispute(
            order_id,
            &body.provider_dispute_id,
            disputed_amount,
            &body.reason,
            &body.evidence_summary,
            actor_id,
            request_id.clone(),
            now,
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, record))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/orders/{order_id}/refunds",
    tag = "refunds",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    responses(
        (status = 200, description = "Resumo pós-venda: estornos, inspeções de devolução e disputas", body = OrderPostSaleSummary),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN", body = ProblemDetails)
    )
)]
pub async fn admin_get_order_post_sale(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    if !matches!(auth.user.role, Role::Manager | Role::Admin) {
        return Err(
            ProblemDetails::forbidden("Staff privileges (MANAGER or ADMIN) required.")
                .with_request_id(request_id)
                .into_response(),
        );
    }

    let summary = state
        .refund_service
        .get_order_post_sale_summary(order_id)
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, summary))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/orders/{order_id}/refunds",
    tag = "refunds",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    request_body = AdminCreateRefundRequestDto,
    responses(
        (status = 201, description = "Solicitação de estorno criada em REQUESTED (aguarda autorização ADMIN)", body = RefundRequestRecord),
        (status = 400, description = "Valor ou motivo inválido", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Valor excede teto estornável capturado", body = ProblemDetails)
    )
)]
pub async fn admin_create_refund_request(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<AdminCreateRefundRequestDto>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let actor_id = require_staff_write(
        &state,
        &headers,
        &session,
        &[Role::Manager, Role::Admin],
        now,
    )
    .await?;

    let requested_amount = parse_money_str(&body.requested_amount, "requested_amount")
        .map_err(|err| map_payment_error(err, request_id.clone()).into_response())?;

    let record = state
        .refund_service
        .create_refund_request(
            order_id,
            requested_amount,
            &body.reason,
            actor_id,
            request_id.clone(),
            now,
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, record))
}

/// Strictly ADMIN-only (COM-09 / ADR-006): MANAGER receives 403 Forbidden.
#[utoipa::path(
    post,
    path = "/api/v1/admin/refunds/{refund_id}/authorize",
    tag = "refunds",
    params(("refund_id" = Uuid, Path, description = "ID da solicitação de estorno")),
    request_body = AdminAuthorizeRefundRequestDto,
    responses(
        (status = 200, description = "Estorno autorizado exclusivamente por ADMIN", body = RefundRequestRecord),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Autorização de estorno restrita exclusivamente a ADMIN (MANAGER recebe 403)", body = ProblemDetails),
        (status = 409, description = "Estado inválido ou teto estornável excedido", body = ProblemDetails)
    )
)]
pub async fn admin_authorize_refund(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(refund_id): Path<Uuid>,
    Json(body): Json<AdminAuthorizeRefundRequestDto>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let actor_id = require_staff_write(&state, &headers, &session, &[Role::Admin], now).await?;

    let record = state
        .refund_service
        .authorize_refund_request(
            refund_id,
            actor_id,
            &body.authorization_note,
            request_id.clone(),
            now,
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, record))
}

/// Strictly ADMIN-only (COM-09 / ADR-006): executes authorized refund against Mercado Pago (with reconciliation on retry).
#[utoipa::path(
    post,
    path = "/api/v1/admin/refunds/{refund_id}/execute",
    tag = "refunds",
    params(("refund_id" = Uuid, Path, description = "ID da solicitação de estorno autorizada")),
    responses(
        (status = 200, description = "Execução/conciliação do estorno concluída (CONFIRMED, FAILED ou UNKNOWN)", body = RefundRequestRecord),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Execução de estorno restrita exclusivamente a ADMIN", body = ProblemDetails),
        (status = 409, description = "Estorno não autorizado ou já confirmado", body = ProblemDetails)
    )
)]
pub async fn admin_execute_refund(
    State(state): State<RefundsHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(refund_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let actor_id = require_staff_write(&state, &headers, &session, &[Role::Admin], now).await?;

    let record = state
        .refund_service
        .execute_refund_request(refund_id, actor_id, request_id.clone(), now)
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, record))
}

async fn require_staff_write(
    state: &RefundsHttpState,
    headers: &HeaderMap,
    session: &Session,
    allowed_roles: &[Role],
    now: chrono::DateTime<Utc>,
) -> Result<Uuid, Response> {
    let request_id = extract_request_id(headers);
    let auth = validate_and_touch_session(session, &state.identity_repo, state.session_policy, now)
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    if !allowed_roles.contains(&auth.user.role) {
        return Err(
            ProblemDetails::forbidden("Insufficient privileges for this operation.")
                .with_request_id(request_id)
                .into_response(),
        );
    }
    verify_csrf(headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;
    Ok(auth.user.id.into_inner())
}

fn parse_money_str(raw: &str, field: &str) -> Result<Decimal, PaymentError> {
    let dec = Decimal::from_str(raw.trim()).map_err(|_| {
        PaymentError::InvalidInput(format!(
            "campo monetario '{field}' deve ser uma string decimal valida"
        ))
    })?;
    if dec <= Decimal::ZERO {
        return Err(PaymentError::InvalidInput(format!(
            "campo monetario '{field}' deve ser maior que zero"
        )));
    }
    Ok(dec.round_dp(2))
}

fn no_store_json<T: Serialize>(status: StatusCode, body: T) -> Response {
    let mut resp = (status, Json(body)).into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

fn map_identity_error(err: IdentityError, request_id: Option<String>) -> ProblemDetails {
    let problem = match err {
        IdentityError::InvalidCredentials(msg) => ProblemDetails::unauthorized(msg),
        IdentityError::UserInactive => ProblemDetails::forbidden("User account is inactive."),
        IdentityError::Forbidden(msg) => ProblemDetails::forbidden(msg),
        IdentityError::InvalidInput(msg) => ProblemDetails::bad_request("invalid_input", msg),
        IdentityError::NotFound(msg) => ProblemDetails::not_found(msg),
        IdentityError::Conflict(msg) => ProblemDetails::conflict("identity_conflict", msg),
        IdentityError::Internal(msg) => {
            tracing::error!(error = %msg, "internal identity error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}

fn map_payment_error(err: PaymentError, request_id: Option<String>) -> ProblemDetails {
    let problem = match err {
        PaymentError::InvalidInput(msg) => ProblemDetails::bad_request("INVALID_REFUND_INPUT", msg),
        PaymentError::Unauthorized(msg) => ProblemDetails::unauthorized(msg),
        PaymentError::NotFound(msg) => ProblemDetails::not_found(msg),
        PaymentError::Conflict(msg) => ProblemDetails::conflict("REFUND_CONFLICT", msg),
        PaymentError::PayloadTooLarge => ProblemDetails::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PAYLOAD_TOO_LARGE",
            "Payload Too Large",
            "Payload exceeds maximum allowed size.",
        ),
        PaymentError::ProviderUnavailable(msg) => {
            tracing::warn!(error = %msg, "payment provider unavailable during refund");
            ProblemDetails::service_unavailable(
                "Provedor de pagamento temporariamente indisponivel para estorno.",
            )
        }
        PaymentError::Internal(msg) => {
            tracing::error!(error = %msg, "internal refund error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}
