use std::str::FromStr;
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::{
    adapters::outbound::{
        local_image_storage::LocalImageStorage, pg_repository::PgCatalogRepository,
        pg_stand_repository::PgStandRepository,
    },
    application::{
        CatalogService,
        ports::{
            AdminProductFilter, CreateProductCommand, KitComponentInput, UpdateProductCommand,
        },
        stand_service::StandService,
    },
    domain::{
        CatalogError, Family, Genus, KitComponent, Product, ProductImage, Species,
        money::{Money, ProductPrice},
        product::{
            ImageRepresentationKind, ProductModality, ProductStatus, Sku, Slug, TriStateFlag,
        },
    },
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
use crate::inventory::{
    adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    domain::StockBalance,
};
use crate::shared::{
    problem::{ApiError, ProblemDetails, extract_request_id},
    rate_limit::FixedWindowRateLimiter,
};

#[derive(Clone)]
pub struct CatalogHttpState {
    pub identity_repo: PgIdentityRepository,
    pub catalog_service: CatalogService<PgCatalogRepository>,
    pub stand_service: StandService<PgStandRepository, PgInventoryRepository>,
    pub inventory_service: InventoryService<PgInventoryRepository>,
    pub image_storage: LocalImageStorage,
    pub allowed_origins: Vec<String>,
    pub session_policy: SessionPolicy,
    pub mutation_limiter: FixedWindowRateLimiter,
}

impl CatalogHttpState {
    pub fn new(
        identity_repo: PgIdentityRepository,
        catalog_repo: PgCatalogRepository,
        stand_repo: PgStandRepository,
        inventory_repo: PgInventoryRepository,
        image_storage: LocalImageStorage,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            identity_repo,
            catalog_service: CatalogService::new(catalog_repo),
            stand_service: StandService::new(stand_repo, inventory_repo.clone()),
            inventory_service: InventoryService::new(inventory_repo),
            image_storage,
            allowed_origins,
            session_policy: SessionPolicy::default(),
            mutation_limiter: FixedWindowRateLimiter::new(30, Duration::from_secs(60)),
        }
    }
}

pub fn catalog_admin_routes(state: CatalogHttpState) -> Router {
    Router::new()
        .route(
            "/admin/taxonomy/families",
            get(list_families).post(upsert_family),
        )
        .route(
            "/admin/taxonomy/genera",
            get(list_genera).post(upsert_genus),
        )
        .route(
            "/admin/taxonomy/species",
            get(list_species).post(upsert_species),
        )
        .route(
            "/admin/products",
            get(list_admin_products).post(create_product),
        )
        .route(
            "/admin/products/{id}",
            get(get_admin_product)
                .patch(update_product)
                .delete(delete_draft_product),
        )
        .route("/admin/products/{id}/activate", post(activate_product))
        .route("/admin/products/{id}/deactivate", post(deactivate_product))
        .route("/admin/products/{id}/archive", post(archive_product))
        .route(
            "/admin/products/{id}/kit-components",
            put(set_kit_components),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize)]
pub struct TaxonomySearchQuery {
    pub q: Option<String>,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpsertFamilyRequest {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpsertGenusRequest {
    pub family_id: Uuid,
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpsertSpeciesRequest {
    pub genus_id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FamilyDto {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct GenusDto {
    pub id: Uuid,
    pub family_id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpeciesDto {
    pub id: Uuid,
    pub genus_id: Uuid,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct AdminProductListQuery {
    pub status: Option<String>,
    pub modality: Option<String>,
    pub q: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProductRequest {
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    #[serde(default)]
    pub description: String,
    pub modality: ProductModality,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub cultivar: Option<String>,
    pub hybrid: Option<String>,
    #[serde(default = "default_tri_state")]
    pub variegation: TriStateFlag,
    #[serde(default = "default_tri_state")]
    pub cristation: TriStateFlag,
    pub light_care: Option<String>,
    pub watering_care: Option<String>,
    /// Decimal string in BRL (e.g. "49.90").
    pub price_regular: Option<String>,
    /// Decimal string in BRL, strictly lower than price_regular.
    pub price_promo: Option<String>,
    pub promo_starts_at: Option<DateTime<Utc>>,
    pub promo_ends_at: Option<DateTime<Utc>>,
    /// Internal cost in BRL — strictly ADMIN-only (ADR-006 / LOG-09).
    pub cost_price: Option<String>,
    pub weight_grams: Option<i32>,
    pub length_cm: Option<String>,
    pub width_cm: Option<String>,
    pub height_cm: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProductRequest {
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    #[serde(default)]
    pub description: String,
    pub modality: ProductModality,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub cultivar: Option<String>,
    pub hybrid: Option<String>,
    #[serde(default = "default_tri_state")]
    pub variegation: TriStateFlag,
    #[serde(default = "default_tri_state")]
    pub cristation: TriStateFlag,
    pub light_care: Option<String>,
    pub watering_care: Option<String>,
    pub price_regular: Option<String>,
    pub price_promo: Option<String>,
    pub promo_starts_at: Option<DateTime<Utc>>,
    pub promo_ends_at: Option<DateTime<Utc>>,
    /// Present only when ADMIN intentionally sets or clears internal cost.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    #[schema(value_type = Option<String>)]
    pub cost_price: Option<Option<String>>,
    pub weight_grams: Option<i32>,
    pub length_cm: Option<String>,
    pub width_cm: Option<String>,
    pub height_cm: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct KitComponentItemRequest {
    pub component_id: Uuid,
    pub quantity: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetKitComponentsRequest {
    pub components: Vec<KitComponentItemRequest>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ProductImageDto {
    pub id: Uuid,
    pub storage_key: Uuid,
    pub position: i32,
    pub is_primary: bool,
    pub representation_kind: ImageRepresentationKind,
    pub alt_text: String,
    pub width_px: i32,
    pub height_px: i32,
    pub url_300: String,
    pub url_800: String,
    pub url_1600: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct KitComponentDto {
    pub component_id: Uuid,
    pub component_sku: String,
    pub component_name: String,
    pub component_modality: ProductModality,
    pub quantity: i32,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdminProductDto {
    pub id: Uuid,
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    pub description: String,
    pub modality: ProductModality,
    pub status: ProductStatus,
    pub has_ever_been_activated: bool,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub family_name: Option<String>,
    pub genus_name: Option<String>,
    pub species_name: Option<String>,
    pub cultivar: Option<String>,
    pub hybrid: Option<String>,
    pub variegation: TriStateFlag,
    pub cristation: TriStateFlag,
    pub light_care: Option<String>,
    pub watering_care: Option<String>,
    pub currency: String,
    pub price_regular: Option<String>,
    pub price_promo: Option<String>,
    pub effective_price: Option<String>,
    pub promo_starts_at: Option<DateTime<Utc>>,
    pub promo_ends_at: Option<DateTime<Utc>>,
    /// Included exclusively for ADMIN users; completely omitted for MANAGER (ADR-006 / LOG-09).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_price: Option<String>,
    pub weight_grams: Option<i32>,
    pub length_cm: Option<String>,
    pub width_cm: Option<String>,
    pub height_cm: Option<String>,
    pub stock_balance: Option<StockBalance>,
    pub available_qty: i32,
    pub images: Vec<ProductImageDto>,
    pub kit_components: Vec<KitComponentDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdminProductListResponse {
    pub items: Vec<AdminProductDto>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

fn default_tri_state() -> TriStateFlag {
    TriStateFlag::Unknown
}

fn deserialize_double_option<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/taxonomy/families",
    tag = "catalog-admin",
    responses(
        (status = 200, description = "Famílias botânicas cadastradas", body = [FamilyDto]),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão", body = ProblemDetails)
    )
)]
pub async fn list_families(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<TaxonomySearchQuery>,
) -> Result<Json<Vec<FamilyDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff(&state, &session, request_id.clone()).await?;

    let families = state
        .catalog_service
        .list_families(query.q.as_deref())
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(families.into_iter().map(FamilyDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/taxonomy/families",
    tag = "catalog-admin",
    request_body = UpsertFamilyRequest,
    responses(
        (status = 200, description = "Família criada ou reutilizada", body = FamilyDto),
        (status = 400, description = "Nome inválido", body = ProblemDetails)
    )
)]
pub async fn upsert_family(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(payload): Json<UpsertFamilyRequest>,
) -> Result<Json<FamilyDto>, Response> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let fam = state
        .catalog_service
        .upsert_family(&payload.name)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(FamilyDto::from(fam)))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/taxonomy/genera",
    tag = "catalog-admin",
    responses(
        (status = 200, description = "Gêneros botânicos cadastrados", body = [GenusDto])
    )
)]
pub async fn list_genera(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<TaxonomySearchQuery>,
) -> Result<Json<Vec<GenusDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff(&state, &session, request_id.clone()).await?;

    let genera = state
        .catalog_service
        .list_genera(query.family_id, query.q.as_deref())
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(genera.into_iter().map(GenusDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/taxonomy/genera",
    tag = "catalog-admin",
    request_body = UpsertGenusRequest,
    responses(
        (status = 200, description = "Gênero criado ou reutilizado", body = GenusDto)
    )
)]
pub async fn upsert_genus(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(payload): Json<UpsertGenusRequest>,
) -> Result<Json<GenusDto>, Response> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let genus = state
        .catalog_service
        .upsert_genus(payload.family_id, &payload.name)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(GenusDto::from(genus)))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/taxonomy/species",
    tag = "catalog-admin",
    responses(
        (status = 200, description = "Espécies botânicas cadastradas", body = [SpeciesDto])
    )
)]
pub async fn list_species(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<TaxonomySearchQuery>,
) -> Result<Json<Vec<SpeciesDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff(&state, &session, request_id.clone()).await?;

    let species = state
        .catalog_service
        .list_species(query.genus_id, query.q.as_deref())
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(species.into_iter().map(SpeciesDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/taxonomy/species",
    tag = "catalog-admin",
    request_body = UpsertSpeciesRequest,
    responses(
        (status = 200, description = "Espécie criada ou reutilizada", body = SpeciesDto)
    )
)]
pub async fn upsert_species(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(payload): Json<UpsertSpeciesRequest>,
) -> Result<Json<SpeciesDto>, Response> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let species = state
        .catalog_service
        .upsert_species(payload.genus_id, &payload.name)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(SpeciesDto::from(species)))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/products",
    tag = "catalog-admin",
    responses(
        (status = 200, description = "Listagem administrativa de produtos", body = AdminProductListResponse)
    )
)]
pub async fn list_admin_products(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<AdminProductListQuery>,
) -> Result<Json<AdminProductListResponse>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff(&state, &session, request_id.clone()).await?;

    let status = query
        .status
        .as_deref()
        .map(ProductStatus::parse)
        .transpose()
        .map_err(|err| map_catalog_error(err, request_id.clone()))?;
    let modality = query
        .modality
        .as_deref()
        .map(ProductModality::parse)
        .transpose()
        .map_err(|err| map_catalog_error(err, request_id.clone()))?;

    let filter = AdminProductFilter {
        status,
        modality,
        query: query.q,
        page: query.page.unwrap_or(1),
        page_size: query.page_size.unwrap_or(24),
    };

    let page = state
        .catalog_service
        .list_admin_products(&filter)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?;

    let ids: Vec<Uuid> = page.items.iter().map(|p| p.id).collect();
    let avail_map = state
        .inventory_service
        .list_availabilities(&ids)
        .await
        .map_err(|err| {
            map_catalog_error(CatalogError::Internal(err.to_string()), request_id.clone())
        })?;

    let now = Utc::now();
    let mut dtos = Vec::with_capacity(page.items.len());
    for prod in page.items {
        let balance = if prod.modality == ProductModality::Kit {
            None
        } else {
            state
                .inventory_service
                .get_single_balance(prod.id)
                .await
                .map_err(|err| {
                    map_catalog_error(CatalogError::Internal(err.to_string()), request_id.clone())
                })?
        };
        let available_qty = avail_map.get(&prod.id).map_or(0, |s| s.available_qty);
        dtos.push(to_admin_product_dto(
            prod,
            auth.user.role,
            balance,
            available_qty,
            now,
        ));
    }

    Ok(Json(AdminProductListResponse {
        items: dtos,
        total: page.total,
        page: page.page,
        page_size: page.page_size,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/products/{id}",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do produto")),
    responses(
        (status = 200, description = "Detalhes administrativos do produto", body = AdminProductDto),
        (status = 404, description = "Produto não encontrado", body = ProblemDetails)
    )
)]
pub async fn get_admin_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminProductDto>, ApiError> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff(&state, &session, request_id.clone()).await?;

    let product = state
        .catalog_service
        .find_product_by_id(id)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?
        .ok_or_else(|| {
            ProblemDetails::not_found("Product not found.").with_request_id(request_id.clone())
        })?;

    let dto = build_single_admin_dto(&state, product, auth.user.role, request_id).await?;
    Ok(Json(dto))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/products",
    tag = "catalog-admin",
    request_body = CreateProductRequest,
    responses(
        (status = 201, description = "Produto rascunho criado", body = AdminProductDto),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 403, description = "Sem permissão (ex.: MANAGER informando cost_price)", body = ProblemDetails),
        (status = 409, description = "SKU ou slug duplicado", body = ProblemDetails)
    )
)]
pub async fn create_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(payload): Json<CreateProductRequest>,
) -> Result<(StatusCode, Json<AdminProductDto>), Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let cmd = parse_create_cmd(payload)
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let created = state
        .catalog_service
        .create_product(
            auth.user.id.into_inner(),
            auth.user.role,
            &cmd,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let dto = build_single_admin_dto(&state, created, auth.user.role, request_id)
        .await
        .map_err(IntoResponse::into_response)?;

    Ok((StatusCode::CREATED, Json(dto)))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/products/{id}",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do produto")),
    request_body = UpdateProductRequest,
    responses(
        (status = 200, description = "Produto atualizado", body = AdminProductDto),
        (status = 403, description = "Sem permissão (ex.: MANAGER alterando cost_price)", body = ProblemDetails),
        (status = 409, description = "Conflito de imutabilidade ou duplicidade", body = ProblemDetails)
    )
)]
pub async fn update_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpdateProductRequest>,
) -> Result<Json<AdminProductDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let cmd = parse_update_cmd(payload)
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let updated = state
        .catalog_service
        .update_product(
            auth.user.id.into_inner(),
            auth.user.role,
            id,
            &cmd,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let dto = build_single_admin_dto(&state, updated, auth.user.role, request_id)
        .await
        .map_err(IntoResponse::into_response)?;

    Ok(Json(dto))
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/products/{id}",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do produto")),
    responses(
        (status = 204, description = "Rascunho nunca ativado removido"),
        (status = 409, description = "Produto já ativado ou referenciado", body = ProblemDetails)
    )
)]
pub async fn delete_draft_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    state
        .catalog_service
        .delete_draft_product(auth.user.role, id)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/products/{id}/activate",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do produto")),
    responses(
        (status = 200, description = "Produto ativado", body = AdminProductDto),
        (status = 400, description = "Requisitos de comercialização não atendidos", body = ProblemDetails),
        (status = 409, description = "Transição de estado inválida", body = ProblemDetails)
    )
)]
pub async fn activate_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminProductDto>, Response> {
    transition_status_handler(state, headers, session, id, ProductStatus::Active).await
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/products/{id}/deactivate",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do produto")),
    responses(
        (status = 200, description = "Produto inativado", body = AdminProductDto)
    )
)]
pub async fn deactivate_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminProductDto>, Response> {
    transition_status_handler(state, headers, session, id, ProductStatus::Inactive).await
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/products/{id}/archive",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do produto")),
    responses(
        (status = 200, description = "Produto arquivado definitivamente", body = AdminProductDto)
    )
)]
pub async fn archive_product(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminProductDto>, Response> {
    transition_status_handler(state, headers, session, id, ProductStatus::Archived).await
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/products/{id}/kit-components",
    tag = "catalog-admin",
    params(("id" = Uuid, Path, description = "Identificador do kit")),
    request_body = SetKitComponentsRequest,
    responses(
        (status = 200, description = "Composição do kit atualizada", body = AdminProductDto),
        (status = 400, description = "Composição inválida (ex.: kit aninhado ou < 2 unidades)", body = ProblemDetails)
    )
)]
pub async fn set_kit_components(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(id): Path<Uuid>,
    Json(payload): Json<SetKitComponentsRequest>,
) -> Result<Json<AdminProductDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let inputs: Vec<KitComponentInput> = payload
        .components
        .into_iter()
        .map(|c| KitComponentInput {
            component_id: c.component_id,
            quantity: c.quantity,
        })
        .collect();

    let updated = state
        .catalog_service
        .set_kit_components(auth.user.role, id, &inputs)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let dto = build_single_admin_dto(&state, updated, auth.user.role, request_id)
        .await
        .map_err(IntoResponse::into_response)?;

    Ok(Json(dto))
}

async fn transition_status_handler(
    state: CatalogHttpState,
    headers: HeaderMap,
    session: Session,
    id: Uuid,
    target: ProductStatus,
) -> Result<Json<AdminProductDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let updated = state
        .catalog_service
        .transition_product_status(
            auth.user.id.into_inner(),
            auth.user.role,
            id,
            target,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let dto = build_single_admin_dto(&state, updated, auth.user.role, request_id)
        .await
        .map_err(IntoResponse::into_response)?;

    Ok(Json(dto))
}

pub(crate) async fn require_staff(
    state: &CatalogHttpState,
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

pub(crate) async fn require_staff_mutation(
    state: &CatalogHttpState,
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

async fn build_single_admin_dto(
    state: &CatalogHttpState,
    product: Product,
    viewer_role: Role,
    request_id: Option<String>,
) -> Result<AdminProductDto, ApiError> {
    let balance = if product.modality == ProductModality::Kit {
        None
    } else {
        state
            .inventory_service
            .get_single_balance(product.id)
            .await
            .map_err(|err| {
                map_catalog_error(CatalogError::Internal(err.to_string()), request_id.clone())
            })?
    };

    let available_qty = state
        .inventory_service
        .get_product_availability(product.id)
        .await
        .map_err(|err| map_catalog_error(CatalogError::Internal(err.to_string()), request_id))?
        .map_or(0, |s| s.available_qty);

    Ok(to_admin_product_dto(
        product,
        viewer_role,
        balance,
        available_qty,
        Utc::now(),
    ))
}

fn to_admin_product_dto(
    product: Product,
    viewer_role: Role,
    stock_balance: Option<StockBalance>,
    available_qty: i32,
    now: DateTime<Utc>,
) -> AdminProductDto {
    // ADR-006 / LOG-09: strictly withhold internal cost from MANAGER.
    let cost_price = if viewer_role == Role::Admin {
        product.cost_price.map(Money::to_brl_string)
    } else {
        None
    };

    AdminProductDto {
        id: product.id,
        sku: product.sku.as_str().to_string(),
        slug: product.slug.as_str().to_string(),
        commercial_name: product.commercial_name,
        description: product.description,
        modality: product.modality,
        status: product.status,
        has_ever_been_activated: product.has_ever_been_activated,
        family_id: product.family_id,
        genus_id: product.genus_id,
        species_id: product.species_id,
        family_name: product.family_name,
        genus_name: product.genus_name,
        species_name: product.species_name,
        cultivar: product.cultivar,
        hybrid: product.hybrid,
        variegation: product.variegation,
        cristation: product.cristation,
        light_care: product.light_care,
        watering_care: product.watering_care,
        currency: "BRL".to_string(),
        price_regular: product.price.regular.map(Money::to_brl_string),
        price_promo: product.price.promo.map(Money::to_brl_string),
        effective_price: product.price.effective_price(now).map(Money::to_brl_string),
        promo_starts_at: product.price.promo_starts_at,
        promo_ends_at: product.price.promo_ends_at,
        cost_price,
        weight_grams: product.weight_grams,
        length_cm: product.length_cm.map(|d| format!("{d:.2}")),
        width_cm: product.width_cm.map(|d| format!("{d:.2}")),
        height_cm: product.height_cm.map(|d| format!("{d:.2}")),
        stock_balance,
        available_qty,
        images: product
            .images
            .into_iter()
            .map(ProductImageDto::from)
            .collect(),
        kit_components: product
            .kit_components
            .into_iter()
            .map(KitComponentDto::from)
            .collect(),
        created_at: product.created_at,
        updated_at: product.updated_at,
    }
}

fn parse_create_cmd(req: CreateProductRequest) -> Result<CreateProductCommand, CatalogError> {
    let price = ProductPrice {
        regular: req
            .price_regular
            .as_deref()
            .map(Money::parse_positive)
            .transpose()?,
        promo: req
            .price_promo
            .as_deref()
            .map(Money::parse_positive)
            .transpose()?,
        promo_starts_at: req.promo_starts_at,
        promo_ends_at: req.promo_ends_at,
    };
    let cost_price = req
        .cost_price
        .as_deref()
        .map(Money::parse_non_negative)
        .transpose()?;

    Ok(CreateProductCommand {
        sku: Sku::parse(&req.sku)?,
        slug: Slug::parse(&req.slug)?,
        commercial_name: req.commercial_name,
        description: req.description,
        modality: req.modality,
        family_id: req.family_id,
        genus_id: req.genus_id,
        species_id: req.species_id,
        cultivar: req.cultivar,
        hybrid: req.hybrid,
        variegation: req.variegation,
        cristation: req.cristation,
        light_care: req.light_care,
        watering_care: req.watering_care,
        price,
        cost_price,
        weight_grams: req.weight_grams,
        length_cm: parse_opt_dim(req.length_cm.as_deref(), "length_cm")?,
        width_cm: parse_opt_dim(req.width_cm.as_deref(), "width_cm")?,
        height_cm: parse_opt_dim(req.height_cm.as_deref(), "height_cm")?,
    })
}

fn parse_update_cmd(req: UpdateProductRequest) -> Result<UpdateProductCommand, CatalogError> {
    let price = ProductPrice {
        regular: req
            .price_regular
            .as_deref()
            .map(Money::parse_positive)
            .transpose()?,
        promo: req
            .price_promo
            .as_deref()
            .map(Money::parse_positive)
            .transpose()?,
        promo_starts_at: req.promo_starts_at,
        promo_ends_at: req.promo_ends_at,
    };

    let cost_price_update = match req.cost_price {
        None => None,
        Some(None) => Some(None),
        Some(Some(raw)) => Some(Some(Money::parse_non_negative(&raw)?)),
    };

    Ok(UpdateProductCommand {
        sku: Sku::parse(&req.sku)?,
        slug: Slug::parse(&req.slug)?,
        commercial_name: req.commercial_name,
        description: req.description,
        modality: req.modality,
        family_id: req.family_id,
        genus_id: req.genus_id,
        species_id: req.species_id,
        cultivar: req.cultivar,
        hybrid: req.hybrid,
        variegation: req.variegation,
        cristation: req.cristation,
        light_care: req.light_care,
        watering_care: req.watering_care,
        price,
        cost_price_update,
        weight_grams: req.weight_grams,
        length_cm: parse_opt_dim(req.length_cm.as_deref(), "length_cm")?,
        width_cm: parse_opt_dim(req.width_cm.as_deref(), "width_cm")?,
        height_cm: parse_opt_dim(req.height_cm.as_deref(), "height_cm")?,
    })
}

fn parse_opt_dim(raw: Option<&str>, field: &str) -> Result<Option<Decimal>, CatalogError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let d = Decimal::from_str(s)
        .map_err(|_| CatalogError::InvalidInput(format!("invalid decimal for {field}: '{s}'")))?;
    if d <= Decimal::ZERO {
        return Err(CatalogError::InvalidInput(format!(
            "{field} must be greater than zero"
        )));
    }
    Ok(Some(d))
}

pub fn map_catalog_error(err: CatalogError, request_id: Option<String>) -> ApiError {
    let problem = match err {
        CatalogError::InvalidInput(msg) => ProblemDetails::bad_request("VALIDATION_ERROR", msg),
        CatalogError::NotFound(_) => ProblemDetails::not_found("Catalog resource not found."),
        CatalogError::Conflict(msg) => ProblemDetails::conflict("CONFLICT", msg),
        CatalogError::Forbidden(_) => ProblemDetails::forbidden("Insufficient permissions."),
        CatalogError::Internal(internal) => {
            tracing::error!(error = %internal, "internal catalog failure");
            ProblemDetails::internal_server_error()
        }
    };
    problem.with_request_id(request_id).into()
}

impl From<Family> for FamilyDto {
    fn from(f: Family) -> Self {
        Self {
            id: f.id,
            name: f.name,
        }
    }
}

impl From<Genus> for GenusDto {
    fn from(g: Genus) -> Self {
        Self {
            id: g.id,
            family_id: g.family_id,
            name: g.name,
        }
    }
}

impl From<Species> for SpeciesDto {
    fn from(s: Species) -> Self {
        Self {
            id: s.id,
            genus_id: s.genus_id,
            name: s.name,
        }
    }
}

impl From<ProductImage> for ProductImageDto {
    fn from(img: ProductImage) -> Self {
        let key = img.storage_key;
        Self {
            id: img.id,
            storage_key: key,
            position: img.position,
            is_primary: img.is_primary,
            representation_kind: img.representation_kind,
            alt_text: img.alt_text,
            width_px: img.width_px,
            height_px: img.height_px,
            url_300: format!("/media/images/{key}/300.webp"),
            url_800: format!("/media/images/{key}/800.webp"),
            url_1600: format!("/media/images/{key}/1600.webp"),
        }
    }
}

impl From<KitComponent> for KitComponentDto {
    fn from(c: KitComponent) -> Self {
        Self {
            component_id: c.component_id,
            component_sku: c.component_sku,
            component_name: c.component_name,
            component_modality: c.component_modality,
            quantity: c.quantity,
        }
    }
}
