use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::identity::adapters::{
    inbound::{
        csrf::verify_csrf,
        session::{AuthenticatedSession, SessionPolicy, validate_and_touch_session},
    },
    outbound::pg_repository::PgIdentityRepository,
};
use crate::inventory::{
    adapters::outbound::pg_repository::PgInventoryRepository,
    application::{
        InventoryService,
        ports::{
            AdminInventoryBalanceItem, AdminMovementCommand, InventoryMovementRecord,
            InventorySettings, MovementListFilter, MovementOutcome, ResolveQuarantineCommand,
            StockIncidentRecord, TransferBetweenSkusCommand, TransferOutcome,
        },
    },
    domain::{
        InventoryError, StockBalance,
        operations::{
            CommittedPool, InventoryBalances, MovementType, QuarantineResolutionAction,
            StockIncidentStatus, StockIncidentType,
        },
    },
};
use crate::shared::{
    problem::{ApiError, ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
};

#[derive(Clone)]
pub struct InventoryHttpState {
    pub identity_repo: PgIdentityRepository,
    pub service: InventoryService<PgInventoryRepository>,
    pub allowed_origins: Vec<String>,
    pub session_policy: SessionPolicy,
    pub mutation_limiter: FixedWindowRateLimiter,
}

impl InventoryHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        inventory_repo: PgInventoryRepository,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            service: InventoryService::new(inventory_repo),
            allowed_origins,
            session_policy: SessionPolicy::default(),
            mutation_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
        }
    }
}

pub fn inventory_admin_routes(state: InventoryHttpState) -> Router {
    Router::new()
        .route(
            "/admin/inventory/initial-entry",
            post(register_initial_entry),
        )
        .route("/admin/inventory/balances", get(list_inventory_balances))
        .route(
            "/admin/inventory/movements",
            get(list_inventory_movements).post(register_inventory_movement),
        )
        .route("/admin/inventory/transfers", post(transfer_inventory_skus))
        .route("/admin/inventory/incidents", get(list_stock_incidents))
        .route(
            "/admin/inventory/incidents/{id}/quarantine-resolve",
            post(resolve_quarantine_incident),
        )
        .route(
            "/admin/inventory/incidents/{id}/reallocate",
            post(reallocate_deficit_incident),
        )
        .route(
            "/admin/inventory/settings",
            get(get_inventory_settings).patch(update_inventory_settings),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InitialEntryRequest {
    pub product_id: Uuid,
    pub quantity: i32,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InitialEntryResponse {
    pub product_id: Uuid,
    pub movement_id: Uuid,
    pub balance: StockBalance,
    pub available_qty: i32,
}

#[derive(Debug, Deserialize)]
pub struct BalanceListQuery {
    pub q: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdminInventoryBalanceDto {
    pub product_id: Uuid,
    pub sku: String,
    pub commercial_name: String,
    pub modality: String,
    pub status: String,
    pub has_initial_entry: bool,
    pub balances: InventoryBalances,
    pub available_qty: i32,
    pub open_incidents_count: i64,
}

#[derive(Debug, Deserialize)]
pub struct MovementListQuery {
    pub product_id: Option<Uuid>,
    pub movement_type: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterMovementRequest {
    pub product_id: Uuid,
    pub movement_type: MovementType,
    pub quantity: i32,
    pub reason: String,
    /// Required when movement_type is COMMITTED_LOSS (RESERVED or SOLD).
    pub committed_pool: Option<CommittedPool>,
    pub reservation_id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub reference_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MovementOutcomeDto {
    pub product_id: Uuid,
    pub movement_id: Uuid,
    pub movement_type: MovementType,
    pub quantity: i32,
    pub balances: InventoryBalances,
    pub available_qty: i32,
    pub incident_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InventoryMovementDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_sku: String,
    pub product_name: String,
    pub movement_type: MovementType,
    pub quantity: i32,
    pub balances_before: InventoryBalances,
    pub balances_after: InventoryBalances,
    pub actor_type: String,
    pub actor_id: Option<Uuid>,
    pub reason: String,
    pub reference_id: Option<Uuid>,
    pub correlation_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MovementListResponse {
    pub items: Vec<InventoryMovementDto>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TransferSkusRequest {
    pub source_product_id: Uuid,
    pub target_product_id: Uuid,
    pub quantity: i32,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TransferOutcomeDto {
    pub correlation_id: Uuid,
    pub source_movement_id: Uuid,
    pub target_movement_id: Uuid,
    pub source_product_id: Uuid,
    pub target_product_id: Uuid,
    pub quantity: i32,
    pub source_balances: InventoryBalances,
    pub target_balances: InventoryBalances,
}

#[derive(Debug, Deserialize)]
pub struct IncidentListQuery {
    pub status: Option<String>,
    pub product_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct StockIncidentDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_sku: String,
    pub product_name: String,
    pub product_modality: String,
    pub incident_type: StockIncidentType,
    pub status: StockIncidentStatus,
    pub quantity: i32,
    pub remaining_qty: i32,
    pub blocking: bool,
    pub reservation_id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub reason: String,
    pub resolution_note: Option<String>,
    pub actor_id: Uuid,
    pub resolved_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResolveQuarantineRequest {
    pub quantity: i32,
    pub action: QuarantineResolutionAction,
    pub note: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReallocateDeficitRequest {
    pub quantity: i32,
    pub note: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct IncidentResolutionResponse {
    pub incident: StockIncidentDto,
    pub movement: MovementOutcomeDto,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InventorySettingsDto {
    pub reservation_ttl_minutes: i32,
    pub updated_by: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateInventorySettingsRequest {
    pub reservation_ttl_minutes: i32,
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/inventory/initial-entry",
    tag = "inventory",
    request_body = InitialEntryRequest,
    responses(
        (status = 201, description = "Entrada inicial auditada registrada", body = InitialEntryResponse),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão ou CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Produto não encontrado", body = ProblemDetails),
        (status = 409, description = "Entrada inicial já realizada ou conflito", body = ProblemDetails)
    )
)]
pub async fn register_initial_entry(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(payload): Json<InitialEntryRequest>,
) -> Result<(StatusCode, Json<InitialEntryResponse>), Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let result = state
        .service
        .register_initial_entry(
            payload.product_id,
            payload.quantity,
            auth.user.id.into_inner(),
            &payload.reason,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id).into_response())?;

    Ok((
        StatusCode::CREATED,
        Json(InitialEntryResponse {
            product_id: result.product_id,
            movement_id: result.movement_id,
            available_qty: result.balance.available(),
            balance: result.balance,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/inventory/balances",
    tag = "inventory",
    responses(
        (status = 200, description = "Saldos reais e déficits por SKU avulso", body = [AdminInventoryBalanceDto]),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão", body = ProblemDetails)
    )
)]
pub async fn list_inventory_balances(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<BalanceListQuery>,
) -> Result<Json<Vec<AdminInventoryBalanceDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff(&state, &session, request_id.clone()).await?;

    let items = state
        .service
        .list_admin_balances(auth.user.role, query.q.as_deref())
        .await
        .map_err(|err| map_inventory_error(err, request_id))?;

    Ok(Json(
        items
            .into_iter()
            .map(AdminInventoryBalanceDto::from)
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/inventory/movements",
    tag = "inventory",
    responses(
        (status = 200, description = "Histórico imutável paginado de movimentações", body = MovementListResponse),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão", body = ProblemDetails)
    )
)]
pub async fn list_inventory_movements(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<MovementListQuery>,
) -> Result<Json<MovementListResponse>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff(&state, &session, request_id.clone()).await?;

    let movement_type = query
        .movement_type
        .as_deref()
        .map(MovementType::parse)
        .transpose()
        .map_err(|err| map_inventory_error(err, request_id.clone()))?;

    let page = state
        .service
        .list_movements(
            auth.user.role,
            &MovementListFilter {
                product_id: query.product_id,
                movement_type,
                page: query.page.unwrap_or(1).max(1),
                page_size: query.page_size.unwrap_or(25).clamp(1, 100),
            },
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id))?;

    Ok(Json(MovementListResponse {
        items: page
            .items
            .into_iter()
            .map(InventoryMovementDto::from)
            .collect(),
        total: page.total,
        page: page.page,
        page_size: page.page_size,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/inventory/movements",
    tag = "inventory",
    request_body = RegisterMovementRequest,
    responses(
        (status = 201, description = "Movimentação de estoque registrada e auditada", body = MovementOutcomeDto),
        (status = 400, description = "Movimento ou dados inválidos", body = ProblemDetails),
        (status = 409, description = "Violação de saldo ou modalidade (ex.: RESTOCK em UNIQUE)", body = ProblemDetails)
    )
)]
pub async fn register_inventory_movement(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(req): Json<RegisterMovementRequest>,
) -> Result<(StatusCode, Json<MovementOutcomeDto>), Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let cmd = match req.movement_type {
        MovementType::Restock => AdminMovementCommand::Restock {
            product_id: req.product_id,
            quantity: req.quantity,
            reason: req.reason,
        },
        MovementType::Loss => AdminMovementCommand::FreeLoss {
            product_id: req.product_id,
            quantity: req.quantity,
            reason: req.reason,
        },
        MovementType::Return => AdminMovementCommand::ReturnToStock {
            product_id: req.product_id,
            quantity: req.quantity,
            reason: req.reason,
            reference_id: req.reference_id,
        },
        MovementType::AdjustmentIn => AdminMovementCommand::AdjustmentIn {
            product_id: req.product_id,
            quantity: req.quantity,
            reason: req.reason,
        },
        MovementType::AdjustmentOut => AdminMovementCommand::AdjustmentOut {
            product_id: req.product_id,
            quantity: req.quantity,
            reason: req.reason,
        },
        MovementType::QuarantineOut => AdminMovementCommand::QuarantineOut {
            product_id: req.product_id,
            quantity: req.quantity,
            reason: req.reason,
        },
        MovementType::CommittedLoss => {
            let Some(pool) = req.committed_pool else {
                return Err(ProblemDetails::bad_request(
                    "VALIDATION_ERROR",
                    "committed_pool (RESERVED or SOLD) is required for COMMITTED_LOSS",
                )
                .with_request_id(request_id)
                .into_response());
            };
            AdminMovementCommand::CommittedLoss {
                product_id: req.product_id,
                quantity: req.quantity,
                pool,
                reservation_id: req.reservation_id,
                order_id: req.order_id,
                reason: req.reason,
            }
        }
        other => {
            return Err(ProblemDetails::bad_request(
                "UNSUPPORTED_ADMIN_MOVEMENT",
                format!(
                    "movement_type {} cannot be submitted through /admin/inventory/movements",
                    other.as_str()
                ),
            )
            .with_request_id(request_id)
            .into_response());
        }
    };

    let outcome = state
        .service
        .register_admin_movement(
            auth.user.id.into_inner(),
            auth.user.role,
            cmd,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id).into_response())?;

    Ok((StatusCode::CREATED, Json(MovementOutcomeDto::from(outcome))))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/inventory/transfers",
    tag = "inventory",
    request_body = TransferSkusRequest,
    responses(
        (status = 201, description = "Transferência atômica correlacionada entre SKUs concluída", body = TransferOutcomeDto),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 409, description = "Saldo insuficiente ou SKU incompatível", body = ProblemDetails)
    )
)]
pub async fn transfer_inventory_skus(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(req): Json<TransferSkusRequest>,
) -> Result<(StatusCode, Json<TransferOutcomeDto>), Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let outcome = state
        .service
        .transfer_between_skus(
            auth.user.id.into_inner(),
            auth.user.role,
            TransferBetweenSkusCommand {
                source_product_id: req.source_product_id,
                target_product_id: req.target_product_id,
                quantity: req.quantity,
                reason: req.reason,
            },
            request_id.clone(),
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id).into_response())?;

    Ok((StatusCode::CREATED, Json(TransferOutcomeDto::from(outcome))))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/inventory/incidents",
    tag = "inventory",
    responses(
        (status = 200, description = "Incidentes de quarentena e déficits comprometidos", body = [StockIncidentDto]),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão", body = ProblemDetails)
    )
)]
pub async fn list_stock_incidents(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<IncidentListQuery>,
) -> Result<Json<Vec<StockIncidentDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff(&state, &session, request_id.clone()).await?;

    let status = query
        .status
        .as_deref()
        .map(StockIncidentStatus::parse)
        .transpose()
        .map_err(|err| map_inventory_error(err, request_id.clone()))?;

    let items = state
        .service
        .list_incidents(auth.user.role, status, query.product_id)
        .await
        .map_err(|err| map_inventory_error(err, request_id))?;

    Ok(Json(
        items.into_iter().map(StockIncidentDto::from).collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/inventory/incidents/{id}/quarantine-resolve",
    tag = "inventory",
    params(("id" = Uuid, Path, description = "ID do incidente de quarentena")),
    request_body = ResolveQuarantineRequest,
    responses(
        (status = 200, description = "Quarentena atualizada ou resolvida", body = IncidentResolutionResponse),
        (status = 400, description = "Quantidade inválida", body = ProblemDetails),
        (status = 409, description = "Incidente já encerrado ou incompatível", body = ProblemDetails)
    )
)]
pub async fn resolve_quarantine_incident(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(incident_id): Path<Uuid>,
    Json(req): Json<ResolveQuarantineRequest>,
) -> Result<Json<IncidentResolutionResponse>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let (incident, movement) = state
        .service
        .resolve_quarantine(
            auth.user.id.into_inner(),
            auth.user.role,
            ResolveQuarantineCommand {
                incident_id,
                quantity: req.quantity,
                action: req.action,
                note: req.note,
            },
            request_id.clone(),
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id).into_response())?;

    Ok(Json(IncidentResolutionResponse {
        incident: StockIncidentDto::from(incident),
        movement: MovementOutcomeDto::from(movement),
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/inventory/incidents/{id}/reallocate",
    tag = "inventory",
    params(("id" = Uuid, Path, description = "ID do incidente de déficit comprometido")),
    request_body = ReallocateDeficitRequest,
    responses(
        (status = 200, description = "Déficit STANDARD realocado com saldo disponível", body = IncidentResolutionResponse),
        (status = 409, description = "Proibido em UNIQUE ou saldo disponível insuficiente", body = ProblemDetails)
    )
)]
pub async fn reallocate_deficit_incident(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(incident_id): Path<Uuid>,
    Json(req): Json<ReallocateDeficitRequest>,
) -> Result<Json<IncidentResolutionResponse>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let (incident, movement) = state
        .service
        .reallocate_standard_deficit(
            auth.user.id.into_inner(),
            auth.user.role,
            incident_id,
            req.quantity,
            &req.note,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id).into_response())?;

    Ok(Json(IncidentResolutionResponse {
        incident: StockIncidentDto::from(incident),
        movement: MovementOutcomeDto::from(movement),
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/inventory/settings",
    tag = "inventory",
    responses(
        (status = 200, description = "Configuração comercial atual de prazo de reserva", body = InventorySettingsDto),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão", body = ProblemDetails)
    )
)]
pub async fn get_inventory_settings(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Json<InventorySettingsDto>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff(&state, &session, request_id.clone()).await?;

    let settings = state
        .service
        .get_settings(auth.user.role)
        .await
        .map_err(|err| map_inventory_error(err, request_id))?;

    Ok(Json(InventorySettingsDto::from(settings)))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/inventory/settings",
    tag = "inventory",
    request_body = UpdateInventorySettingsRequest,
    responses(
        (status = 200, description = "Prazo de reserva atualizado (ADMIN-only)", body = InventorySettingsDto),
        (status = 400, description = "Prazo fora da faixa permitida (5-120 min)", body = ProblemDetails),
        (status = 403, description = "Somente ADMIN pode alterar configurações comerciais", body = ProblemDetails)
    )
)]
pub async fn update_inventory_settings(
    State(state): State<InventoryHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(req): Json<UpdateInventorySettingsRequest>,
) -> Result<Json<InventorySettingsDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let settings = state
        .service
        .update_settings(
            auth.user.id.into_inner(),
            auth.user.role,
            req.reservation_ttl_minutes,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_inventory_error(err, request_id).into_response())?;

    Ok(Json(InventorySettingsDto::from(settings)))
}

async fn require_staff(
    state: &InventoryHttpState,
    session: &Session,
    request_id: Option<String>,
) -> Result<AuthenticatedSession, ApiError> {
    let auth = validate_and_touch_session(
        session,
        &state.identity_repo,
        state.session_policy,
        Utc::now(),
    )
    .await
    .map_err(|_| {
        ProblemDetails::unauthorized("Authentication required.").with_request_id(request_id.clone())
    })?;

    if !auth.user.role.is_staff() {
        return Err(ProblemDetails::forbidden("Insufficient permissions.")
            .with_request_id(request_id)
            .into());
    }

    Ok(auth)
}

async fn require_staff_mutation(
    state: &InventoryHttpState,
    headers: &HeaderMap,
    session: &Session,
    request_id: Option<String>,
) -> Result<AuthenticatedSession, Response> {
    let auth = require_staff(state, session, request_id.clone())
        .await
        .map_err(IntoResponse::into_response)?;

    verify_csrf(headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let rate_key = format!("user:{}", auth.user.id.into_inner());
    if let Err(retry_after) = state.mutation_limiter.check(&rate_key) {
        let mut resp = ProblemDetails::too_many_requests("Rate limit exceeded.")
            .with_request_id(request_id)
            .into_response();
        if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, val);
        }
        return Err(resp);
    }

    Ok(auth)
}

fn map_inventory_error(err: InventoryError, request_id: Option<String>) -> ApiError {
    let problem = match err {
        InventoryError::InvalidInput(msg) => ProblemDetails::bad_request("VALIDATION_ERROR", msg),
        InventoryError::KitHasNoOwnStock => ProblemDetails::bad_request(
            "KIT_HAS_NO_OWN_STOCK",
            "Kits derive availability from component stock and do not hold own inventory.",
        ),
        InventoryError::NotFound(msg) => ProblemDetails::not_found(msg),
        InventoryError::Conflict(msg) => ProblemDetails::conflict("CONFLICT", msg),
        InventoryError::LatePaymentAfterRelease(msg) => {
            ProblemDetails::conflict("LATE_PAYMENT_AFTER_RELEASE", msg)
        }
        InventoryError::Forbidden(msg) => ProblemDetails::forbidden(msg),
        InventoryError::Internal(internal) => {
            tracing::error!(error = %internal, "internal inventory failure");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id).into()
}

impl From<AdminInventoryBalanceItem> for AdminInventoryBalanceDto {
    fn from(b: AdminInventoryBalanceItem) -> Self {
        Self {
            product_id: b.product_id,
            sku: b.sku,
            commercial_name: b.commercial_name,
            modality: b.modality,
            status: b.status,
            has_initial_entry: b.has_initial_entry,
            balances: b.balances,
            available_qty: b.available_qty,
            open_incidents_count: b.open_incidents_count,
        }
    }
}

impl From<MovementOutcome> for MovementOutcomeDto {
    fn from(m: MovementOutcome) -> Self {
        Self {
            product_id: m.product_id,
            movement_id: m.movement_id,
            movement_type: m.movement_type,
            quantity: m.quantity,
            available_qty: m.balances.available(),
            balances: m.balances,
            incident_id: m.incident_id,
        }
    }
}

impl From<InventoryMovementRecord> for InventoryMovementDto {
    fn from(m: InventoryMovementRecord) -> Self {
        Self {
            id: m.id,
            product_id: m.product_id,
            product_sku: m.product_sku,
            product_name: m.product_name,
            movement_type: m.movement_type,
            quantity: m.quantity,
            balances_before: m.balances_before,
            balances_after: m.balances_after,
            actor_type: m.actor_type,
            actor_id: m.actor_id,
            reason: m.reason,
            reference_id: m.reference_id,
            correlation_id: m.correlation_id,
            created_at: m.created_at,
        }
    }
}

impl From<TransferOutcome> for TransferOutcomeDto {
    fn from(t: TransferOutcome) -> Self {
        Self {
            correlation_id: t.correlation_id,
            source_movement_id: t.source_movement_id,
            target_movement_id: t.target_movement_id,
            source_product_id: t.source_product_id,
            target_product_id: t.target_product_id,
            quantity: t.quantity,
            source_balances: t.source_balances,
            target_balances: t.target_balances,
        }
    }
}

impl From<StockIncidentRecord> for StockIncidentDto {
    fn from(i: StockIncidentRecord) -> Self {
        Self {
            id: i.id,
            product_id: i.product_id,
            product_sku: i.product_sku,
            product_name: i.product_name,
            product_modality: i.product_modality,
            incident_type: i.incident_type,
            status: i.status,
            quantity: i.quantity,
            remaining_qty: i.remaining_qty,
            blocking: i.blocking,
            reservation_id: i.reservation_id,
            order_id: i.order_id,
            reason: i.reason,
            resolution_note: i.resolution_note,
            actor_id: i.actor_id,
            resolved_by: i.resolved_by,
            created_at: i.created_at,
            updated_at: i.updated_at,
            resolved_at: i.resolved_at,
        }
    }
}

impl From<InventorySettings> for InventorySettingsDto {
    fn from(s: InventorySettings) -> Self {
        Self {
            reservation_ttl_minutes: s.reservation_ttl_minutes,
            updated_by: s.updated_by,
            updated_at: s.updated_at,
        }
    }
}
