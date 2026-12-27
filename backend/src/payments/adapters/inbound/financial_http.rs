use std::str::FromStr;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::{IntoParams, ToSchema};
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
    adapters::outbound::pg_financial_repository::{FinancialPeriodFilter, PgFinancialRepository},
    domain::{
        PaymentError,
        financial::{FinancialOrderLine, FinancialSummaryReport},
    },
};
use crate::shared::problem::{ProblemDetails, extract_request_id};

#[derive(Clone)]
pub struct FinancialHttpState {
    pub identity_repo: PgIdentityRepository,
    pub financial_repo: PgFinancialRepository,
    pub session_policy: SessionPolicy,
    pub allowed_origins: Vec<String>,
}

impl FinancialHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        financial_repo: PgFinancialRepository,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            financial_repo,
            session_policy: SessionPolicy::default(),
            allowed_origins,
        }
    }
}

/// Strictly ADMIN-only financial routes (LOG-09 / ADR-006). MANAGER receives 403 Forbidden on every route!
pub fn financial_admin_routes(state: FinancialHttpState) -> Router {
    Router::new()
        .route("/admin/financial/orders", get(list_financial_orders))
        .route("/admin/financial/summary", get(get_financial_summary))
        .route(
            "/admin/financial/orders/{order_id}/reconciliation",
            patch(update_order_reconciliation),
        )
        .route("/admin/financial/export.csv", get(export_financial_csv))
        .with_state(state)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct FinancialPeriodQuery {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FinancialOrdersResponseDto {
    pub items: Vec<FinancialOrderLine>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateOrderReconciliationRequest {
    pub gateway_fee_amount: String,
    pub gateway_fee_confirmed: bool,
    pub settlement_status: String,
    pub reconciliation_reference: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/financial/orders",
    tag = "financial",
    params(FinancialPeriodQuery),
    responses(
        (status = 200, description = "Relatório operacional por pedido (exclusivo ADMIN — LOG-09)", body = FinancialOrdersResponseDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Acesso restrito exclusivamente a ADMIN (MANAGER recebe 403)", body = ProblemDetails)
    )
)]
pub async fn list_financial_orders(
    State(state): State<FinancialHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<FinancialPeriodQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_admin(&state, &headers, &session, false).await?;

    let items = state
        .financial_repo
        .list_financial_orders(&FinancialPeriodFilter {
            from: query.from,
            to: query.to,
            limit: query.limit.unwrap_or(100),
            offset: query.offset.unwrap_or(0),
        })
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        FinancialOrdersResponseDto { items },
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/financial/summary",
    tag = "financial",
    params(FinancialPeriodQuery),
    responses(
        (status = 200, description = "Consolidado operacional do período (exclusivo ADMIN — LOG-09)", body = FinancialSummaryReport),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Acesso restrito exclusivamente a ADMIN", body = ProblemDetails)
    )
)]
pub async fn get_financial_summary(
    State(state): State<FinancialHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<FinancialPeriodQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_admin(&state, &headers, &session, false).await?;

    let report = state
        .financial_repo
        .get_financial_summary(query.from, query.to)
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, report))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/financial/orders/{order_id}/reconciliation",
    tag = "financial",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    request_body = UpdateOrderReconciliationRequest,
    responses(
        (status = 204, description = "Conciliação e taxas do pedido atualizadas com auditoria (ADMIN-only)"),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 403, description = "Acesso restrito exclusivamente a ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado", body = ProblemDetails)
    )
)]
pub async fn update_order_reconciliation(
    State(state): State<FinancialHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<UpdateOrderReconciliationRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let admin_id = require_admin(&state, &headers, &session, true).await?;

    let fee = Decimal::from_str(body.gateway_fee_amount.trim()).map_err(|_| {
        ProblemDetails::bad_request(
            "INVALID_FINANCIAL_INPUT",
            "gateway_fee_amount deve ser string decimal valida.",
        )
        .with_request_id(request_id.clone())
        .into_response()
    })?;

    state
        .financial_repo
        .upsert_order_reconciliation(
            order_id,
            fee.round_dp(2),
            body.gateway_fee_confirmed,
            &body.settlement_status,
            body.reconciliation_reference.as_deref(),
            &body.notes,
            admin_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/financial/export.csv",
    tag = "financial",
    params(FinancialPeriodQuery),
    responses(
        (status = 200, description = "CSV financeiro operacional restrito a ADMIN (LOG-09)", content_type = "text/csv"),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Exportação CSV restrita exclusivamente a ADMIN", body = ProblemDetails)
    )
)]
pub async fn export_financial_csv(
    State(state): State<FinancialHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<FinancialPeriodQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let admin_id = require_admin(&state, &headers, &session, false).await?;

    let csv = state
        .financial_repo
        .export_financial_csv(query.from, query.to, admin_id, request_id.clone())
        .await
        .map_err(|err| map_payment_error(err, request_id).into_response())?;

    let mut resp = (StatusCode::OK, csv).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"ibaretama-financeiro-operacional.csv\""),
    );
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

async fn require_admin(
    state: &FinancialHttpState,
    headers: &HeaderMap,
    session: &Session,
    check_csrf: bool,
) -> Result<Uuid, Response> {
    let request_id = extract_request_id(headers);
    let auth = validate_and_touch_session(
        session,
        &state.identity_repo,
        state.session_policy,
        Utc::now(),
    )
    .await
    .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    if auth.user.role != Role::Admin {
        return Err(ProblemDetails::forbidden(
            "Relatorios financeiros, custos e exportacao CSV sao restritos exclusivamente a ADMIN (LOG-09 / ADR-006).",
        )
        .with_request_id(request_id)
        .into_response());
    }
    if check_csrf {
        verify_csrf(headers, &auth.csrf_token, &state.allowed_origins)
            .map_err(IntoResponse::into_response)?;
    }
    Ok(auth.user.id.into_inner())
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
        PaymentError::InvalidInput(msg) => {
            ProblemDetails::bad_request("INVALID_FINANCIAL_INPUT", msg)
        }
        PaymentError::Unauthorized(msg) => ProblemDetails::unauthorized(msg),
        PaymentError::NotFound(msg) => ProblemDetails::not_found(msg),
        PaymentError::Conflict(msg) => ProblemDetails::conflict("FINANCIAL_CONFLICT", msg),
        PaymentError::PayloadTooLarge => ProblemDetails::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PAYLOAD_TOO_LARGE",
            "Payload Too Large",
            "Payload exceeds maximum allowed size.",
        ),
        PaymentError::ProviderUnavailable(msg) => {
            tracing::warn!(error = %msg, "provider unavailable");
            ProblemDetails::service_unavailable("Servico temporariamente indisponivel.")
        }
        PaymentError::Internal(msg) => {
            tracing::error!(error = %msg, "internal financial error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}
