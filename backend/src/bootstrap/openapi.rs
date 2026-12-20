use utoipa::OpenApi;

use crate::bootstrap::{self, HealthResponse};
use crate::identity::{
    adapters::inbound::http::{
        self as identity_http, AddressDto, AdminUserDto, AuthConfigResponse, CustomerProfileDto,
        GoogleLoginRequest, MeResponse, UpdateUserRoleRequest, UpsertAddressRequest, UserDto,
    },
    domain::Role,
};
use crate::shared::problem::ProblemDetails;

#[derive(OpenApi)]
#[openapi(
    version = "3.1.0",
    info(
        title = "Ibaretama API",
        description = "API REST v1 do e-commerce de loja única Ibaretama.",
        version = "0.1.0"
    ),
    paths(
        bootstrap::health_live,
        bootstrap::health_ready,
        identity_http::auth_config,
        identity_http::login_with_google,
        identity_http::logout,
        identity_http::get_me,
        identity_http::list_addresses,
        identity_http::create_address,
        identity_http::update_address,
        identity_http::delete_address,
        identity_http::list_users,
        identity_http::update_user_role,
    ),
    components(
        schemas(
            HealthResponse,
            ProblemDetails,
            Role,
            AuthConfigResponse,
            GoogleLoginRequest,
            UserDto,
            CustomerProfileDto,
            MeResponse,
            UpsertAddressRequest,
            AddressDto,
            AdminUserDto,
            UpdateUserRoleRequest,
        )
    ),
    tags(
        (name = "health", description = "Verificações de vitalidade e prontidão"),
        (name = "auth", description = "Autenticação Google Identity Services e sessão"),
        (name = "me", description = "Perfil e endereços do cliente autenticado"),
        (name = "admin", description = "Gestão administrativa protegida por RBAC")
    )
)]
pub struct ApiDoc;
