use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Serialize;
use sqlx::{PgPool, Row};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::identity::{
    adapters::{
        inbound::session::{SessionPolicy, validate_and_touch_session},
        outbound::pg_repository::PgIdentityRepository,
    },
    domain::{IdentityError, Role},
};
use crate::shared::problem::{ProblemDetails, extract_request_id};

#[derive(Clone)]
pub struct OperationsHttpState {
    pub db: PgPool,
    pub identity_repo: PgIdentityRepository,
    pub session_policy: SessionPolicy,
}

impl OperationsHttpState {
    pub fn new(db: PgPool, identity_repo: PgIdentityRepository) -> Self {
        Self {
            db,
            identity_repo,
            session_policy: SessionPolicy::default(),
        }
    }
}

pub fn operations_routes(state: OperationsHttpState) -> Router {
    Router::new()
        .route(
            "/admin/operations/consistency-check",
            get(run_daily_consistency_check),
        )
        .route("/me/privacy/export", get(export_my_personal_data))
        .with_state(state)
}

/// DAT-04: Read-only daily consistency verification across Inventory, Orders, Payments, Shipments, and Outbox.
/// Never performs silent repairs; flags anomalies explicitly for audited operational intervention.
#[derive(Debug, Serialize, ToSchema)]
pub struct DailyConsistencyReportDto {
    pub checked_at: DateTime<Utc>,
    pub healthy: bool,
    pub invalid_inventory_balance_count: i64,
    pub paid_orders_without_applied_payment_count: i64,
    pub shipped_orders_without_shipment_movement_count: i64,
    pub stale_uncertain_reservations_over_60m_count: i64,
    pub failed_final_email_outbox_count: i64,
    pub open_blocking_order_incidents_count: i64,
    pub open_stock_deficit_incidents_count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacyProfileExportDto {
    pub full_name: String,
    pub contact_email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacyAddressExportDto {
    pub id: Uuid,
    pub recipient_name: String,
    pub postal_code: String,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: String,
    pub is_default: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacyOrderExportDto {
    pub id: Uuid,
    pub public_number: String,
    pub status: String,
    pub total_amount: String,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacyTicketExportDto {
    pub public_protocol: String,
    pub category: String,
    pub subject: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

/// DAT-06: LGPD data-subject self-export (strictly minimized to the authenticated owner's own records;
/// never includes secrets, session tokens, internal costs, or third-party data).
#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacyDataExportDto {
    pub exported_at: DateTime<Utc>,
    pub user_id: Uuid,
    pub role: String,
    pub profile: Option<PrivacyProfileExportDto>,
    pub addresses: Vec<PrivacyAddressExportDto>,
    pub orders: Vec<PrivacyOrderExportDto>,
    pub support_tickets: Vec<PrivacyTicketExportDto>,
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/operations/consistency-check",
    tag = "operations",
    responses(
        (status = 200, description = "Relatório de consistência diária entre saldos, reservas, pedidos, pagamentos e expedições (DAT-04, exclusivo ADMIN)", body = DailyConsistencyReportDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "Acesso restrito exclusivamente a ADMIN", body = ProblemDetails)
    )
)]
pub async fn run_daily_consistency_check(
    State(state): State<OperationsHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    if auth.user.role != Role::Admin {
        return Err(ProblemDetails::forbidden(
            "Verificacao de consistencia operacional restrita exclusivamente a ADMIN (DAT-04 / ADR-006).",
        )
        .with_request_id(request_id)
        .into_response());
    }

    let invalid_inv: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM inventories
         WHERE physical_qty < 0
            OR reserved_qty < 0
            OR sold_qty < 0
            OR reserved_deficit_qty < 0
            OR sold_deficit_qty < 0
            OR physical_qty < (reserved_qty + sold_qty)",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let paid_without_effect: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM orders o
         WHERE o.status IN ('PAID', 'PREPARING', 'SHIPPED', 'DELIVERED')
           AND NOT EXISTS (
               SELECT 1 FROM payment_effects pe
               WHERE pe.order_id = o.id AND pe.effect_type = 'APPLIED_TO_ORDER'
           )",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let shipped_without_movement: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM shipments s
         WHERE s.status IN ('SHIPPED', 'DELIVERED')
           AND NOT EXISTS (
               SELECT 1 FROM inventory_movements im
               WHERE im.correlation_id = s.order_id AND im.movement_type = 'SHIPMENT'
           )",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let stale_reservations: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM stock_reservations
         WHERE status IN ('ACTIVE', 'RECONCILING')
           AND expires_at < NOW() - INTERVAL '60 minutes'",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let failed_outbox: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM email_outbox
         WHERE status = 'FAILED_FINAL'",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let blocking_order_incidents: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM order_incidents
         WHERE status = 'OPEN' AND blocking = TRUE",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let open_deficits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM stock_incidents
         WHERE status = 'OPEN'
           AND incident_type IN ('COMMITTED_RESERVED_DEFICIT', 'COMMITTED_SOLD_DEFICIT')",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let healthy = invalid_inv == 0 && paid_without_effect == 0 && shipped_without_movement == 0;

    Ok(no_store_json(DailyConsistencyReportDto {
        checked_at: now,
        healthy,
        invalid_inventory_balance_count: invalid_inv,
        paid_orders_without_applied_payment_count: paid_without_effect,
        shipped_orders_without_shipment_movement_count: shipped_without_movement,
        stale_uncertain_reservations_over_60m_count: stale_reservations,
        failed_final_email_outbox_count: failed_outbox,
        open_blocking_order_incidents_count: blocking_order_incidents,
        open_stock_deficit_incidents_count: open_deficits,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/me/privacy/export",
    tag = "me",
    responses(
        (status = 200, description = "Exportação minimizada dos dados pessoais do titular autenticado (LGPD / DAT-06)", body = PrivacyDataExportDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails)
    )
)]
pub async fn export_my_personal_data(
    State(state): State<OperationsHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;
    let user_id = auth.user.id.into_inner();

    let profile_row = sqlx::query(
        "SELECT id, full_name, contact_email, phone
         FROM customer_profiles
         WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let mut addresses = Vec::new();
    let profile = if let Some(pr) = profile_row {
        let profile_id: Uuid = pr.get("id");
        let addr_rows = sqlx::query(
            "SELECT id, recipient_name, postal_code, street, number, complement,
                    neighborhood, city, state, is_default
             FROM addresses
             WHERE customer_profile_id = $1
             ORDER BY is_default DESC, created_at ASC",
        )
        .bind(profile_id)
        .fetch_all(&state.db)
        .await
        .map_err(|e| db_problem(e, request_id.clone()))?;

        addresses = addr_rows
            .into_iter()
            .map(|r| PrivacyAddressExportDto {
                id: r.get("id"),
                recipient_name: r.get("recipient_name"),
                postal_code: r.get("postal_code"),
                street: r.get("street"),
                number: r.get("number"),
                complement: r.get("complement"),
                neighborhood: r.get("neighborhood"),
                city: r.get("city"),
                state: r.get("state"),
                is_default: r.get("is_default"),
            })
            .collect();

        Some(PrivacyProfileExportDto {
            full_name: pr.get("full_name"),
            contact_email: pr.get("contact_email"),
            phone: pr.get("phone"),
        })
    } else {
        None
    };

    let order_rows = sqlx::query(
        "SELECT id, public_number, status::text AS status, total_amount, created_at, paid_at
         FROM orders
         WHERE customer_id = $1
         ORDER BY created_at DESC",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let orders = order_rows
        .into_iter()
        .map(|r| PrivacyOrderExportDto {
            id: r.get("id"),
            public_number: r.get("public_number"),
            status: r.get("status"),
            total_amount: format!("{:.2}", r.get::<Decimal, _>("total_amount")),
            created_at: r.get("created_at"),
            paid_at: r.get("paid_at"),
        })
        .collect();

    let ticket_rows = sqlx::query(
        "SELECT public_protocol, category, subject, status::text AS status, created_at
         FROM support_tickets
         WHERE customer_id = $1
         ORDER BY created_at DESC",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| db_problem(e, request_id.clone()))?;

    let support_tickets = ticket_rows
        .into_iter()
        .map(|r| PrivacyTicketExportDto {
            public_protocol: r.get("public_protocol"),
            category: r.get("category"),
            subject: r.get("subject"),
            status: r.get("status"),
            created_at: r.get("created_at"),
        })
        .collect();

    Ok(no_store_json(PrivacyDataExportDto {
        exported_at: now,
        user_id,
        role: auth.user.role.as_str().to_string(),
        profile,
        addresses,
        orders,
        support_tickets,
    }))
}

fn no_store_json<T: Serialize>(body: T) -> Response {
    let mut resp = (StatusCode::OK, Json(body)).into_response();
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

fn db_problem(err: sqlx::Error, request_id: Option<String>) -> Response {
    tracing::error!(error = %err, "database error in operations endpoint");
    ProblemDetails::internal_server_error()
        .with_request_id(request_id)
        .into_response()
}
