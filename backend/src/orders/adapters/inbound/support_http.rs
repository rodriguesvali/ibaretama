use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use chrono::Utc;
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
use crate::orders::{
    adapters::outbound::pg_support_repository::EnqueueSelectiveEmailInput,
    application::support_service::SupportService,
    domain::{
        OrderError,
        support::{
            EmailNotificationTrigger, EmailOutboxRecord, EmailOutboxStatus, SupportCategory,
            SupportTicketRecord, SupportTicketStatus,
        },
    },
};
use crate::shared::{
    problem::{ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
};

#[derive(Clone)]
pub struct SupportHttpState {
    pub identity_repo: PgIdentityRepository,
    pub support_service: SupportService,
    pub session_policy: SessionPolicy,
    pub allowed_origins: Vec<String>,
    pub public_help_limiter: FixedWindowRateLimiter,
}

impl SupportHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        support_service: SupportService,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            support_service,
            session_policy: SessionPolicy::default(),
            allowed_origins,
            public_help_limiter: FixedWindowRateLimiter::new(5, Duration::from_secs(300)),
        }
    }
}

pub fn support_routes(state: SupportHttpState) -> Router {
    Router::new()
        .route(
            "/public/support/access-help",
            post(create_public_access_help_ticket),
        )
        .route(
            "/me/orders/{order_id}/tickets",
            get(list_my_order_tickets).post(create_my_order_ticket),
        )
        .route(
            "/me/tickets/{ticket_id}/messages",
            post(post_my_ticket_message),
        )
        .route("/admin/tickets", get(list_admin_tickets))
        .route("/admin/tickets/{ticket_id}", get(get_admin_ticket))
        .route(
            "/admin/tickets/{ticket_id}/messages",
            post(post_staff_ticket_message),
        )
        .route(
            "/admin/tickets/{ticket_id}/status",
            patch(update_staff_ticket_status),
        )
        .route(
            "/admin/notifications/outbox",
            get(list_email_outbox).post(enqueue_selective_email),
        )
        .route(
            "/admin/notifications/{outbox_id}/resend",
            post(resend_email_notification),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCustomerTicketRequest {
    pub category: SupportCategory,
    pub subject: String,
    pub message: String,
    pub evidence_reference: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreatePublicAccessHelpRequest {
    pub requester_email: String,
    pub subject: String,
    pub message: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AppendTicketMessageRequest {
    pub body: String,
    pub evidence_reference: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StaffReplyTicketRequest {
    pub body: String,
    pub evidence_reference: Option<String>,
    pub notify_trigger: Option<EmailNotificationTrigger>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StaffReplyTicketResponse {
    pub ticket: SupportTicketRecord,
    pub enqueued_notification: Option<EmailOutboxRecord>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTicketStatusRequest {
    pub status: SupportTicketStatus,
    pub resolution_summary: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EnqueueSelectiveEmailRequest {
    pub dedup_key: String,
    pub order_id: Option<Uuid>,
    pub ticket_id: Option<Uuid>,
    pub trigger_type: EmailNotificationTrigger,
    pub recipient_email: String,
    pub subject: String,
    pub body_text: String,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct AdminTicketsQuery {
    pub status: Option<SupportTicketStatus>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct AdminOutboxQuery {
    pub status: Option<EmailOutboxStatus>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TicketListResponseDto {
    pub items: Vec<SupportTicketRecord>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EmailOutboxListResponseDto {
    pub items: Vec<EmailOutboxRecord>,
}

#[utoipa::path(
    post,
    path = "/api/v1/public/support/access-help",
    tag = "support",
    request_body = CreatePublicAccessHelpRequest,
    responses(
        (status = 201, description = "Protocolo de ajuda de acesso registrado (LOG-08)", body = SupportTicketRecord),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 429, description = "Limite de taxa excedido", body = ProblemDetails)
    )
)]
pub async fn create_public_access_help_ticket(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    Json(body): Json<CreatePublicAccessHelpRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let ip_key = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("direct");
    if let Err(retry_after) = state
        .public_help_limiter
        .check(&format!("public_help:{ip_key}"))
    {
        let mut resp = ProblemDetails::too_many_requests(
            "Muitas solicitacoes de ajuda em pouco tempo; tente novamente em instantes.",
        )
        .with_request_id(request_id)
        .into_response();
        if let Ok(v) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, v);
        }
        return Err(resp);
    }

    let ticket = state
        .support_service
        .create_public_access_help_ticket(
            &body.requester_email,
            &body.subject,
            &body.message,
            Utc::now(),
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, ticket))
}

#[utoipa::path(
    get,
    path = "/api/v1/me/orders/{order_id}/tickets",
    tag = "support",
    params(("order_id" = Uuid, Path, description = "ID do pedido do cliente")),
    responses(
        (status = 200, description = "Tickets de atendimento do pedido", body = TicketListResponseDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado", body = ProblemDetails)
    )
)]
pub async fn list_my_order_tickets(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(
        &session,
        &state.identity_repo,
        state.session_policy,
        Utc::now(),
    )
    .await
    .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    let items = state
        .support_service
        .list_customer_order_tickets(order_id, auth.user.id.into_inner())
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        TicketListResponseDto { items },
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/me/orders/{order_id}/tickets",
    tag = "support",
    params(("order_id" = Uuid, Path, description = "ID do pedido do cliente")),
    request_body = CreateCustomerTicketRequest,
    responses(
        (status = 201, description = "Ticket de atendimento criado vinculado ao pedido", body = SupportTicketRecord),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado", body = ProblemDetails)
    )
)]
pub async fn create_my_order_ticket(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(body): Json<CreateCustomerTicketRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let ticket = state
        .support_service
        .create_customer_order_ticket(
            order_id,
            auth.user.id.into_inner(),
            body.category,
            &body.subject,
            &body.message,
            body.evidence_reference.as_deref(),
            now,
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, ticket))
}

#[utoipa::path(
    post,
    path = "/api/v1/me/tickets/{ticket_id}/messages",
    tag = "support",
    params(("ticket_id" = Uuid, Path, description = "ID do ticket do cliente")),
    request_body = AppendTicketMessageRequest,
    responses(
        (status = 200, description = "Mensagem registrada no ticket", body = SupportTicketRecord),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 404, description = "Ticket não encontrado", body = ProblemDetails)
    )
)]
pub async fn post_my_ticket_message(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(ticket_id): Path<Uuid>,
    Json(body): Json<AppendTicketMessageRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let ticket = state
        .support_service
        .append_customer_message(
            ticket_id,
            auth.user.id.into_inner(),
            &body.body,
            body.evidence_reference.as_deref(),
            now,
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, ticket))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/tickets",
    tag = "support",
    params(AdminTicketsQuery),
    responses(
        (status = 200, description = "Lista operacional de atendimentos", body = TicketListResponseDto),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN", body = ProblemDetails)
    )
)]
pub async fn list_admin_tickets(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<AdminTicketsQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_staff(&state, &headers, &session, false).await?;

    let items = state
        .support_service
        .list_admin_tickets(
            query.status,
            query.limit.unwrap_or(50),
            query.offset.unwrap_or(0),
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        TicketListResponseDto { items },
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/tickets/{ticket_id}",
    tag = "support",
    params(("ticket_id" = Uuid, Path, description = "ID do ticket")),
    responses(
        (status = 200, description = "Detalhes do ticket e histórico de mensagens", body = SupportTicketRecord),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN", body = ProblemDetails),
        (status = 404, description = "Ticket não encontrado", body = ProblemDetails)
    )
)]
pub async fn get_admin_ticket(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(ticket_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_staff(&state, &headers, &session, false).await?;

    let ticket = state
        .support_service
        .get_admin_ticket(ticket_id)
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, ticket))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/tickets/{ticket_id}/messages",
    tag = "support",
    params(("ticket_id" = Uuid, Path, description = "ID do ticket")),
    request_body = StaffReplyTicketRequest,
    responses(
        (status = 200, description = "Resposta da equipe registrada (e e-mail seletivo enfileirado quando acionado)", body = StaffReplyTicketResponse),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails)
    )
)]
pub async fn post_staff_ticket_message(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(ticket_id): Path<Uuid>,
    Json(body): Json<StaffReplyTicketRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let staff_id = require_staff(&state, &headers, &session, true).await?;

    let (ticket, enqueued_notification) = state
        .support_service
        .append_staff_message(
            ticket_id,
            staff_id,
            &body.body,
            body.evidence_reference.as_deref(),
            body.notify_trigger,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        StaffReplyTicketResponse {
            ticket,
            enqueued_notification,
        },
    ))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/tickets/{ticket_id}/status",
    tag = "support",
    params(("ticket_id" = Uuid, Path, description = "ID do ticket")),
    request_body = UpdateTicketStatusRequest,
    responses(
        (status = 200, description = "Estado do ticket atualizado", body = SupportTicketRecord),
        (status = 400, description = "Resumo de resolução ausente para RESOLVED", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails)
    )
)]
pub async fn update_staff_ticket_status(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(ticket_id): Path<Uuid>,
    Json(body): Json<UpdateTicketStatusRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let staff_id = require_staff(&state, &headers, &session, true).await?;

    let ticket = state
        .support_service
        .update_ticket_status(
            ticket_id,
            body.status,
            body.resolution_summary.as_deref(),
            staff_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, ticket))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/notifications/outbox",
    tag = "support",
    params(AdminOutboxQuery),
    responses(
        (status = 200, description = "Fila durável de notificações seletivas por e-mail (incluindo FAILED_FINAL)", body = EmailOutboxListResponseDto),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN", body = ProblemDetails)
    )
)]
pub async fn list_email_outbox(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<AdminOutboxQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_staff(&state, &headers, &session, false).await?;

    let items = state
        .support_service
        .list_email_outbox(query.status, query.limit.unwrap_or(50))
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        EmailOutboxListResponseDto { items },
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/notifications/outbox",
    tag = "support",
    request_body = EnqueueSelectiveEmailRequest,
    responses(
        (status = 201, description = "Notificação seletiva enfileirada no outbox durável (idempotente por dedup_key)", body = EmailOutboxRecord),
        (status = 400, description = "Gatilho não permitido ou dados inválidos", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails)
    )
)]
pub async fn enqueue_selective_email(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(body): Json<EnqueueSelectiveEmailRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let staff_id = require_staff(&state, &headers, &session, true).await?;

    let rec = state
        .support_service
        .enqueue_selective_email(
            EnqueueSelectiveEmailInput {
                dedup_key: body.dedup_key,
                order_id: body.order_id,
                ticket_id: body.ticket_id,
                trigger_type: body.trigger_type,
                recipient_email: body.recipient_email,
                subject: body.subject,
                body_text: body.body_text,
                now: Utc::now(),
            },
            staff_id,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, rec))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/notifications/{outbox_id}/resend",
    tag = "support",
    params(("outbox_id" = Uuid, Path, description = "ID do registro no email_outbox")),
    responses(
        (status = 200, description = "Reenvio manual auditado reagendado no outbox", body = EmailOutboxRecord),
        (status = 403, description = "Acesso restrito a MANAGER/ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Notificação já enviada", body = ProblemDetails)
    )
)]
pub async fn resend_email_notification(
    State(state): State<SupportHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(outbox_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let staff_id = require_staff(&state, &headers, &session, true).await?;

    let rec = state
        .support_service
        .resend_email_notification(outbox_id, staff_id, request_id.clone(), Utc::now())
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, rec))
}

async fn require_staff(
    state: &SupportHttpState,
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
    if !matches!(auth.user.role, Role::Manager | Role::Admin) {
        return Err(
            ProblemDetails::forbidden("Staff privileges (MANAGER or ADMIN) required.")
                .with_request_id(request_id)
                .into_response(),
        );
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

fn map_order_error(err: OrderError, request_id: Option<String>) -> ProblemDetails {
    let problem = match err {
        OrderError::InvalidInput(msg) => {
            ProblemDetails::bad_request("invalid_support_request", msg)
        }
        OrderError::NotFound(msg) => ProblemDetails::not_found(msg),
        OrderError::Conflict(msg) => ProblemDetails::conflict("support_conflict", msg),
        OrderError::Forbidden(msg) => ProblemDetails::forbidden(msg),
        OrderError::Internal(msg) => {
            tracing::error!(error = %msg, "internal support error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}
