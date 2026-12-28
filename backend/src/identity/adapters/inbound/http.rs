use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Extension, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::checkout::{
    adapters::{
        inbound::http::{build_clear_cart_cookie_header, extract_cart_cookie},
        outbound::pg_cart_repository::PgCartRepository,
    },
    application::CartService,
};
use crate::identity::{
    adapters::{
        inbound::{
            csrf::verify_csrf,
            session::{
                SessionPolicy, establish_session, revoke_session, validate_and_touch_session,
            },
        },
        outbound::pg_repository::PgIdentityRepository,
    },
    application::{
        IdentityService,
        ports::{IdentityTokenVerifier, ListUsersFilter, UserRoleFilter},
    },
    domain::{
        Address, AddressId, AddressInput, CustomerProfile, IdentityError, Role, User, UserId,
        UserSummary, VerifiedGoogleClaims,
    },
};
use crate::shared::{
    problem::{ApiError, ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
    security::{ClientIp, resolve_request_client_ip},
};

pub trait BoxedTokenVerifier: Send + Sync {
    fn verify<'a>(
        &'a self,
        raw_token: &'a str,
        expected_nonce: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<VerifiedGoogleClaims, IdentityError>> + Send + 'a>>;
}

impl<T: IdentityTokenVerifier> BoxedTokenVerifier for T {
    fn verify<'a>(
        &'a self,
        raw_token: &'a str,
        expected_nonce: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<VerifiedGoogleClaims, IdentityError>> + Send + 'a>>
    {
        Box::pin(self.verify_id_token(raw_token, expected_nonce))
    }
}

#[derive(Clone)]
pub struct SharedTokenVerifier(Arc<dyn BoxedTokenVerifier>);

impl SharedTokenVerifier {
    pub fn new<V: IdentityTokenVerifier + 'static>(verifier: V) -> Self {
        Self(Arc::new(verifier))
    }
}

impl IdentityTokenVerifier for SharedTokenVerifier {
    async fn verify_id_token(
        &self,
        raw_token: &str,
        expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        self.0.verify(raw_token, expected_nonce).await
    }
}

/// Fallback verifier used when GOOGLE_CLIENT_ID is not configured in local dev.
#[derive(Clone, Default)]
pub struct UnconfiguredTokenVerifier;

impl IdentityTokenVerifier for UnconfiguredTokenVerifier {
    async fn verify_id_token(
        &self,
        _raw_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Err(IdentityError::Internal(
            "GOOGLE_CLIENT_ID is not configured".into(),
        ))
    }
}

#[derive(Clone)]
pub struct IdentityHttpState {
    pub repo: PgIdentityRepository,
    pub service: IdentityService<PgIdentityRepository, SharedTokenVerifier>,
    pub google_client_id: Option<String>,
    pub allowed_origins: Vec<String>,
    pub session_policy: SessionPolicy,
    pub login_limiter: FixedWindowRateLimiter,
    pub mutation_limiter: FixedWindowRateLimiter,
    pub cart_service: Option<CartService<PgCartRepository>>,
    pub cookie_secure: bool,
}

impl IdentityHttpState {
    pub fn new(
        repo: PgIdentityRepository,
        verifier: SharedTokenVerifier,
        google_client_id: Option<String>,
        allowed_origins: Vec<String>,
    ) -> Self {
        let service = IdentityService::new(repo.clone(), verifier);
        Self {
            repo,
            service,
            google_client_id,
            allowed_origins,
            session_policy: SessionPolicy::default(),
            // DAT-05 initial limits: 10 logins/min/IP and 30 mutations/min/session.
            login_limiter: FixedWindowRateLimiter::new(10, Duration::from_secs(60)),
            mutation_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
            cart_service: None,
            cookie_secure: false,
        }
    }

    pub fn with_cart_service(
        mut self,
        cart_service: CartService<PgCartRepository>,
        cookie_secure: bool,
    ) -> Self {
        self.cart_service = Some(cart_service);
        self.cookie_secure = cookie_secure;
        self
    }
}

pub fn identity_routes(state: IdentityHttpState) -> Router {
    Router::new()
        .route("/auth/config", get(auth_config))
        .route("/auth/google", post(login_with_google))
        .route("/auth/logout", post(logout))
        .route("/me", get(get_me))
        .route("/me/addresses", get(list_addresses).post(create_address))
        .route(
            "/me/addresses/{id}",
            patch(update_address).delete(delete_address),
        )
        .route("/admin/users", get(list_users))
        .route("/admin/users/{id}/role", patch(update_user_role))
        .with_state(state)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuthConfigResponse {
    pub google_client_id: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GoogleLoginRequest {
    pub id_token: String,
    pub nonce: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UserDto {
    pub id: Uuid,
    pub role: Role,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CustomerProfileDto {
    pub id: Uuid,
    pub full_name: String,
    pub contact_email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MeResponse {
    pub user: UserDto,
    pub profile: CustomerProfileDto,
    pub csrf_token: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpsertAddressRequest {
    pub recipient_name: String,
    pub postal_code: String,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: String,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AddressDto {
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

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdminUserDto {
    pub id: Uuid,
    pub role: Role,
    pub is_active: bool,
    pub full_name: String,
    pub contact_email: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateUserRoleRequest {
    pub role: Role,
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/config",
    tag = "auth",
    responses(
        (status = 200, description = "Configuração pública de autenticação GIS", body = AuthConfigResponse)
    )
)]
pub async fn auth_config(State(state): State<IdentityHttpState>) -> Json<AuthConfigResponse> {
    Json(AuthConfigResponse {
        google_client_id: state.google_client_id,
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/google",
    tag = "auth",
    request_body = GoogleLoginRequest,
    responses(
        (status = 200, description = "Sessão iniciada com sucesso", body = MeResponse),
        (status = 401, description = "ID token inválido", body = ProblemDetails),
        (status = 403, description = "Conta inativa", body = ProblemDetails),
        (status = 429, description = "Limite de tentativas excedido", body = ProblemDetails)
    )
)]
pub async fn login_with_google(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    client_ip: Option<Extension<ClientIp>>,
    session: Session,
    Json(payload): Json<GoogleLoginRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let client_key = format!(
        "ip:{}",
        resolve_request_client_ip(client_ip.as_ref().map(|e| &e.0))
    );
    if let Err(retry_after) = state.login_limiter.check(&client_key) {
        return Err(rate_limit_response(retry_after, request_id));
    }

    if state.google_client_id.is_none() {
        return Err(ProblemDetails::service_unavailable(
            "Google authentication is not configured.",
        )
        .with_request_id(request_id)
        .into_response());
    }

    let authenticated = state
        .service
        .authenticate_google(&payload.id_token, payload.nonce.as_deref())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    let now = Utc::now();
    let csrf_token = establish_session(&session, &authenticated.user, now)
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    // COM-02: If an anonymous cart cookie is present, merge/link atomically into the customer cart
    // and clear the anonymous cookie immediately so repeated logins never duplicate items.
    let had_anon_cookie = extract_cart_cookie(&headers);
    if let (Some(cart_service), Some(raw_anon_token)) =
        (state.cart_service.as_ref(), had_anon_cookie.as_deref())
        && let Err(err) = cart_service
            .merge_anonymous_cart_on_login(
                raw_anon_token,
                authenticated.user.id.into_inner(),
                now,
                request_id.clone(),
            )
            .await
    {
        tracing::error!(error = %err, "failed to merge anonymous cart during login");
        // Do not leave a newly minted valid session cookie behind when login returns 500.
        if let Err(revoke_err) = revoke_session(&session).await {
            tracing::error!(error = %revoke_err, "failed to revoke session after cart merge error");
        }
        return Err(ProblemDetails::internal_server_error()
            .with_request_id(request_id)
            .into_response());
    }

    let mut response = Json(MeResponse {
        user: UserDto::from(authenticated.user),
        profile: CustomerProfileDto::from(authenticated.profile),
        csrf_token,
    })
    .into_response();

    if had_anon_cookie.is_some()
        && let Ok(clear_cookie) =
            HeaderValue::from_str(&build_clear_cart_cookie_header(state.cookie_secure))
    {
        response
            .headers_mut()
            .append(header::SET_COOKIE, clear_cookie);
    }

    Ok(response)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "auth",
    responses(
        (status = 204, description = "Sessão encerrada"),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails)
    )
)]
pub async fn logout(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Response, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()))?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)?;

    revoke_session(&session)
        .await
        .map_err(|err| map_identity_error(err, request_id))?;

    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(clear_cookie) =
        HeaderValue::from_str(&build_clear_cart_cookie_header(state.cookie_secure))
    {
        response
            .headers_mut()
            .append(header::SET_COOKIE, clear_cookie);
    }

    Ok(response)
}

#[utoipa::path(
    get,
    path = "/api/v1/me",
    tag = "me",
    responses(
        (status = 200, description = "Usuário e perfil autenticados", body = MeResponse),
        (status = 401, description = "Não autenticado", body = ProblemDetails)
    )
)]
pub async fn get_me(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Json<MeResponse>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()))?;

    let (user, profile) = state
        .service
        .get_me(auth.user.id)
        .await
        .map_err(|err| map_identity_error(err, request_id))?;

    Ok(Json(MeResponse {
        user: UserDto::from(user),
        profile: CustomerProfileDto::from(profile),
        csrf_token: auth.csrf_token,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/me/addresses",
    tag = "me",
    responses(
        (status = 200, description = "Endereços do cliente autenticado", body = [AddressDto]),
        (status = 401, description = "Não autenticado", body = ProblemDetails)
    )
)]
pub async fn list_addresses(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
) -> Result<Json<Vec<AddressDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()))?;

    let addresses = state
        .service
        .list_addresses(auth.user.id)
        .await
        .map_err(|err| map_identity_error(err, request_id))?;

    Ok(Json(addresses.into_iter().map(AddressDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/me/addresses",
    tag = "me",
    request_body = UpsertAddressRequest,
    responses(
        (status = 201, description = "Endereço criado", body = AddressDto),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 429, description = "Limite de mutações excedido", body = ProblemDetails)
    )
)]
pub async fn create_address(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(payload): Json<UpsertAddressRequest>,
) -> Result<(StatusCode, Json<AddressDto>), Response> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    check_mutation_rate(&state, auth.user.id, request_id.clone())?;

    let input = parse_address_input(payload)
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    let created = state
        .service
        .create_address(auth.user.id, &input)
        .await
        .map_err(|err| map_identity_error(err, request_id).into_response())?;

    Ok((StatusCode::CREATED, Json(AddressDto::from(created))))
}

#[utoipa::path(
    patch,
    path = "/api/v1/me/addresses/{id}",
    tag = "me",
    params(("id" = Uuid, Path, description = "Identificador do endereço")),
    request_body = UpsertAddressRequest,
    responses(
        (status = 200, description = "Endereço atualizado", body = AddressDto),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Endereço não encontrado", body = ProblemDetails)
    )
)]
pub async fn update_address(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpsertAddressRequest>,
) -> Result<Json<AddressDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    check_mutation_rate(&state, auth.user.id, request_id.clone())?;

    let input = parse_address_input(payload)
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    let updated = state
        .service
        .update_address(auth.user.id, AddressId(id), &input)
        .await
        .map_err(|err| map_identity_error(err, request_id).into_response())?;

    Ok(Json(AddressDto::from(updated)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/addresses/{id}",
    tag = "me",
    params(("id" = Uuid, Path, description = "Identificador do endereço")),
    responses(
        (status = 204, description = "Endereço removido"),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Endereço não encontrado", body = ProblemDetails)
    )
)]
pub async fn delete_address(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Response> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    check_mutation_rate(&state, auth.user.id, request_id.clone())?;

    state
        .service
        .delete_address(auth.user.id, AddressId(id))
        .await
        .map_err(|err| map_identity_error(err, request_id).into_response())?;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListUsersQuery {
    /// Filtro de perfil: STAFF (ADMIN+MANAGER), ADMIN, MANAGER ou CUSTOMER
    pub role: Option<String>,
    /// Busca por nome ou e-mail (case-insensitive)
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    tag = "admin",
    params(ListUsersQuery),
    responses(
        (status = 200, description = "Lista filtrada e paginada de usuários (somente ADMIN)", body = [AdminUserDto]),
        (status = 400, description = "Filtro de perfil inválido", body = ProblemDetails),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão ADMIN", body = ProblemDetails)
    )
)]
pub async fn list_users(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<ListUsersQuery>,
) -> Result<Json<Vec<AdminUserDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()))?;

    let role = match query
        .role
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) if raw.eq_ignore_ascii_case("ALL") => None,
        Some(raw) => Some(
            UserRoleFilter::parse(raw)
                .map_err(|err| map_identity_error(err, request_id.clone()))?,
        ),
        None => None,
    };

    let users = state
        .service
        .list_users(
            auth.user.role,
            ListUsersFilter {
                role,
                query: query.q,
                limit: query.limit.unwrap_or(50),
                offset: query.offset.unwrap_or(0),
            },
        )
        .await
        .map_err(|err| map_identity_error(err, request_id))?;

    Ok(Json(users.into_iter().map(AdminUserDto::from).collect()))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/users/{id}/role",
    tag = "admin",
    params(("id" = Uuid, Path, description = "Identificador do usuário")),
    request_body = UpdateUserRoleRequest,
    responses(
        (status = 200, description = "Papel atualizado e sessões afetadas revogadas", body = UserDto),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão ADMIN ou CSRF inválido", body = ProblemDetails),
        (status = 404, description = "Usuário não encontrado", body = ProblemDetails),
        (status = 409, description = "Conflito de regra de negócio", body = ProblemDetails)
    )
)]
pub async fn update_user_role(
    State(state): State<IdentityHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(target_id): Path<Uuid>,
    Json(payload): Json<UpdateUserRoleRequest>,
) -> Result<Json<UserDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = validate_and_touch_session(&session, &state.repo, state.session_policy, Utc::now())
        .await
        .map_err(|err| map_identity_error(err, request_id.clone()).into_response())?;

    verify_csrf(&headers, &auth.csrf_token, &state.allowed_origins)
        .map_err(IntoResponse::into_response)?;

    check_mutation_rate(&state, auth.user.id, request_id.clone())?;

    let updated = state
        .service
        .update_user_role(
            auth.user.id,
            auth.user.role,
            UserId(target_id),
            payload.role,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_identity_error(err, request_id).into_response())?;

    Ok(Json(UserDto::from(updated)))
}

fn check_mutation_rate(
    state: &IdentityHttpState,
    user_id: UserId,
    request_id: Option<String>,
) -> Result<(), Response> {
    let key = format!("user:{}", user_id.into_inner());
    state
        .mutation_limiter
        .check(&key)
        .map_err(|retry_after| rate_limit_response(retry_after, request_id))
}

fn rate_limit_response(retry_after_secs: u64, request_id: Option<String>) -> Response {
    let mut response = ProblemDetails::too_many_requests("Rate limit exceeded. Try again shortly.")
        .with_request_id(request_id)
        .into_response();
    if let Ok(value) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

fn parse_address_input(payload: UpsertAddressRequest) -> Result<AddressInput, IdentityError> {
    AddressInput::new(
        payload.recipient_name,
        &payload.postal_code,
        payload.street,
        payload.number,
        payload.complement,
        payload.neighborhood,
        payload.city,
        &payload.state,
        payload.is_default,
    )
}

fn map_identity_error(err: IdentityError, request_id: Option<String>) -> ApiError {
    let problem = match err {
        IdentityError::InvalidInput(msg) => ProblemDetails::bad_request("VALIDATION_ERROR", msg),
        IdentityError::InvalidCredentials(_) => {
            ProblemDetails::unauthorized("Authentication required or credentials invalid.")
        }
        IdentityError::UserInactive => ProblemDetails::forbidden("Account is inactive."),
        IdentityError::Forbidden(_) => ProblemDetails::forbidden("Insufficient permissions."),
        IdentityError::NotFound(_) => ProblemDetails::not_found("Resource not found."),
        IdentityError::Conflict(msg) => ProblemDetails::conflict("CONFLICT", msg),
        IdentityError::Internal(internal) => {
            tracing::error!(error = %internal, "internal identity failure");
            ProblemDetails::internal_server_error()
        }
    };

    problem.with_request_id(request_id).into()
}

impl From<User> for UserDto {
    fn from(user: User) -> Self {
        Self {
            id: user.id.into_inner(),
            role: user.role,
            is_active: user.is_active,
            created_at: user.created_at,
        }
    }
}

impl From<CustomerProfile> for CustomerProfileDto {
    fn from(profile: CustomerProfile) -> Self {
        Self {
            id: profile.id.into_inner(),
            full_name: profile.full_name,
            contact_email: profile.contact_email,
            phone: profile.phone,
        }
    }
}

impl From<Address> for AddressDto {
    fn from(address: Address) -> Self {
        Self {
            id: address.id.into_inner(),
            recipient_name: address.recipient_name,
            postal_code: address.postal_code.as_str().to_string(),
            street: address.street,
            number: address.number,
            complement: address.complement,
            neighborhood: address.neighborhood,
            city: address.city,
            state: address.state.as_str().to_string(),
            is_default: address.is_default,
        }
    }
}

impl From<UserSummary> for AdminUserDto {
    fn from(summary: UserSummary) -> Self {
        Self {
            id: summary.id.into_inner(),
            role: summary.role,
            is_active: summary.is_active,
            full_name: summary.full_name,
            contact_email: summary.contact_email,
            created_at: summary.created_at,
        }
    }
}
