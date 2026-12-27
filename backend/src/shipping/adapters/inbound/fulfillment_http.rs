use std::str::FromStr;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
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
    domain::Role,
};
use crate::orders::domain::OrderStatus;
use crate::shared::problem::{ProblemDetails, extract_request_id};
use crate::shipping::{
    adapters::outbound::pg_shipment_repository::{
        AdminOrderListItem, PrepareShipmentInput, ShipmentRecord,
    },
    application::shipment_service::ShipmentService,
    domain::{
        ShippingError,
        shipment::{
            ComplianceDocumentRecord, ComplianceDocumentType, ShipmentIncidentRecord,
            ShipmentIncidentType,
        },
    },
};

#[derive(Clone)]
pub struct FulfillmentHttpState {
    pub identity_repo: PgIdentityRepository,
    pub shipment_service: ShipmentService,
    pub session_policy: SessionPolicy,
    pub allowed_origins: Vec<String>,
}

impl FulfillmentHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        shipment_service: ShipmentService,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            shipment_service,
            session_policy: SessionPolicy::default(),
            allowed_origins,
        }
    }
}

pub fn fulfillment_admin_routes(state: FulfillmentHttpState) -> Router {
    Router::new()
        .route("/admin/orders", get(list_admin_orders))
        .route(
            "/admin/orders/{order_id}/shipments",
            get(get_order_fulfillment_detail),
        )
        .route(
            "/admin/orders/{order_id}/compliance-documents",
            post(record_compliance_document),
        )
        .route(
            "/admin/orders/{order_id}/shipments/prepare",
            post(prepare_order_shipment),
        )
        .route(
            "/admin/shipments/{shipment_id}/approve-cost-divergence",
            post(approve_cost_divergence),
        )
        .route(
            "/admin/shipments/{shipment_id}/label",
            post(purchase_or_reprint_label),
        )
        .route(
            "/admin/shipments/{shipment_id}/dispatch",
            post(dispatch_shipment),
        )
        .route(
            "/admin/shipments/{shipment_id}/deliver",
            post(deliver_shipment),
        )
        .route(
            "/admin/shipments/{shipment_id}/cancel",
            post(cancel_shipment),
        )
        .route(
            "/admin/shipments/{shipment_id}/sync-tracking",
            post(sync_shipment_tracking),
        )
        .route(
            "/admin/shipments/{shipment_id}/incidents",
            post(open_shipment_incident),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListAdminOrdersQuery {
    pub status: Option<OrderStatus>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminOrderListResponseDto {
    pub items: Vec<AdminOrderListItem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderFulfillmentDetailDto {
    pub order_id: Uuid,
    pub shipments: Vec<ShipmentRecord>,
    pub compliance_documents: Vec<ComplianceDocumentRecord>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RecordComplianceDocumentRequest {
    pub document_type: ComplianceDocumentType,
    pub reference_code: String,
    pub external_uri: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PrepareShipmentRequest {
    pub measured_weight_grams: i32,
    pub measured_length_cm: String,
    pub measured_width_cm: String,
    pub measured_height_cm: String,
    pub bare_root_inspected: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ApproveCostDivergenceRequest {
    pub note: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DispatchShipmentRequest {
    pub tracking_code: Option<String>,
    pub handoff_evidence: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeliverShipmentRequest {
    pub delivery_evidence: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelShipmentRequest {
    pub reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OpenShipmentIncidentRequest {
    pub incident_type: ShipmentIncidentType,
    pub blocking: bool,
    pub summary: String,
    pub evidence_note: Option<String>,
}

async fn require_staff(
    state: &FulfillmentHttpState,
    session: &Session,
    headers: &HeaderMap,
    require_csrf: bool,
    request_id: &Option<String>,
) -> Result<(Uuid, Role), Response> {
    let auth = validate_and_touch_session(
        session,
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

    if !matches!(auth.user.role, Role::Admin | Role::Manager) {
        return Err(
            ProblemDetails::forbidden("Staff privileges (MANAGER or ADMIN) required.")
                .with_request_id(request_id.clone())
                .into_response(),
        );
    }

    if require_csrf {
        verify_csrf(headers, &auth.csrf_token, &state.allowed_origins)
            .map_err(IntoResponse::into_response)?;
    }

    Ok((auth.user.id.into_inner(), auth.user.role))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/orders",
    tag = "fulfillment",
    params(ListAdminOrdersQuery),
    responses(
        (status = 200, description = "Lista operacional de pedidos (MANAGER/ADMIN)", body = AdminOrderListResponseDto),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Permissão insuficiente", body = ProblemDetails)
    )
)]
pub async fn list_admin_orders(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<ListAdminOrdersQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_staff(&state, &session, &headers, false, &request_id).await?;

    let items = state
        .shipment_service
        .list_admin_orders(
            query.status,
            query.limit.unwrap_or(50),
            query.offset.unwrap_or(0),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        AdminOrderListResponseDto { items },
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/orders/{order_id}/shipments",
    tag = "fulfillment",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    responses(
        (status = 200, description = "Expedições e documentos obrigatórios do pedido", body = OrderFulfillmentDetailDto)
    )
)]
pub async fn get_order_fulfillment_detail(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_staff(&state, &session, &headers, false, &request_id).await?;

    let shipments = state
        .shipment_service
        .list_order_shipments(order_id)
        .await
        .map_err(|err| map_shipping_error(err, request_id.clone()).into_response())?;
    let compliance_documents = state
        .shipment_service
        .list_order_compliance_documents(order_id)
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(
        StatusCode::OK,
        OrderFulfillmentDetailDto {
            order_id,
            shipments,
            compliance_documents,
        },
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/orders/{order_id}/compliance-documents",
    tag = "fulfillment",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    request_body = RecordComplianceDocumentRequest,
    responses(
        (status = 201, description = "Documento fiscal/vegetal registrado (LOG-10)", body = ComplianceDocumentRecord)
    )
)]
pub async fn record_compliance_document(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(req): Json<RecordComplianceDocumentRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let doc = state
        .shipment_service
        .record_compliance_document(
            order_id,
            req.document_type,
            &req.reference_code,
            req.external_uri.as_deref(),
            req.notes.as_deref().unwrap_or(""),
            actor_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, doc))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/orders/{order_id}/shipments/prepare",
    tag = "fulfillment",
    params(("order_id" = Uuid, Path, description = "ID do pedido pago")),
    request_body = PrepareShipmentRequest,
    responses(
        (status = 200, description = "Expedição em preparação raiz nua criada/atualizada", body = ShipmentRecord)
    )
)]
pub async fn prepare_order_shipment(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(order_id): Path<Uuid>,
    Json(req): Json<PrepareShipmentRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let parse_dim = |raw: &str, name: &str| -> Result<Decimal, Response> {
        Decimal::from_str(raw.trim()).map_err(|_| {
            ProblemDetails::bad_request("INVALID_DIMENSION", format!("Dimensao invalida: {name}"))
                .with_request_id(request_id.clone())
                .into_response()
        })
    };

    let length_cm = parse_dim(&req.measured_length_cm, "measured_length_cm")?;
    let width_cm = parse_dim(&req.measured_width_cm, "measured_width_cm")?;
    let height_cm = parse_dim(&req.measured_height_cm, "measured_height_cm")?;

    let shipment = state
        .shipment_service
        .start_preparation(PrepareShipmentInput {
            order_id,
            actor_id,
            measured_weight_grams: req.measured_weight_grams,
            measured_length_cm: length_cm,
            measured_width_cm: width_cm,
            measured_height_cm: height_cm,
            bare_root_inspected: req.bare_root_inspected,
            request_id: request_id.clone(),
            now: Utc::now(),
        })
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/approve-cost-divergence",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    request_body = ApproveCostDivergenceRequest,
    responses(
        (status = 200, description = "Divergência material de custo de frete absorvida com auditoria (LOG-04)", body = ShipmentRecord)
    )
)]
pub async fn approve_cost_divergence(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
    Json(req): Json<ApproveCostDivergenceRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let shipment = state
        .shipment_service
        .approve_cost_divergence(
            shipment_id,
            actor_id,
            &req.note,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/label",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    responses(
        (status = 200, description = "Etiqueta contratada, conciliada ou reimpressa sem compra duplicada (LOG-04)", body = ShipmentRecord)
    )
)]
pub async fn purchase_or_reprint_label(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let shipment = state
        .shipment_service
        .purchase_or_reprint_label(shipment_id, actor_id, request_id.clone(), Utc::now())
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/dispatch",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    request_body = DispatchShipmentRequest,
    responses(
        (status = 200, description = "Despacho físico confirmado com baixa única SHIPMENT (LOG-04)", body = ShipmentRecord)
    )
)]
pub async fn dispatch_shipment(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
    Json(req): Json<DispatchShipmentRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let shipment = state
        .shipment_service
        .confirm_physical_handoff(
            shipment_id,
            req.tracking_code.as_deref(),
            &req.handoff_evidence,
            actor_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/deliver",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    request_body = DeliverShipmentRequest,
    responses(
        (status = 200, description = "Entrega confirmada mediante evidência (LOG-05)", body = ShipmentRecord)
    )
)]
pub async fn deliver_shipment(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
    Json(req): Json<DeliverShipmentRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let shipment = state
        .shipment_service
        .confirm_delivery(
            shipment_id,
            &req.delivery_evidence,
            actor_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/cancel",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    request_body = CancelShipmentRequest,
    responses(
        (status = 200, description = "Expedição/etiqueta cancelada antes da postagem (LOG-05)", body = ShipmentRecord)
    )
)]
pub async fn cancel_shipment(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
    Json(req): Json<CancelShipmentRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let shipment = state
        .shipment_service
        .cancel_shipment(
            shipment_id,
            &req.reason,
            actor_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/sync-tracking",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    responses(
        (status = 200, description = "Eventos de rastreamento sincronizados do Melhor Envio (LOG-05)", body = ShipmentRecord)
    )
)]
pub async fn sync_shipment_tracking(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _ = require_staff(&state, &session, &headers, true, &request_id).await?;

    let shipment = state
        .shipment_service
        .sync_shipment_tracking(shipment_id, Utc::now())
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::OK, shipment))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/shipments/{shipment_id}/incidents",
    tag = "fulfillment",
    params(("shipment_id" = Uuid, Path, description = "ID da expedição")),
    request_body = OpenShipmentIncidentRequest,
    responses(
        (status = 201, description = "Ocorrência logística registrada (LOG-05)", body = ShipmentIncidentRecord)
    )
)]
pub async fn open_shipment_incident(
    State(state): State<FulfillmentHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(shipment_id): Path<Uuid>,
    Json(req): Json<OpenShipmentIncidentRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let (actor_id, _) = require_staff(&state, &session, &headers, true, &request_id).await?;

    let incident = state
        .shipment_service
        .record_shipment_incident(
            shipment_id,
            req.incident_type,
            req.blocking,
            &req.summary,
            req.evidence_note.as_deref(),
            actor_id,
            request_id.clone(),
            Utc::now(),
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(StatusCode::CREATED, incident))
}

fn no_store_json<T: Serialize>(status: StatusCode, body: T) -> Response {
    let mut resp = (status, Json(body)).into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

fn map_shipping_error(err: ShippingError, request_id: Option<String>) -> ProblemDetails {
    let problem = match err {
        ShippingError::InvalidInput(msg) => {
            ProblemDetails::bad_request("INVALID_SHIPMENT_INPUT", msg)
        }
        ShippingError::NotFound(msg) => ProblemDetails::not_found(msg),
        ShippingError::Conflict(msg) => ProblemDetails::conflict("SHIPMENT_CONFLICT", msg),
        ShippingError::Unprocessable(msg) => ProblemDetails::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "SHIPMENT_UNPROCESSABLE",
            "Unprocessable Entity",
            msg,
        ),
        ShippingError::ProviderUnavailable(msg) => ProblemDetails::service_unavailable(msg),
        ShippingError::Internal(msg) => {
            tracing::error!(error = %msg, "internal shipment error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}
