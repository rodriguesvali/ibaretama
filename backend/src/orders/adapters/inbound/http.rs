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
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::checkout::{
    adapters::outbound::pg_cart_repository::PgCartRepository, application::CartService,
};
use crate::identity::{
    adapters::{
        inbound::{
            csrf::verify_csrf,
            session::{SessionPolicy, validate_and_touch_session},
        },
        outbound::pg_repository::PgIdentityRepository,
    },
    domain::IdentityError,
};
use crate::orders::{
    adapters::outbound::pg_order_repository::PgOrderRepository,
    application::OrderService,
    domain::{
        OrderAddressSnapshot, OrderDetail, OrderError, OrderEventRecord, OrderIncidentRecord,
        OrderItemSnapshot, OrderKitComponentSnapshot, OrderPaymentSummary, OrderReservationSummary,
        OrderShipmentSummary, OrderShippingSnapshot, OrderStatus, OrderSummary, RecoverCartOutcome,
        RecoveredCartItemSkip,
    },
};
use crate::shared::problem::{ProblemDetails, extract_request_id};

#[derive(Clone)]
pub struct OrdersHttpState {
    pub identity_repo: PgIdentityRepository,
    pub order_service: OrderService<PgOrderRepository>,
    pub cart_service: CartService<PgCartRepository>,
    pub session_policy: SessionPolicy,
    pub allowed_origins: Vec<String>,
}

impl OrdersHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        order_repo: PgOrderRepository,
        cart_repo: PgCartRepository,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            order_service: OrderService::new(order_repo),
            cart_service: CartService::new(cart_repo),
            session_policy: SessionPolicy::default(),
            allowed_origins,
        }
    }
}

pub fn orders_routes(state: OrdersHttpState) -> Router {
    Router::new()
        .route("/me/orders", get(list_my_orders))
        .route("/me/orders/{order_id}", get(get_my_order))
        .route(
            "/me/orders/{order_id}/recover-cart",
            post(recover_order_cart),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListMyOrdersQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderSummaryDto {
    pub id: Uuid,
    pub public_number: String,
    pub status: OrderStatus,
    pub currency: String,
    pub items_subtotal: String,
    pub shipping_amount: String,
    pub total_amount: String,
    pub item_count: i64,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
}

impl From<OrderSummary> for OrderSummaryDto {
    fn from(s: OrderSummary) -> Self {
        Self {
            id: s.id,
            public_number: s.public_number,
            status: s.status,
            currency: s.currency,
            items_subtotal: format!("{:.2}", s.items_subtotal),
            shipping_amount: format!("{:.2}", s.shipping_amount),
            total_amount: format!("{:.2}", s.total_amount),
            item_count: s.item_count,
            created_at: s.created_at,
            paid_at: s.paid_at,
            cancelled_at: s.cancelled_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderKitComponentDto {
    pub component_product_id: Uuid,
    pub component_sku: String,
    pub component_name: String,
    pub component_modality: String,
    pub quantity_per_kit: i32,
    pub total_quantity: i32,
}

impl From<OrderKitComponentSnapshot> for OrderKitComponentDto {
    fn from(c: OrderKitComponentSnapshot) -> Self {
        Self {
            component_product_id: c.component_product_id,
            component_sku: c.component_sku,
            component_name: c.component_name,
            component_modality: c.component_modality,
            quantity_per_kit: c.quantity_per_kit,
            total_quantity: c.total_quantity,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderItemDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub sku: String,
    pub product_name: String,
    pub modality: String,
    pub quantity: i32,
    pub unit_price: String,
    pub subtotal: String,
    pub promo_applied: bool,
    pub primary_image_url: Option<String>,
    pub origin_stand_id: Option<Uuid>,
    pub kit_composition_hash: Option<String>,
    pub kit_components: Vec<OrderKitComponentDto>,
}

impl From<OrderItemSnapshot> for OrderItemDto {
    fn from(item: OrderItemSnapshot) -> Self {
        let primary_image_url = item
            .primary_image_storage_key
            .map(|k| format!("/media/images/{k}/300.webp"));
        Self {
            id: item.id,
            product_id: item.product_id,
            sku: item.sku,
            product_name: item.product_name,
            modality: item.modality,
            quantity: item.quantity,
            unit_price: format!("{:.2}", item.unit_price),
            subtotal: format!("{:.2}", item.subtotal),
            promo_applied: item.promo_applied,
            primary_image_url,
            origin_stand_id: item.origin_stand_id,
            kit_composition_hash: item.kit_composition_hash,
            kit_components: item
                .kit_components
                .into_iter()
                .map(OrderKitComponentDto::from)
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderEventDto {
    pub id: Uuid,
    pub event_type: String,
    pub from_status: Option<OrderStatus>,
    pub to_status: Option<OrderStatus>,
    pub actor_type: String,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

impl From<OrderEventRecord> for OrderEventDto {
    fn from(e: OrderEventRecord) -> Self {
        Self {
            id: e.id,
            event_type: e.event_type,
            from_status: e.from_status,
            to_status: e.to_status,
            actor_type: e.actor_type,
            note: e.note,
            created_at: e.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderIncidentDto {
    pub id: Uuid,
    pub incident_type: String,
    pub status: String,
    pub blocking: bool,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

impl From<OrderIncidentRecord> for OrderIncidentDto {
    fn from(i: OrderIncidentRecord) -> Self {
        Self {
            id: i.id,
            incident_type: i.incident_type,
            status: i.status,
            blocking: i.blocking,
            summary: i.summary,
            created_at: i.created_at,
            resolved_at: i.resolved_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderReservationDto {
    pub id: Uuid,
    pub status: String,
    pub expires_at: DateTime<Utc>,
}

impl From<OrderReservationSummary> for OrderReservationDto {
    fn from(r: OrderReservationSummary) -> Self {
        Self {
            id: r.id,
            status: r.status,
            expires_at: r.expires_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderPaymentDto {
    pub intent_status: String,
    pub provider_code: String,
    pub provider_mode: String,
    pub active_attempt_status: Option<String>,
    pub checkout_url: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub can_retry_payment: bool,
}

impl From<OrderPaymentSummary> for OrderPaymentDto {
    fn from(p: OrderPaymentSummary) -> Self {
        Self {
            intent_status: p.intent_status,
            provider_code: p.provider_code,
            provider_mode: p.provider_mode,
            active_attempt_status: p.active_attempt_status,
            checkout_url: p.checkout_url,
            expires_at: p.expires_at,
            can_retry_payment: p.can_retry_payment,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderDetailDto {
    pub id: Uuid,
    pub public_number: String,
    pub status: OrderStatus,
    pub version: i64,
    pub currency: String,
    pub items_subtotal: String,
    pub shipping_amount: String,
    pub total_amount: String,
    pub address_snapshot: OrderAddressSnapshot,
    pub shipping_snapshot: OrderShippingSnapshot,
    pub terms_version: String,
    pub accepted_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub cancellation_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub items: Vec<OrderItemDto>,
    pub events: Vec<OrderEventDto>,
    pub incidents: Vec<OrderIncidentDto>,
    pub reservation: Option<OrderReservationDto>,
    pub payment: Option<OrderPaymentDto>,
    pub shipment: Option<OrderShipmentSummary>,
}

impl From<OrderDetail> for OrderDetailDto {
    fn from(d: OrderDetail) -> Self {
        Self {
            id: d.id,
            public_number: d.public_number,
            status: d.status,
            version: d.version,
            currency: d.currency,
            items_subtotal: format!("{:.2}", d.items_subtotal),
            shipping_amount: format!("{:.2}", d.shipping_amount),
            total_amount: format!("{:.2}", d.total_amount),
            address_snapshot: d.address_snapshot,
            shipping_snapshot: d.shipping_snapshot,
            terms_version: d.terms_version,
            accepted_at: d.accepted_at,
            paid_at: d.paid_at,
            cancelled_at: d.cancelled_at,
            cancellation_reason: d.cancellation_reason,
            created_at: d.created_at,
            updated_at: d.updated_at,
            items: d.items.into_iter().map(OrderItemDto::from).collect(),
            events: d.events.into_iter().map(OrderEventDto::from).collect(),
            incidents: d
                .incidents
                .into_iter()
                .map(OrderIncidentDto::from)
                .collect(),
            reservation: d.reservation.map(OrderReservationDto::from),
            payment: d.payment.map(OrderPaymentDto::from),
            shipment: d.shipment,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderListResponseDto {
    pub items: Vec<OrderSummaryDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecoverOrderCartResponseDto {
    pub added_items_count: usize,
    pub skipped_items: Vec<RecoveredCartItemSkip>,
}

impl From<RecoverCartOutcome> for RecoverOrderCartResponseDto {
    fn from(o: RecoverCartOutcome) -> Self {
        Self {
            added_items_count: o.added_items_count,
            skipped_items: o.skipped_items,
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/me/orders",
    tag = "orders",
    params(ListMyOrdersQuery),
    responses(
        (status = 200, description = "Lista de pedidos do cliente autenticado", body = OrderListResponseDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails)
    )
)]
pub async fn list_my_orders(
    State(state): State<OrdersHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<ListMyOrdersQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    let items = state
        .order_service
        .list_my_orders(
            auth.user.id.into_inner(),
            query.limit.unwrap_or(20),
            query.offset.unwrap_or(0),
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(OrderListResponseDto {
        items: items.into_iter().map(OrderSummaryDto::from).collect(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/me/orders/{order_id}",
    tag = "orders",
    params(("order_id" = Uuid, Path, description = "ID do pedido")),
    responses(
        (status = 200, description = "Detalhe imutável do pedido do cliente autenticado", body = OrderDetailDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado para o cliente", body = ProblemDetails)
    )
)]
pub async fn get_my_order(
    State(state): State<OrdersHttpState>,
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

    let detail = state
        .order_service
        .get_my_order(auth.user.id.into_inner(), order_id)
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(OrderDetailDto::from(detail)))
}

#[utoipa::path(
    post,
    path = "/api/v1/me/orders/{order_id}/recover-cart",
    tag = "orders",
    params(("order_id" = Uuid, Path, description = "ID do pedido cancelado/expirado")),
    responses(
        (status = 200, description = "Itens elegíveis recuperados em novo carrinho sem reabrir reserva terminal", body = RecoverOrderCartResponseDto),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Pedido não encontrado para o cliente", body = ProblemDetails),
        (status = 409, description = "Apenas pedidos CANCELLED permitem recuperação para carrinho", body = ProblemDetails)
    )
)]
pub async fn recover_order_cart(
    State(state): State<OrdersHttpState>,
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

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let outcome = state
        .order_service
        .recover_cart_from_cancelled_order(
            &state.cart_service,
            auth.user.id.into_inner(),
            order_id,
            now,
        )
        .await
        .map_err(|err| map_order_error(err, request_id).into_response())?;

    Ok(no_store_json(RecoverOrderCartResponseDto::from(outcome)))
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

fn map_order_error(err: OrderError, request_id: Option<String>) -> ProblemDetails {
    let problem = match err {
        OrderError::InvalidInput(msg) => ProblemDetails::bad_request("invalid_order_request", msg),
        OrderError::NotFound(msg) => ProblemDetails::not_found(msg),
        OrderError::Conflict(msg) => ProblemDetails::conflict("order_conflict", msg),
        OrderError::Forbidden(msg) => ProblemDetails::forbidden(msg),
        OrderError::Internal(msg) => {
            tracing::error!(error = %msg, "internal order error");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id)
}
