use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::catalog::{
    adapters::inbound::http::{
        CatalogHttpState, FamilyDto, GenusDto, KitComponentDto, ProductImageDto, SpeciesDto,
        TaxonomySearchQuery, map_catalog_error,
    },
    application::ports::PublicProductFilter,
    domain::{
        Product,
        money::Money,
        product::{ProductModality, TriStateFlag},
    },
};
use crate::inventory::domain::PublicAvailability;
use crate::shared::problem::{ApiError, ProblemDetails, extract_request_id};

/// Mandatory bare-root shipping notice shown on every public product response (LOG-01).
pub const BARE_ROOT_SHIPPING_NOTICE: &str =
    "Envio exclusivamente em raiz nua (sem vaso e sem substrato).";

pub fn catalog_public_routes(state: CatalogHttpState) -> Router {
    Router::new()
        .route("/products", get(list_public_products))
        .route("/products/{slug}", get(get_public_product_by_slug))
        .route("/taxonomy/families", get(list_public_families))
        .route("/taxonomy/genera", get(list_public_genera))
        .route("/taxonomy/species", get(list_public_species))
        .with_state(state)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct PublicProductListQuery {
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub cultivar: Option<String>,
    pub hybrid: Option<String>,
    pub variegation: Option<TriStateFlag>,
    pub cristation: Option<TriStateFlag>,
    pub modality: Option<ProductModality>,
    #[serde(default)]
    pub available_only: bool,
    pub q: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

/// Public storefront representation of an ACTIVE product.
/// Explicitly omits `cost_price` (ADR-006 / LOG-09) and exact stock counts (DOM-09).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PublicProductDto {
    pub id: Uuid,
    pub sku: String,
    pub slug: String,
    pub commercial_name: String,
    pub description: String,
    pub modality: ProductModality,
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
    pub price_regular: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_promo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promo_ends_at: Option<DateTime<Utc>>,
    pub effective_price: String,
    pub availability: PublicAvailability,
    pub shipping_notice: String,
    pub images: Vec<ProductImageDto>,
    pub kit_components: Vec<KitComponentDto>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PublicProductListResponse {
    pub items: Vec<PublicProductDto>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

#[utoipa::path(
    get,
    path = "/api/v1/products",
    tag = "catalog-public",
    params(PublicProductListQuery),
    responses(
        (status = 200, description = "Catálogo público paginado de produtos ativos", body = PublicProductListResponse),
        (status = 400, description = "Parâmetros de filtro inválidos", body = ProblemDetails)
    )
)]
pub async fn list_public_products(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    Query(query): Query<PublicProductListQuery>,
) -> Result<Json<PublicProductListResponse>, ApiError> {
    let request_id = extract_request_id(&headers);

    let filter = PublicProductFilter {
        family_id: query.family_id,
        genus_id: query.genus_id,
        species_id: query.species_id,
        cultivar: query.cultivar,
        hybrid: query.hybrid,
        variegation: query.variegation,
        cristation: query.cristation,
        modality: query.modality,
        available_only: query.available_only,
        query: query.q,
        page: query.page.unwrap_or(1).max(1),
        page_size: query.page_size.unwrap_or(24).clamp(1, 100),
    };

    let page = state
        .catalog_service
        .list_public_products(&filter)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?;

    let product_ids: Vec<Uuid> = page.items.iter().map(|p| p.id).collect();
    let availabilities = state
        .inventory_service
        .list_availabilities(&product_ids)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "failed to load public product availabilities");
            ProblemDetails::internal_server_error().with_request_id(request_id.clone())
        })?;

    let now = Utc::now();
    let items = page
        .items
        .into_iter()
        .map(|product| {
            let availability = availabilities
                .get(&product.id)
                .map(|snap| snap.public_availability)
                .unwrap_or(PublicAvailability::OutOfStock);
            to_public_product_dto(product, availability, now)
        })
        .collect();

    Ok(Json(PublicProductListResponse {
        items,
        total: page.total,
        page: page.page,
        page_size: page.page_size,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/products/{slug}",
    tag = "catalog-public",
    params(
        ("slug" = String, Path, description = "Slug público do produto ativo")
    ),
    responses(
        (status = 200, description = "Detalhes públicos do produto ativo", body = PublicProductDto),
        (status = 404, description = "Produto não encontrado ou não ativo", body = ProblemDetails)
    )
)]
pub async fn get_public_product_by_slug(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
) -> Result<Json<PublicProductDto>, ApiError> {
    let request_id = extract_request_id(&headers);

    let product = state
        .catalog_service
        .find_active_product_by_slug(&slug)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?
        .ok_or_else(|| {
            ProblemDetails::not_found("Product not found.").with_request_id(request_id.clone())
        })?;

    let availability = state
        .inventory_service
        .get_product_availability(product.id)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "failed to load public product availability");
            ProblemDetails::internal_server_error().with_request_id(request_id.clone())
        })?
        .map(|snap| snap.public_availability)
        .unwrap_or(PublicAvailability::OutOfStock);

    Ok(Json(to_public_product_dto(
        product,
        availability,
        Utc::now(),
    )))
}

#[utoipa::path(
    get,
    path = "/api/v1/taxonomy/families",
    tag = "catalog-public",
    responses(
        (status = 200, description = "Famílias botânicas para filtro público", body = [FamilyDto])
    )
)]
pub async fn list_public_families(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    Query(query): Query<TaxonomySearchQuery>,
) -> Result<Json<Vec<FamilyDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let families = state
        .catalog_service
        .list_families(query.q.as_deref())
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(families.into_iter().map(FamilyDto::from).collect()))
}

#[utoipa::path(
    get,
    path = "/api/v1/taxonomy/genera",
    tag = "catalog-public",
    responses(
        (status = 200, description = "Gêneros botânicos para filtro público", body = [GenusDto])
    )
)]
pub async fn list_public_genera(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    Query(query): Query<TaxonomySearchQuery>,
) -> Result<Json<Vec<GenusDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let genera = state
        .catalog_service
        .list_genera(query.family_id, query.q.as_deref())
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(genera.into_iter().map(GenusDto::from).collect()))
}

#[utoipa::path(
    get,
    path = "/api/v1/taxonomy/species",
    tag = "catalog-public",
    responses(
        (status = 200, description = "Espécies botânicas para filtro público", body = [SpeciesDto])
    )
)]
pub async fn list_public_species(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    Query(query): Query<TaxonomySearchQuery>,
) -> Result<Json<Vec<SpeciesDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let species = state
        .catalog_service
        .list_species(query.genus_id, query.q.as_deref())
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(species.into_iter().map(SpeciesDto::from).collect()))
}

pub fn to_public_product_dto(
    product: Product,
    availability: PublicAvailability,
    now: DateTime<Utc>,
) -> PublicProductDto {
    let regular = product
        .price
        .regular
        .map(Money::to_brl_string)
        .unwrap_or_else(|| "0.00".to_string());
    let promo_active = product.price.is_promo_active(now);
    let price_promo = if promo_active {
        product.price.promo.map(Money::to_brl_string)
    } else {
        None
    };
    let promo_ends_at = if promo_active {
        product.price.promo_ends_at
    } else {
        None
    };
    let effective_price = product
        .price
        .effective_price(now)
        .map(Money::to_brl_string)
        .unwrap_or_else(|| regular.clone());

    PublicProductDto {
        id: product.id,
        sku: product.sku.as_str().to_string(),
        slug: product.slug.as_str().to_string(),
        commercial_name: product.commercial_name,
        description: product.description,
        modality: product.modality,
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
        price_regular: regular,
        price_promo,
        promo_ends_at,
        effective_price,
        availability,
        shipping_notice: BARE_ROOT_SHIPPING_NOTICE.to_string(),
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
    }
}
