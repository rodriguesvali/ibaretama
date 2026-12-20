use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::identity::adapters::{
    inbound::{
        csrf::verify_csrf,
        session::{SessionPolicy, validate_and_touch_session},
    },
    outbound::pg_repository::PgIdentityRepository,
};
use crate::inventory::{
    adapters::outbound::pg_repository::PgInventoryRepository,
    application::InventoryService,
    domain::{InventoryError, StockBalance},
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
    let auth = validate_and_touch_session(
        &session,
        &state.identity_repo,
        state.session_policy,
        Utc::now(),
    )
    .await
    .map_err(|_| {
        ProblemDetails::unauthorized("Authentication required.")
            .with_request_id(request_id.clone())
            .into_response()
    })?;

    if !auth.user.role.is_staff() {
        return Err(ProblemDetails::forbidden("Insufficient permissions.")
            .with_request_id(request_id)
            .into_response());
    }

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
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

fn map_inventory_error(err: InventoryError, request_id: Option<String>) -> ApiError {
    let problem = match err {
        InventoryError::InvalidInput(msg) => ProblemDetails::bad_request("VALIDATION_ERROR", msg),
        InventoryError::KitHasNoOwnStock => ProblemDetails::bad_request(
            "KIT_HAS_NO_OWN_STOCK",
            "Kits derive availability from component stock and do not hold own inventory.",
        ),
        InventoryError::NotFound(msg) => ProblemDetails::not_found(msg),
        InventoryError::Conflict(msg) => ProblemDetails::conflict("CONFLICT", msg),
        InventoryError::Forbidden(msg) => ProblemDetails::forbidden(msg),
        InventoryError::Internal(internal) => {
            tracing::error!(error = %internal, "internal inventory failure");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id).into()
}
