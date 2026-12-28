use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Extension, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::domain::product::ProductModality;
use crate::checkout::{
    adapters::outbound::{
        pg_cart_repository::PgCartRepository, pg_confirm_checkout::PgConfirmCheckoutRepository,
    },
    application::{
        CartService,
        confirm_checkout::{
            CheckoutPaymentSessionInfo, ConfirmCheckoutCommand, ConfirmCheckoutResult,
            ConfirmCheckoutService, ConfirmedOrderSummary, DeferredPaymentStarter,
            SharedCheckoutPaymentStarter,
        },
        ports::{AddCartItemCommand, CartOwner, CartView, UpdateCartItemCommand},
    },
    domain::{
        CheckoutError,
        cart::{
            CART_INACTIVITY_TTL_DAYS, CartDivergence, CartDivergenceKind, CartKitComponentView,
            CartStatus, EvaluatedCartItem, hash_anonymous_token,
        },
    },
};
use crate::identity::adapters::{
    inbound::{
        csrf::verify_csrf,
        session::{SessionPolicy, validate_and_touch_session},
    },
    outbound::pg_repository::PgIdentityRepository,
};
use crate::shared::{
    problem::{ApiError, ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
    security::{ClientIp, resolve_request_client_ip},
};

/// COM-02 / DAT-05: Dedicated anonymous cart cookie strictly separated from the auth session cookie.
pub const CART_COOKIE_NAME: &str = "ibaretama_cart";

#[derive(Clone)]
pub struct CheckoutHttpState {
    pub identity_repo: PgIdentityRepository,
    pub cart_service: CartService<PgCartRepository>,
    pub confirm_service: Option<ConfirmCheckoutService<PgConfirmCheckoutRepository>>,
    pub allowed_origins: Vec<String>,
    pub cookie_secure: bool,
    pub session_policy: SessionPolicy,
    pub mutation_limiter: FixedWindowRateLimiter,
    pub confirm_limiter: FixedWindowRateLimiter,
}

impl CheckoutHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        cart_repo: PgCartRepository,
        allowed_origins: Vec<String>,
        cookie_secure: bool,
    ) -> Self {
        Self {
            identity_repo,
            cart_service: CartService::new(cart_repo),
            confirm_service: None,
            allowed_origins,
            cookie_secure,
            session_policy: SessionPolicy::default(),
            mutation_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
            // DAT-05: Strict 5 confirmations/minute per authenticated customer
            confirm_limiter: FixedWindowRateLimiter::new(5, Duration::from_secs(60)),
        }
    }

    pub fn with_confirm_checkout(
        mut self,
        confirm_repo: PgConfirmCheckoutRepository,
        payment_starter: SharedCheckoutPaymentStarter,
    ) -> Self {
        self.confirm_service = Some(ConfirmCheckoutService::new(confirm_repo, payment_starter));
        self
    }

    pub fn with_default_confirm_checkout(self, confirm_repo: PgConfirmCheckoutRepository) -> Self {
        self.with_confirm_checkout(
            confirm_repo,
            SharedCheckoutPaymentStarter::new(DeferredPaymentStarter),
        )
    }
}

pub fn cart_routes(state: CheckoutHttpState) -> Router {
    Router::new()
        .route("/cart", get(get_cart).delete(clear_cart))
        .route("/cart/items", post(add_cart_item))
        .route(
            "/cart/items/{product_id}",
            patch(update_cart_item).delete(remove_cart_item),
        )
        .route("/cart/accept-divergences", post(accept_cart_divergences))
        .route("/checkout/confirm", post(confirm_checkout))
        .with_state(state)
}

pub fn extract_cart_cookie(headers: &HeaderMap) -> Option<String> {
    for raw_header in headers.get_all(header::COOKIE) {
        let Ok(cookie_str) = raw_header.to_str() else {
            continue;
        };
        for pair in cookie_str.split(';') {
            let trimmed = pair.trim();
            if let Some((name, value)) = trimmed.split_once('=')
                && name.trim() == CART_COOKIE_NAME
            {
                let v = value.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

pub fn build_set_cart_cookie_header(raw_token: &str, secure: bool) -> String {
    let max_age_secs = CART_INACTIVITY_TTL_DAYS * 24 * 60 * 60;
    if secure {
        format!(
            "{CART_COOKIE_NAME}={raw_token}; Path=/; HttpOnly; SameSite=Lax; Secure; Max-Age={max_age_secs}"
        )
    } else {
        format!(
            "{CART_COOKIE_NAME}={raw_token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}"
        )
    }
}

pub fn build_clear_cart_cookie_header(secure: bool) -> String {
    if secure {
        format!("{CART_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Secure; Max-Age=0")
    } else {
        format!("{CART_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddCartItemRequest {
    pub product_id: Uuid,
    pub quantity: i32,
    pub origin_stand_id: Option<Uuid>,
    pub expected_version: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCartItemRequest {
    pub quantity: i32,
    pub expected_version: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AcceptDivergencesRequest {
    pub expected_version: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct ExpectedVersionQuery {
    pub expected_version: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CartDivergenceDto {
    pub product_id: Uuid,
    pub kind: CartDivergenceKind,
    pub message: String,
    pub previous_unit_price: Option<String>,
    pub current_unit_price: Option<String>,
    pub available_qty: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CartItemDto {
    pub product_id: Uuid,
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    pub modality: ProductModality,
    pub quantity: i32,
    pub seen_unit_price: String,
    pub current_unit_price: Option<String>,
    pub line_subtotal: String,
    pub promo_applied: bool,
    pub promo_ends_at: Option<DateTime<Utc>>,
    pub kit_components: Vec<CartKitComponentView>,
    pub primary_image_url: Option<String>,
    pub origin_stand_id: Option<Uuid>,
    pub available_qty: i32,
    pub divergences: Vec<CartDivergenceDto>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CartResponseDto {
    pub cart_id: Option<Uuid>,
    pub status: CartStatus,
    pub version: i64,
    pub expires_at: Option<DateTime<Utc>>,
    pub currency: String,
    pub subtotal: String,
    pub total_units: i32,
    pub has_blocking_divergences: bool,
    pub requires_acceptance: bool,
    pub items: Vec<CartItemDto>,
    pub divergences: Vec<CartDivergenceDto>,
}

fn fmt_brl(value: Decimal) -> String {
    format!("{value:.2}")
}

impl From<CartDivergence> for CartDivergenceDto {
    fn from(d: CartDivergence) -> Self {
        Self {
            product_id: d.product_id,
            kind: d.kind,
            message: d.message,
            previous_unit_price: d.previous_unit_price.map(fmt_brl),
            current_unit_price: d.current_unit_price.map(fmt_brl),
            available_qty: d.available_qty,
        }
    }
}

impl From<EvaluatedCartItem> for CartItemDto {
    fn from(item: EvaluatedCartItem) -> Self {
        Self {
            product_id: item.product_id,
            sku: item.sku,
            slug: item.slug,
            commercial_name: item.commercial_name,
            modality: item.modality,
            quantity: item.quantity,
            seen_unit_price: fmt_brl(item.seen_unit_price),
            current_unit_price: item.current_unit_price.map(fmt_brl),
            line_subtotal: fmt_brl(item.line_subtotal),
            promo_applied: item.promo_applied,
            promo_ends_at: item.promo_ends_at,
            kit_components: item.kit_components,
            primary_image_url: item
                .primary_image_storage_key
                .map(|k| format!("/media/images/{k}/300.webp")),
            origin_stand_id: item.origin_stand_id,
            available_qty: item.available_qty,
            divergences: item
                .divergences
                .into_iter()
                .map(CartDivergenceDto::from)
                .collect(),
        }
    }
}

impl From<CartView> for CartResponseDto {
    fn from(view: CartView) -> Self {
        Self {
            cart_id: view.cart_id,
            status: view.status,
            version: view.version,
            expires_at: view.expires_at,
            currency: "BRL".into(),
            subtotal: fmt_brl(view.evaluated.subtotal),
            total_units: view.evaluated.total_units,
            has_blocking_divergences: view.evaluated.has_blocking_divergences,
            requires_acceptance: view.evaluated.requires_acceptance,
            items: view
                .evaluated
                .items
                .into_iter()
                .map(CartItemDto::from)
                .collect(),
            divergences: view
                .evaluated
                .divergences
                .into_iter()
                .map(CartDivergenceDto::from)
                .collect(),
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/cart",
    tag = "cart",
    responses(
        (status = 200, description = "Carrinho ativo com avaliação de preços, estoque e divergências", body = CartResponseDto)
    )
)]
pub async fn get_cart(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Response, ApiError> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let owner = resolve_owner_for_read(&state, &headers, &session, now).await;

    let view = state
        .cart_service
        .get_cart(&owner, now)
        .await
        .map_err(|err| map_checkout_error(err, request_id))?;

    Ok(cart_json_response(view, state.cookie_secure))
}

#[utoipa::path(
    post,
    path = "/api/v1/cart/items",
    tag = "cart",
    request_body = AddCartItemRequest,
    responses(
        (status = 200, description = "Item adicionado/consolidado no carrinho", body = CartResponseDto),
        (status = 400, description = "Quantidade inválida", body = ProblemDetails),
        (status = 403, description = "Origem ou CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Produto não encontrado", body = ProblemDetails),
        (status = 409, description = "Indisponível, estoque insuficiente ou conflito de versão", body = ProblemDetails),
        (status = 429, description = "Limite de mutações excedido", body = ProblemDetails)
    )
)]
pub async fn add_cart_item(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Json(req): Json<AddCartItemRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let owner = resolve_owner_for_mutation(
        &state,
        &headers,
        client_ip.as_ref().map(|e| &e.0),
        &session,
        now,
        request_id.clone(),
    )
    .await?;

    let view = state
        .cart_service
        .add_item(AddCartItemCommand {
            owner,
            product_id: req.product_id,
            quantity: req.quantity,
            origin_stand_id: req.origin_stand_id,
            expected_version: req.expected_version,
            now,
        })
        .await
        .map_err(|err| map_checkout_error(err, request_id).into_response())?;

    Ok(cart_json_response(view, state.cookie_secure))
}

#[utoipa::path(
    patch,
    path = "/api/v1/cart/items/{product_id}",
    tag = "cart",
    params(("product_id" = Uuid, Path, description = "ID do produto no carrinho")),
    request_body = UpdateCartItemRequest,
    responses(
        (status = 200, description = "Quantidade do item atualizada", body = CartResponseDto),
        (status = 400, description = "Quantidade inválida", body = ProblemDetails),
        (status = 403, description = "Origem ou CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Carrinho ou item não encontrado", body = ProblemDetails),
        (status = 409, description = "Estoque insuficiente ou conflito de versão", body = ProblemDetails)
    )
)]
pub async fn update_cart_item(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Path(product_id): Path<Uuid>,
    Json(req): Json<UpdateCartItemRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let owner = resolve_owner_for_mutation(
        &state,
        &headers,
        client_ip.as_ref().map(|e| &e.0),
        &session,
        now,
        request_id.clone(),
    )
    .await?;

    let view = state
        .cart_service
        .update_item_quantity(UpdateCartItemCommand {
            owner,
            product_id,
            quantity: req.quantity,
            expected_version: req.expected_version,
            now,
        })
        .await
        .map_err(|err| map_checkout_error(err, request_id).into_response())?;

    Ok(cart_json_response(view, state.cookie_secure))
}

#[utoipa::path(
    delete,
    path = "/api/v1/cart/items/{product_id}",
    tag = "cart",
    params(("product_id" = Uuid, Path, description = "ID do produto a remover")),
    responses(
        (status = 200, description = "Item removido do carrinho", body = CartResponseDto),
        (status = 404, description = "Carrinho ou item não encontrado", body = ProblemDetails),
        (status = 409, description = "Conflito de versão", body = ProblemDetails)
    )
)]
pub async fn remove_cart_item(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Path(product_id): Path<Uuid>,
    Query(query): Query<ExpectedVersionQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let owner = resolve_owner_for_mutation(
        &state,
        &headers,
        client_ip.as_ref().map(|e| &e.0),
        &session,
        now,
        request_id.clone(),
    )
    .await?;

    let view = state
        .cart_service
        .remove_item(&owner, product_id, query.expected_version, now)
        .await
        .map_err(|err| map_checkout_error(err, request_id).into_response())?;

    Ok(cart_json_response(view, state.cookie_secure))
}

#[utoipa::path(
    delete,
    path = "/api/v1/cart",
    tag = "cart",
    responses(
        (status = 200, description = "Carrinho esvaziado", body = CartResponseDto),
        (status = 409, description = "Conflito de versão", body = ProblemDetails)
    )
)]
pub async fn clear_cart(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Query(query): Query<ExpectedVersionQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let owner = resolve_owner_for_mutation(
        &state,
        &headers,
        client_ip.as_ref().map(|e| &e.0),
        &session,
        now,
        request_id.clone(),
    )
    .await?;

    let view = state
        .cart_service
        .clear_cart(&owner, query.expected_version, now)
        .await
        .map_err(|err| map_checkout_error(err, request_id).into_response())?;

    Ok(cart_json_response(view, state.cookie_secure))
}

#[utoipa::path(
    post,
    path = "/api/v1/cart/accept-divergences",
    tag = "cart",
    request_body = AcceptDivergencesRequest,
    responses(
        (status = 200, description = "Novas condições de preço/promoção/composição aceitas explicitamente", body = CartResponseDto),
        (status = 404, description = "Carrinho ativo não encontrado", body = ProblemDetails),
        (status = 409, description = "Conflito de versão", body = ProblemDetails)
    )
)]
pub async fn accept_cart_divergences(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Json(req): Json<AcceptDivergencesRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();
    let owner = resolve_owner_for_mutation(
        &state,
        &headers,
        client_ip.as_ref().map(|e| &e.0),
        &session,
        now,
        request_id.clone(),
    )
    .await?;

    let view = state
        .cart_service
        .accept_divergences(&owner, req.expected_version, now)
        .await
        .map_err(|err| map_checkout_error(err, request_id).into_response())?;

    Ok(cart_json_response(view, state.cookie_secure))
}

fn cart_json_response(view: CartView, cookie_secure: bool) -> Response {
    let new_token = view.new_anonymous_token.clone();
    let dto = CartResponseDto::from(view);
    let mut response = (StatusCode::OK, Json(dto)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(raw_token) = new_token
        && let Ok(val) =
            HeaderValue::from_str(&build_set_cart_cookie_header(&raw_token, cookie_secure))
    {
        response.headers_mut().append(header::SET_COOKIE, val);
    }
    response
}

async fn resolve_owner_for_read(
    state: &CheckoutHttpState,
    headers: &HeaderMap,
    session: &Session,
    now: DateTime<Utc>,
) -> CartOwner {
    if let Ok(auth) =
        validate_and_touch_session(session, &state.identity_repo, state.session_policy, now).await
    {
        return CartOwner::Customer(auth.user.id.into_inner());
    }

    match extract_cart_cookie(headers) {
        Some(raw) => CartOwner::AnonymousTokenHash(hash_anonymous_token(&raw)),
        None => CartOwner::AnonymousNew,
    }
}

async fn resolve_owner_for_mutation(
    state: &CheckoutHttpState,
    headers: &HeaderMap,
    client_ip: Option<&ClientIp>,
    session: &Session,
    now: DateTime<Utc>,
    request_id: Option<String>,
) -> Result<CartOwner, Response> {
    if let Ok(auth) =
        validate_and_touch_session(session, &state.identity_repo, state.session_policy, now).await
    {
        verify_csrf(headers, &auth.csrf_token, &state.allowed_origins)
            .map_err(IntoResponse::into_response)?;

        let rate_key = format!("cart:user:{}", auth.user.id.into_inner());
        if let Err(retry_after) = state.mutation_limiter.check(&rate_key) {
            return Err(rate_limit_response(retry_after, request_id));
        }

        return Ok(CartOwner::Customer(auth.user.id.into_inner()));
    }

    // Validate Origin header on anonymous mutations to mitigate cross-site request abuse
    if let Some(origin_header) = headers.get(header::ORIGIN) {
        let origin = origin_header.to_str().unwrap_or_default().trim();
        let origin_allowed = state
            .allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin));
        if !origin_allowed {
            return Err(ProblemDetails::forbidden("Request origin is not allowed.")
                .with_request_id(request_id)
                .into_response());
        }
    }

    let rate_key = format!("cart:ip:{}", resolve_request_client_ip(client_ip));
    if let Err(retry_after) = state.mutation_limiter.check(&rate_key) {
        return Err(rate_limit_response(retry_after, request_id));
    }

    Ok(match extract_cart_cookie(headers) {
        Some(raw) => CartOwner::AnonymousTokenHash(hash_anonymous_token(&raw)),
        None => CartOwner::AnonymousNew,
    })
}

fn rate_limit_response(retry_after: u64, request_id: Option<String>) -> Response {
    let mut response =
        ProblemDetails::too_many_requests("Too many cart mutations; try again soon.")
            .with_request_id(request_id)
            .into_response();
    if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ConfirmCheckoutRequest {
    pub checkout_quote_id: Uuid,
    pub quote_hash: String,
    pub terms_version: String,
    pub terms_accepted: bool,
    pub bare_root_acknowledged: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConfirmCheckoutResponseDto {
    pub order: ConfirmedOrderSummary,
    pub payment: CheckoutPaymentSessionInfo,
    pub replayed: bool,
    pub existing_open_reservation: bool,
}

#[utoipa::path(
    post,
    path = "/api/v1/checkout/confirm",
    tag = "cart",
    request_body = ConfirmCheckoutRequest,
    responses(
        (status = 200, description = "Pedido criado e estoque reservado atomicamente com sessão de pagamento (COM-03/DOM-08)", body = ConfirmCheckoutResponseDto),
        (status = 400, description = "Payload ou header Idempotency-Key inválido", body = ProblemDetails),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Cotação de checkout não encontrada", body = ProblemDetails),
        (status = 409, description = "Oferta vencida, divergência concorrente, estoque insuficiente ou chave de idempotência divergente", body = ProblemDetails),
        (status = 429, description = "Limite de confirmações excedido (5/min/cliente)", body = ProblemDetails)
    )
)]
pub async fn confirm_checkout(
    State(state): State<CheckoutHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(req): Json<ConfirmCheckoutRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();

    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|_| {
                ProblemDetails::unauthorized("Authentication required to confirm checkout.")
                    .with_request_id(request_id.clone())
                    .into_response()
            })?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let customer_id = auth.user.id.into_inner();
    let rate_key = format!("checkout_confirm:user:{customer_id}");
    if let Err(retry_after) = state.confirm_limiter.check(&rate_key) {
        return Err(rate_limit_response(retry_after, request_id));
    }

    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            ProblemDetails::bad_request(
                "MISSING_IDEMPOTENCY_KEY",
                "Header Idempotency-Key is required to confirm checkout.",
            )
            .with_request_id(request_id.clone())
            .into_response()
        })?
        .to_string();

    let Some(confirm_service) = &state.confirm_service else {
        return Err(ProblemDetails::internal_server_error()
            .with_request_id(request_id)
            .into_response());
    };

    let result = confirm_service
        .confirm(ConfirmCheckoutCommand {
            customer_id,
            checkout_quote_id: req.checkout_quote_id,
            quote_hash: req.quote_hash,
            terms_version: req.terms_version,
            terms_accepted: req.terms_accepted,
            bare_root_acknowledged: req.bare_root_acknowledged,
            idempotency_key,
            request_id: request_id.clone(),
            now,
        })
        .await
        .map_err(|err| map_checkout_error(err, request_id).into_response())?;

    let dto = match result {
        ConfirmCheckoutResult::Confirmed {
            order,
            payment,
            replayed,
        } => ConfirmCheckoutResponseDto {
            order,
            payment,
            replayed,
            existing_open_reservation: false,
        },
        ConfirmCheckoutResult::ExistingOpenReservation { order, payment } => {
            ConfirmCheckoutResponseDto {
                order,
                payment,
                replayed: false,
                existing_open_reservation: true,
            }
        }
    };

    let mut resp = (StatusCode::OK, Json(dto)).into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

fn map_checkout_error(err: CheckoutError, request_id: Option<String>) -> ApiError {
    match err {
        CheckoutError::InvalidInput(msg) => {
            ProblemDetails::bad_request("INVALID_CHECKOUT_INPUT", msg).with_request_id(request_id)
        }
        CheckoutError::NotFound(msg) => ProblemDetails::not_found(msg).with_request_id(request_id),
        CheckoutError::Conflict(msg) => {
            ProblemDetails::conflict("CHECKOUT_CONFLICT", msg).with_request_id(request_id)
        }
        CheckoutError::Unauthorized(msg) => {
            ProblemDetails::unauthorized(msg).with_request_id(request_id)
        }
        CheckoutError::Internal(msg) => {
            tracing::error!(error = %msg, "internal checkout error");
            ProblemDetails::internal_server_error().with_request_id(request_id)
        }
    }
    .into()
}
