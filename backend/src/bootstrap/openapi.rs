use utoipa::OpenApi;

use crate::bootstrap::{self, HealthResponse};
use crate::catalog::{
    adapters::inbound::{
        http::{
            self as catalog_http, AdminProductDto, AdminProductListResponse, CreateProductRequest,
            FamilyDto, GenusDto, KitComponentDto, KitComponentItemRequest, ProductImageDto,
            SetKitComponentsRequest, SpeciesDto, UpdateProductRequest, UpsertFamilyRequest,
            UpsertGenusRequest, UpsertSpeciesRequest,
        },
        images_http::{self as catalog_images_http, ReorderProductImagesRequest},
        public_http::{self as catalog_public_http, PublicProductDto, PublicProductListResponse},
    },
    domain::product::{ImageRepresentationKind, ProductModality, ProductStatus, TriStateFlag},
};
use crate::identity::{
    adapters::inbound::http::{
        self as identity_http, AddressDto, AdminUserDto, AuthConfigResponse, CustomerProfileDto,
        GoogleLoginRequest, MeResponse, UpdateUserRoleRequest, UpsertAddressRequest, UserDto,
    },
    domain::Role,
};
use crate::inventory::{
    adapters::inbound::http::{self as inventory_http, InitialEntryRequest, InitialEntryResponse},
    domain::{PublicAvailability, StockBalance},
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
        catalog_http::list_families,
        catalog_http::upsert_family,
        catalog_http::list_genera,
        catalog_http::upsert_genus,
        catalog_http::list_species,
        catalog_http::upsert_species,
        catalog_http::list_admin_products,
        catalog_http::get_admin_product,
        catalog_http::create_product,
        catalog_http::update_product,
        catalog_http::delete_draft_product,
        catalog_http::activate_product,
        catalog_http::deactivate_product,
        catalog_http::archive_product,
        catalog_http::set_kit_components,
        catalog_images_http::upload_product_image,
        catalog_images_http::replace_product_image,
        catalog_images_http::reorder_product_images,
        catalog_images_http::delete_product_image,
        catalog_images_http::serve_media_image,
        catalog_public_http::list_public_products,
        catalog_public_http::get_public_product_by_slug,
        catalog_public_http::list_public_families,
        catalog_public_http::list_public_genera,
        catalog_public_http::list_public_species,
        inventory_http::register_initial_entry,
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
            ProductModality,
            ProductStatus,
            TriStateFlag,
            ImageRepresentationKind,
            PublicAvailability,
            StockBalance,
            FamilyDto,
            GenusDto,
            SpeciesDto,
            UpsertFamilyRequest,
            UpsertGenusRequest,
            UpsertSpeciesRequest,
            CreateProductRequest,
            UpdateProductRequest,
            KitComponentItemRequest,
            SetKitComponentsRequest,
            ProductImageDto,
            ReorderProductImagesRequest,
            KitComponentDto,
            AdminProductDto,
            AdminProductListResponse,
            PublicProductDto,
            PublicProductListResponse,
            InitialEntryRequest,
            InitialEntryResponse,
        )
    ),
    tags(
        (name = "health", description = "Verificações de vitalidade e prontidão"),
        (name = "auth", description = "Autenticação Google Identity Services e sessão"),
        (name = "me", description = "Perfil e endereços do cliente autenticado"),
        (name = "admin", description = "Gestão administrativa protegida por RBAC"),
        (name = "catalog-admin", description = "Administração de taxonomia, produtos e kits"),
        (name = "catalog-public", description = "Catálogo público de produtos ativos e filtros botânicos"),
        (name = "media", description = "Entrega pública imutável de variantes WebP"),
        (name = "inventory", description = "Operações de estoque auditadas")
    )
)]
pub struct ApiDoc;
