use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Extension, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::checkout::{
    adapters::inbound::http::extract_cart_cookie,
    application::ports::CartOwner,
    domain::cart::{generate_anonymous_token, hash_anonymous_token},
};
use crate::identity::{
    adapters::{
        inbound::{
            csrf::verify_csrf,
            session::{AuthenticatedSession, SessionPolicy, validate_and_touch_session},
        },
        outbound::pg_repository::PgIdentityRepository,
    },
    domain::Role,
};
use crate::shared::{
    problem::{ApiError, ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
    security::{ClientIp, resolve_request_client_ip},
};
use crate::shipping::{
    adapters::outbound::{
        melhor_envio::{MELHOR_ENVIO_PROVIDER_CODE, MelhorEnvioShippingAdapter},
        pg_shipping_repository::PgShippingRepository,
    },
    application::{
        ShippingQuoteService,
        ports::{
            CheckoutQuoteRecord, CustomerAddressSnapshot, ProviderOAuthStatus,
            SharedShippingProvider, ShippingQuoteRecord,
        },
    },
    domain::{
        BARE_ROOT_NOTICE, ShippingError,
        eligibility::{EligibleShippingOption, ShippingPolicy},
        packaging::PackagePlan,
    },
};

const OAUTH_STATE_SESSION_KEY: &str = "melhor_envio_oauth_state";

#[derive(Clone)]
pub struct ShippingHttpState {
    pub identity_repo: PgIdentityRepository,
    pub service: ShippingQuoteService<PgShippingRepository>,
    pub melhor_envio_oauth: Option<MelhorEnvioShippingAdapter>,
    pub allowed_origins: Vec<String>,
    pub public_base_url: String,
    pub session_policy: SessionPolicy,
    pub quote_limiter: FixedWindowRateLimiter,
}

impl ShippingHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        shipping_repo: PgShippingRepository,
        provider: SharedShippingProvider,
        origin_postal_code: String,
        origin_state: String,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            service: ShippingQuoteService::new(
                shipping_repo,
                provider,
                origin_postal_code,
                origin_state,
            ),
            melhor_envio_oauth: None,
            allowed_origins,
            public_base_url: String::new(),
            session_policy: SessionPolicy::default(),
            quote_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
        }
    }

    pub fn with_policy(mut self, policy: ShippingPolicy) -> Self {
        self.service = self.service.with_policy(policy);
        self
    }

    pub fn with_public_base_url(mut self, public_base_url: impl Into<String>) -> Self {
        self.public_base_url = public_base_url.into().trim_end_matches('/').to_string();
        self
    }

    pub fn with_melhor_envio_oauth(mut self, adapter: Option<MelhorEnvioShippingAdapter>) -> Self {
        self.melhor_envio_oauth = adapter;
        self
    }
}

pub fn shipping_routes(state: ShippingHttpState) -> Router {
    Router::new()
        .route("/shipping/quotes", post(estimate_shipping_quote))
        .route("/checkout/quote", post(create_checkout_quote))
        .route(
            "/admin/shipping/melhor-envio/status",
            get(get_melhor_envio_oauth_status),
        )
        .route(
            "/admin/shipping/melhor-envio/authorize",
            get(authorize_melhor_envio_oauth),
        )
        .route(
            "/admin/shipping/melhor-envio/callback",
            get(melhor_envio_oauth_callback),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EstimateShippingQuoteRequest {
    pub postal_code: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ShippingQuoteResponseDto {
    pub quote_id: Uuid,
    pub origin_postal_code: String,
    pub destination_postal_code: String,
    pub destination_state: Option<String>,
    pub provider_code: String,
    pub bare_root_notice: String,
    pub package: PackagePlan,
    pub options: Vec<EligibleShippingOption>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl From<ShippingQuoteRecord> for ShippingQuoteResponseDto {
    fn from(r: ShippingQuoteRecord) -> Self {
        Self {
            quote_id: r.id,
            origin_postal_code: r.origin_postal_code,
            destination_postal_code: r.destination_postal_code,
            destination_state: r.destination_state,
            provider_code: r.provider_code,
            bare_root_notice: BARE_ROOT_NOTICE.to_string(),
            package: r.package,
            options: r.options,
            expires_at: r.expires_at,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCheckoutQuoteRequest {
    pub address_id: Uuid,
    pub selected_service_code: String,
    pub shipping_quote_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CheckoutAddressSnapshotDto {
    pub id: Uuid,
    pub recipient_name: String,
    pub postal_code: String,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: String,
}

impl From<CustomerAddressSnapshot> for CheckoutAddressSnapshotDto {
    fn from(a: CustomerAddressSnapshot) -> Self {
        Self {
            id: a.id,
            recipient_name: a.recipient_name,
            postal_code: a.postal_code,
            street: a.street,
            number: a.number,
            complement: a.complement,
            neighborhood: a.neighborhood,
            city: a.city,
            state: a.state,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CheckoutQuoteResponseDto {
    pub checkout_quote_id: Uuid,
    pub cart_id: Uuid,
    pub cart_version: i64,
    pub shipping_quote_id: Uuid,
    pub quote_hash: String,
    pub currency: String,
    pub items_subtotal: String,
    pub shipping_amount: String,
    pub total_amount: String,
    pub bare_root_notice: String,
    pub address: CheckoutAddressSnapshotDto,
    pub package: PackagePlan,
    pub selected_option: EligibleShippingOption,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl From<CheckoutQuoteRecord> for CheckoutQuoteResponseDto {
    fn from(q: CheckoutQuoteRecord) -> Self {
        Self {
            checkout_quote_id: q.id,
            cart_id: q.cart_id,
            cart_version: q.cart_version,
            shipping_quote_id: q.shipping_quote_id,
            quote_hash: q.quote_hash,
            currency: "BRL".to_string(),
            items_subtotal: format!("{:.2}", q.items_subtotal),
            shipping_amount: format!("{:.2}", q.shipping_amount),
            total_amount: format!("{:.2}", q.total_amount),
            bare_root_notice: BARE_ROOT_NOTICE.to_string(),
            address: CheckoutAddressSnapshotDto::from(q.address),
            package: q.package,
            selected_option: q.selected_option,
            expires_at: q.expires_at,
            created_at: q.created_at,
        }
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/shipping/quotes",
    tag = "shipping",
    request_body = EstimateShippingQuoteRequest,
    responses(
        (status = 200, description = "Opções elegíveis de frete estimado para o carrinho ativo (raiz nua)", body = ShippingQuoteResponseDto),
        (status = 400, description = "CEP inválido", body = ProblemDetails),
        (status = 403, description = "Origem ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Carrinho vazio ou inexistente", body = ProblemDetails),
        (status = 422, description = "Destino/serviço não elegível ou pacote acima de 1 volume", body = ProblemDetails),
        (status = 429, description = "Limite de cotações excedido", body = ProblemDetails),
        (status = 503, description = "Provedor de frete indisponível", body = ProblemDetails)
    )
)]
pub async fn estimate_shipping_quote(
    State(state): State<ShippingHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Json(req): Json<EstimateShippingQuoteRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();

    let owner = if let Ok(auth) =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now).await
    {
        verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
            .map_err(IntoResponse::into_response)?;
        let rate_key = format!("ship_quote:user:{}", auth.user.id.into_inner());
        if let Err(retry_after) = state.quote_limiter.check(&rate_key) {
            return Err(rate_limit_response(retry_after, request_id));
        }
        CartOwner::Customer(auth.user.id.into_inner())
    } else {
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
        let rate_key = format!(
            "ship_quote:ip:{}",
            resolve_request_client_ip(client_ip.as_ref().map(|e| &e.0))
        );
        if let Err(retry_after) = state.quote_limiter.check(&rate_key) {
            return Err(rate_limit_response(retry_after, request_id));
        }
        match extract_cart_cookie(&headers) {
            Some(raw) => CartOwner::AnonymousTokenHash(hash_anonymous_token(&raw)),
            None => CartOwner::AnonymousNew,
        }
    };

    let quote = state
        .service
        .quote_cart_by_postal_code(&owner, &req.postal_code, None, now)
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(ShippingQuoteResponseDto::from(quote)))
}

#[utoipa::path(
    post,
    path = "/api/v1/checkout/quote",
    tag = "shipping",
    request_body = CreateCheckoutQuoteRequest,
    responses(
        (status = 200, description = "Oferta consolidada versionada de checkout (COM-03)", body = CheckoutQuoteResponseDto),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 401, description = "Autenticação obrigatória", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Endereço não encontrado para o cliente", body = ProblemDetails),
        (status = 409, description = "Carrinho vazio ou com divergências não aceitas", body = ProblemDetails),
        (status = 422, description = "Modalidade não elegível ou pacote acima de 1 volume", body = ProblemDetails),
        (status = 503, description = "Provedor de frete indisponível", body = ProblemDetails)
    )
)]
pub async fn create_checkout_quote(
    State(state): State<ShippingHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(req): Json<CreateCheckoutQuoteRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let now = Utc::now();

    let auth =
        validate_and_touch_session(&session, &state.identity_repo, state.session_policy, now)
            .await
            .map_err(|_| {
                ProblemDetails::unauthorized("Autenticacao obrigatoria para cotacao de checkout.")
                    .with_request_id(request_id.clone())
                    .into_response()
            })?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    let rate_key = format!("checkout_quote:user:{}", auth.user.id.into_inner());
    if let Err(retry_after) = state.quote_limiter.check(&rate_key) {
        return Err(rate_limit_response(retry_after, request_id));
    }

    let quote = state
        .service
        .create_checkout_quote(
            auth.user.id.into_inner(),
            req.address_id,
            &req.selected_service_code,
            req.shipping_quote_id,
            now,
        )
        .await
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(CheckoutQuoteResponseDto::from(quote)))
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MelhorEnvioOAuthStatusDto {
    pub provider_code: String,
    pub configured: bool,
    pub connected: bool,
    pub base_url: Option<String>,
    pub scopes: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub refresh_expires_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

impl From<ProviderOAuthStatus> for MelhorEnvioOAuthStatusDto {
    fn from(s: ProviderOAuthStatus) -> Self {
        Self {
            provider_code: s.provider_code,
            configured: s.configured,
            connected: s.connected,
            base_url: s.base_url,
            scopes: s.scopes,
            expires_at: s.expires_at,
            refresh_expires_at: s.refresh_expires_at,
            updated_at: s.updated_at,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MelhorEnvioAuthorizeResponseDto {
    pub authorize_url: String,
}

#[derive(Debug, Deserialize)]
pub struct MelhorEnvioCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}

async fn require_admin(
    state: &ShippingHttpState,
    session: &Session,
    request_id: Option<String>,
) -> Result<AuthenticatedSession, Response> {
    let auth = validate_and_touch_session(
        session,
        &state.identity_repo,
        state.session_policy,
        Utc::now(),
    )
    .await
    .map_err(|_| {
        ProblemDetails::unauthorized("Autenticacao obrigatoria.")
            .with_request_id(request_id.clone())
            .into_response()
    })?;

    if auth.user.role != Role::Admin {
        return Err(ProblemDetails::forbidden(
            "Apenas administradores podem gerenciar credenciais OAuth do Melhor Envio.",
        )
        .with_request_id(request_id)
        .into_response());
    }

    Ok(auth)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/shipping/melhor-envio/status",
    tag = "shipping",
    responses(
        (status = 200, description = "Status seguro da conexão OAuth 2.0 com o Melhor Envio (ADMIN-only, sem segredos)", body = MelhorEnvioOAuthStatusDto),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a ADMIN", body = ProblemDetails)
    )
)]
pub async fn get_melhor_envio_oauth_status(
    State(state): State<ShippingHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _admin = require_admin(&state, &session, request_id.clone()).await?;

    let status = match &state.melhor_envio_oauth {
        Some(adapter) => adapter
            .oauth_status()
            .await
            .map_err(|err| map_shipping_error(err, request_id).into_response())?,
        None => ProviderOAuthStatus {
            provider_code: MELHOR_ENVIO_PROVIDER_CODE.to_string(),
            configured: false,
            connected: false,
            base_url: None,
            scopes: None,
            expires_at: None,
            refresh_expires_at: None,
            updated_at: None,
        },
    };

    Ok(no_store_json(MelhorEnvioOAuthStatusDto::from(status)))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/shipping/melhor-envio/authorize",
    tag = "shipping",
    responses(
        (status = 200, description = "URL de autorização OAuth 2.0 do Melhor Envio vinculada ao state da sessão ADMIN", body = MelhorEnvioAuthorizeResponseDto),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a ADMIN", body = ProblemDetails),
        (status = 409, description = "Credenciais OAuth 2.0 do Melhor Envio não configuradas", body = ProblemDetails)
    )
)]
pub async fn authorize_melhor_envio_oauth(
    State(state): State<ShippingHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let _admin = require_admin(&state, &session, request_id.clone()).await?;

    let Some(adapter) = &state.melhor_envio_oauth else {
        return Err(ProblemDetails::conflict(
            "MELHOR_ENVIO_NOT_CONFIGURED",
            "Configure MELHOR_ENVIO_CLIENT_ID e MELHOR_ENVIO_CLIENT_SECRET no servidor antes de autorizar.",
        )
        .with_request_id(request_id)
        .into_response());
    };

    let oauth_state = generate_anonymous_token();
    session
        .insert(OAUTH_STATE_SESSION_KEY, &oauth_state)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "failed to store Melhor Envio OAuth state in session");
            ProblemDetails::internal_server_error()
                .with_request_id(request_id.clone())
                .into_response()
        })?;

    let authorize_url = adapter
        .build_authorize_url(&oauth_state)
        .map_err(|err| map_shipping_error(err, request_id).into_response())?;

    Ok(no_store_json(MelhorEnvioAuthorizeResponseDto {
        authorize_url,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/shipping/melhor-envio/callback",
    tag = "shipping",
    responses(
        (status = 200, description = "Autorização OAuth 2.0 concluída e tokens persistidos no servidor", body = MelhorEnvioOAuthStatusDto),
        (status = 400, description = "Código ausente ou autorização negada", body = ProblemDetails),
        (status = 401, description = "Sessão ADMIN obrigatória", body = ProblemDetails),
        (status = 403, description = "Acesso restrito a ADMIN ou state OAuth inválido", body = ProblemDetails),
        (status = 503, description = "Falha ao trocar código OAuth no Melhor Envio", body = ProblemDetails)
    )
)]
pub async fn melhor_envio_oauth_callback(
    State(state): State<ShippingHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<MelhorEnvioCallbackQuery>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let prefers_html = request_prefers_html(&headers);
    let admin = require_admin(&state, &session, request_id.clone()).await?;

    let expected_state: Option<String> = session.remove(OAUTH_STATE_SESSION_KEY).await.map_err(
        |err| {
            tracing::error!(error = %err, "failed to read Melhor Envio OAuth state from session");
            ProblemDetails::internal_server_error()
                .with_request_id(request_id.clone())
                .into_response()
        },
    )?;

    if let Some(err_param) = query.error.filter(|s| !s.trim().is_empty()) {
        if prefers_html {
            return Ok(admin_oauth_redirect(&state.public_base_url, "denied"));
        }
        return Err(ProblemDetails::bad_request(
            "MELHOR_ENVIO_OAUTH_DENIED",
            format!("Autorizacao Melhor Envio recusada: {err_param}"),
        )
        .with_request_id(request_id)
        .into_response());
    }

    let provided_state = query.state.unwrap_or_default();
    let state_valid = match expected_state {
        Some(expected) if !expected.is_empty() && expected.len() == provided_state.len() => {
            bool::from(expected.as_bytes().ct_eq(provided_state.as_bytes()))
        }
        _ => false,
    };

    if !state_valid {
        if prefers_html {
            return Ok(admin_oauth_redirect(
                &state.public_base_url,
                "invalid_state",
            ));
        }
        return Err(ProblemDetails::forbidden(
            "Parametro state OAuth invalido ou expirado. Inicie a autorizacao novamente.",
        )
        .with_request_id(request_id)
        .into_response());
    }

    let code = query.code.unwrap_or_default();
    let Some(adapter) = &state.melhor_envio_oauth else {
        if prefers_html {
            return Ok(admin_oauth_redirect(&state.public_base_url, "error"));
        }
        return Err(ProblemDetails::conflict(
            "MELHOR_ENVIO_NOT_CONFIGURED",
            "Credenciais OAuth 2.0 do Melhor Envio nao configuradas.",
        )
        .with_request_id(request_id)
        .into_response());
    };

    let status = match adapter
        .exchange_authorization_code(
            &code,
            Some(admin.user.id.into_inner()),
            request_id.clone(),
            Utc::now(),
        )
        .await
    {
        Ok(status) => status,
        Err(err) => {
            if prefers_html {
                tracing::warn!(error = %err, "Melhor Envio OAuth callback exchange failed");
                return Ok(admin_oauth_redirect(&state.public_base_url, "error"));
            }
            return Err(map_shipping_error(err, request_id).into_response());
        }
    };

    if prefers_html {
        return Ok(admin_oauth_redirect(&state.public_base_url, "connected"));
    }

    Ok(no_store_json(MelhorEnvioOAuthStatusDto::from(status)))
}

fn request_prefers_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html"))
}

fn admin_oauth_redirect(public_base_url: &str, outcome: &str) -> Response {
    let location = if public_base_url.is_empty() {
        format!("/admin?melhor_envio={outcome}")
    } else {
        format!("{public_base_url}/admin?melhor_envio={outcome}")
    };
    let mut response = StatusCode::SEE_OTHER.into_response();
    if let Ok(val) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(header::LOCATION, val);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn no_store_json<T: Serialize>(body: T) -> Response {
    let mut response = (StatusCode::OK, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn rate_limit_response(retry_after: u64, request_id: Option<String>) -> Response {
    let mut response =
        ProblemDetails::too_many_requests("Too many shipping quote requests; try again soon.")
            .with_request_id(request_id)
            .into_response();
    if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

fn map_shipping_error(err: ShippingError, request_id: Option<String>) -> ApiError {
    match err {
        ShippingError::InvalidInput(msg) => {
            ProblemDetails::bad_request("INVALID_SHIPPING_INPUT", msg).with_request_id(request_id)
        }
        ShippingError::NotFound(msg) => ProblemDetails::not_found(msg).with_request_id(request_id),
        ShippingError::Conflict(msg) => {
            ProblemDetails::conflict("SHIPPING_CONFLICT", msg).with_request_id(request_id)
        }
        ShippingError::Unprocessable(msg) => ProblemDetails::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "SHIPPING_UNPROCESSABLE",
            "Frete indisponivel",
            msg,
        )
        .with_request_id(request_id),
        ShippingError::ProviderUnavailable(msg) => {
            ProblemDetails::service_unavailable(msg).with_request_id(request_id)
        }
        ShippingError::Internal(msg) => {
            tracing::error!(error = %msg, "internal shipping error");
            ProblemDetails::internal_server_error().with_request_id(request_id)
        }
    }
    .into()
}
