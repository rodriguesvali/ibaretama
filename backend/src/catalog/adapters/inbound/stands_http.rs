use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::{
    adapters::inbound::{
        http::{CatalogHttpState, map_catalog_error, require_staff, require_staff_mutation},
        images_http::MULTIPART_UPLOAD_LIMIT_BYTES,
        public_http::{PublicProductDto, to_public_product_dto},
    },
    application::{
        image_storage::{ImageStorage, MAX_IMAGE_UPLOAD_BYTES},
        stand_service::{CreateStandCommand, DuplicateStandCommand, UpdateStandCommand},
    },
    domain::{
        product::{ProductStatus, Slug},
        stand::{Stand, StandItem, StandStatus},
    },
};
use crate::inventory::domain::PublicAvailability;
use crate::shared::problem::{ApiError, ProblemDetails, extract_request_id};

pub fn stands_admin_routes(state: CatalogHttpState) -> Router {
    let cover_upload = Router::new()
        .route("/admin/stands/{id}/cover", post(upload_stand_cover))
        .layer(DefaultBodyLimit::max(MULTIPART_UPLOAD_LIMIT_BYTES));

    Router::new()
        .merge(cover_upload)
        .route("/admin/stands", get(list_admin_stands).post(create_stand))
        .route(
            "/admin/stands/{id}",
            get(get_admin_stand)
                .patch(update_stand)
                .delete(delete_draft_stand),
        )
        .route("/admin/stands/{id}/items", put(set_stand_items))
        .route("/admin/stands/{id}/publish", post(publish_stand))
        .route("/admin/stands/{id}/suspend", post(suspend_stand))
        .route("/admin/stands/{id}/close", post(close_stand))
        .route("/admin/stands/{id}/duplicate", post(duplicate_stand))
        .with_state(state)
}

pub fn stands_public_routes(state: CatalogHttpState) -> Router {
    Router::new()
        .route("/stands", get(list_public_stands))
        .route("/stands/{slug}", get(get_public_stand_by_slug))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
pub struct AdminStandListQuery {
    pub status: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateStandRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub slug: String,
    pub youtube_url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateStandRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub slug: String,
    pub youtube_url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetStandItemsRequest {
    pub product_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DuplicateStandRequest {
    pub slug: String,
    pub title: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdminStandItemDto {
    pub product_id: Uuid,
    pub position: i32,
    pub product_status: ProductStatus,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AdminStandDto {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub slug: String,
    pub status: StandStatus,
    pub has_ever_been_published: bool,
    pub cover_storage_key: Option<Uuid>,
    pub cover_url_300: Option<String>,
    pub cover_url_800: Option<String>,
    pub cover_url_1600: Option<String>,
    pub youtube_url: Option<String>,
    pub items: Vec<AdminStandItemDto>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PublicStandSummaryDto {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub slug: String,
    pub status: StandStatus,
    pub cover_url_300: Option<String>,
    pub cover_url_800: Option<String>,
    pub cover_url_1600: Option<String>,
    pub youtube_url: Option<String>,
    pub active_product_count: usize,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PublicStandDetailDto {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub slug: String,
    pub status: StandStatus,
    pub purchasing_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_notice: Option<String>,
    pub cover_url_300: Option<String>,
    pub cover_url_800: Option<String>,
    pub cover_url_1600: Option<String>,
    pub youtube_url: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub items: Vec<PublicProductDto>,
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/stands",
    tag = "stands-admin",
    responses(
        (status = 200, description = "Stands cadastrados (todos os status)", body = [AdminStandDto]),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão", body = ProblemDetails)
    )
)]
pub async fn list_admin_stands(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Query(query): Query<AdminStandListQuery>,
) -> Result<Json<Vec<AdminStandDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff(&state, &session, request_id.clone()).await?;

    let status = query
        .status
        .as_deref()
        .map(StandStatus::parse)
        .transpose()
        .map_err(|err| map_catalog_error(err, request_id.clone()))?;

    let stands = state
        .stand_service
        .list_admin_stands(status)
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(stands.into_iter().map(AdminStandDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/stands",
    tag = "stands-admin",
    request_body = CreateStandRequest,
    responses(
        (status = 201, description = "Stand rascunho criado", body = AdminStandDto),
        (status = 400, description = "Dados inválidos", body = ProblemDetails),
        (status = 409, description = "Slug duplicado", body = ProblemDetails)
    )
)]
pub async fn create_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Json(req): Json<CreateStandRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let slug = Slug::parse(&req.slug)
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let stand = state
        .stand_service
        .create_stand(
            auth.user.role,
            CreateStandCommand {
                title: req.title,
                description: req.description,
                slug,
                youtube_url: req.youtube_url,
            },
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok((StatusCode::CREATED, Json(AdminStandDto::from(stand))).into_response())
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/stands/{id}",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    responses(
        (status = 200, description = "Detalhes administrativos do stand", body = AdminStandDto),
        (status = 404, description = "Stand não encontrado", body = ProblemDetails)
    )
)]
pub async fn get_admin_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
) -> Result<Json<AdminStandDto>, ApiError> {
    let request_id = extract_request_id(&headers);
    let _auth = require_staff(&state, &session, request_id.clone()).await?;

    let stand = state
        .stand_service
        .find_stand_by_id(stand_id)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?
        .ok_or_else(|| ProblemDetails::not_found("Stand not found.").with_request_id(request_id))?;

    Ok(Json(AdminStandDto::from(stand)))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/stands/{id}",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    request_body = UpdateStandRequest,
    responses(
        (status = 200, description = "Stand atualizado", body = AdminStandDto),
        (status = 409, description = "Slug imutável após publicação ou stand encerrado", body = ProblemDetails)
    )
)]
pub async fn update_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
    Json(req): Json<UpdateStandRequest>,
) -> Result<Json<AdminStandDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let slug = Slug::parse(&req.slug)
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let updated = state
        .stand_service
        .update_stand(
            auth.user.role,
            stand_id,
            UpdateStandCommand {
                title: req.title,
                description: req.description,
                slug,
                youtube_url: req.youtube_url,
            },
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(AdminStandDto::from(updated)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/stands/{id}",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    responses(
        (status = 204, description = "Stand rascunho nunca publicado removido"),
        (status = 409, description = "Stand já publicado não pode ser excluído", body = ProblemDetails)
    )
)]
pub async fn delete_draft_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
) -> Result<StatusCode, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let unref_cover = state
        .stand_service
        .delete_draft_stand(auth.user.role, stand_id)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    if let Some(cover_key) = unref_cover
        && let Err(cleanup_err) = state.image_storage.delete(cover_key).await
    {
        tracing::warn!(
            error = %cleanup_err,
            storage_key = %cover_key,
            "failed to remove deleted stand cover from disk"
        );
    }

    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/stands/{id}/cover",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    responses(
        (status = 200, description = "Capa processada em WebP e associada ao stand", body = AdminStandDto),
        (status = 400, description = "Imagem inválida", body = ProblemDetails),
        (status = 409, description = "Stand encerrado", body = ProblemDetails)
    )
)]
pub async fn upload_stand_cover(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
    mut multipart: Multipart,
) -> Result<Json<AdminStandDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let mut file_bytes: Option<Vec<u8>> = None;
    while let Some(field) = multipart.next_field().await.map_err(|err| {
        ProblemDetails::bad_request(
            "INVALID_MULTIPART",
            format!("invalid multipart body: {err}"),
        )
        .with_request_id(request_id.clone())
        .into_response()
    })? {
        if field.name() == Some("file") {
            let bytes = field.bytes().await.map_err(|err| {
                ProblemDetails::bad_request(
                    "INVALID_UPLOAD",
                    format!("failed to read cover file: {err}"),
                )
                .with_request_id(request_id.clone())
                .into_response()
            })?;
            if bytes.len() > MAX_IMAGE_UPLOAD_BYTES {
                return Err(ProblemDetails::bad_request(
                    "IMAGE_TOO_LARGE",
                    format!(
                        "image exceeds maximum size of {} MB",
                        MAX_IMAGE_UPLOAD_BYTES / (1024 * 1024)
                    ),
                )
                .with_request_id(request_id)
                .into_response());
            }
            file_bytes = Some(bytes.to_vec());
            break;
        }
    }

    let Some(file_bytes) = file_bytes else {
        return Err(ProblemDetails::bad_request(
            "VALIDATION_ERROR",
            "multipart field 'file' is required",
        )
        .with_request_id(request_id)
        .into_response());
    };

    // Process WebP outside DB transaction.
    let stored = state
        .image_storage
        .process_and_store(file_bytes)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    match state
        .stand_service
        .set_stand_cover(auth.user.role, stand_id, stored.storage_key)
        .await
    {
        Ok((updated, unref_old_key)) => {
            if let Some(old_key) = unref_old_key
                && let Err(cleanup_err) = state.image_storage.delete(old_key).await
            {
                tracing::warn!(
                    error = %cleanup_err,
                    storage_key = %old_key,
                    "failed to delete replaced stand cover"
                );
            }
            Ok(Json(AdminStandDto::from(updated)))
        }
        Err(err) => {
            let _ = state.image_storage.delete(stored.storage_key).await;
            Err(map_catalog_error(err, request_id).into_response())
        }
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/stands/{id}/items",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    request_body = SetStandItemsRequest,
    responses(
        (status = 200, description = "Produtos e ordenação manual atualizados", body = AdminStandDto),
        (status = 400, description = "IDs duplicados", body = ProblemDetails),
        (status = 409, description = "Stand encerrado ou produto arquivado", body = ProblemDetails)
    )
)]
pub async fn set_stand_items(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
    Json(req): Json<SetStandItemsRequest>,
) -> Result<Json<AdminStandDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let updated = state
        .stand_service
        .set_stand_items(auth.user.role, stand_id, &req.product_ids)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(AdminStandDto::from(updated)))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/stands/{id}/publish",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    responses(
        (status = 200, description = "Stand publicado ou reativado", body = AdminStandDto),
        (status = 409, description = "Pré-requisitos ou saldo disponível ausentes", body = ProblemDetails)
    )
)]
pub async fn publish_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
) -> Result<Json<AdminStandDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let updated = state
        .stand_service
        .publish_stand(
            auth.user.id.into_inner(),
            auth.user.role,
            stand_id,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(AdminStandDto::from(updated)))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/stands/{id}/suspend",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    responses(
        (status = 200, description = "Stand suspenso", body = AdminStandDto),
        (status = 409, description = "Transição inválida", body = ProblemDetails)
    )
)]
pub async fn suspend_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
) -> Result<Json<AdminStandDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let updated = state
        .stand_service
        .suspend_stand(
            auth.user.id.into_inner(),
            auth.user.role,
            stand_id,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(AdminStandDto::from(updated)))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/stands/{id}/close",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand")),
    responses(
        (status = 200, description = "Stand encerrado definitivamente (terminal)", body = AdminStandDto),
        (status = 409, description = "Transição inválida", body = ProblemDetails)
    )
)]
pub async fn close_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
) -> Result<Json<AdminStandDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let updated = state
        .stand_service
        .close_stand(
            auth.user.id.into_inner(),
            auth.user.role,
            stand_id,
            request_id.clone(),
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(AdminStandDto::from(updated)))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/stands/{id}/duplicate",
    tag = "stands-admin",
    params(("id" = Uuid, Path, description = "ID do stand de origem")),
    request_body = DuplicateStandRequest,
    responses(
        (status = 201, description = "Novo stand rascunho duplicado", body = AdminStandDto),
        (status = 409, description = "Slug já em uso", body = ProblemDetails)
    )
)]
pub async fn duplicate_stand(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(stand_id): Path<Uuid>,
    Json(req): Json<DuplicateStandRequest>,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let slug = Slug::parse(&req.slug)
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let duplicated = state
        .stand_service
        .duplicate_stand(
            auth.user.role,
            stand_id,
            DuplicateStandCommand {
                slug,
                title: req.title,
            },
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok((StatusCode::CREATED, Json(AdminStandDto::from(duplicated))).into_response())
}

#[utoipa::path(
    get,
    path = "/api/v1/stands",
    tag = "stands-public",
    responses(
        (status = 200, description = "Lista pública de stands publicados (DOM-06)", body = [PublicStandSummaryDto])
    )
)]
pub async fn list_public_stands(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
) -> Result<Json<Vec<PublicStandSummaryDto>>, ApiError> {
    let request_id = extract_request_id(&headers);
    let stands = state
        .stand_service
        .list_published_stands()
        .await
        .map_err(|err| map_catalog_error(err, request_id))?;

    Ok(Json(
        stands
            .into_iter()
            .map(PublicStandSummaryDto::from)
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/stands/{slug}",
    tag = "stands-public",
    params(("slug" = String, Path, description = "Slug público do stand")),
    responses(
        (status = 200, description = "Vitrine pública do stand (PUBLISHED, SUSPENDED ou CLOSED)", body = PublicStandDetailDto),
        (status = 404, description = "Stand inexistente ou ainda em DRAFT", body = ProblemDetails)
    )
)]
pub async fn get_public_stand_by_slug(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
) -> Result<Json<PublicStandDetailDto>, ApiError> {
    let request_id = extract_request_id(&headers);

    let stand = state
        .stand_service
        .find_public_stand_by_slug(&slug)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?
        .ok_or_else(|| {
            ProblemDetails::not_found("Stand not found.").with_request_id(request_id.clone())
        })?;

    let (purchasing_enabled, status_notice) = match stand.status {
        StandStatus::Published => (true, None),
        StandStatus::Suspended => (
            false,
            Some(
                "Este stand está temporariamente suspenso para compras. Confira outros stands disponíveis."
                    .to_string(),
            ),
        ),
        StandStatus::Closed => (
            false,
            Some(
                "Este stand foi encerrado definitivamente. Confira outros stands disponíveis na loja."
                    .to_string(),
            ),
        ),
        StandStatus::Draft => {
            return Err(ProblemDetails::not_found("Stand not found.")
                .with_request_id(request_id)
                .into());
        }
    };

    let items = if stand.status == StandStatus::Published {
        let ordered_active_ids = stand.active_product_ids();
        let products = state
            .catalog_service
            .find_active_products_by_ids(&ordered_active_ids)
            .await
            .map_err(|err| map_catalog_error(err, request_id.clone()))?;

        let availabilities = state
            .inventory_service
            .list_availabilities(&ordered_active_ids)
            .await
            .map_err(|err| {
                tracing::error!(error = %err, "failed to load stand product availabilities");
                ProblemDetails::internal_server_error().with_request_id(request_id.clone())
            })?;

        let mut by_id: HashMap<Uuid, _> = products.into_iter().map(|p| (p.id, p)).collect();
        let now = Utc::now();

        ordered_active_ids
            .into_iter()
            .filter_map(|pid| {
                let product = by_id.remove(&pid)?;
                let availability = availabilities
                    .get(&pid)
                    .map(|snap| snap.public_availability)
                    .unwrap_or(PublicAvailability::OutOfStock);
                Some(to_public_product_dto(product, availability, now))
            })
            .collect()
    } else {
        Vec::new()
    };

    let (cover_url_300, cover_url_800, cover_url_1600) = cover_urls(stand.cover_storage_key);

    Ok(Json(PublicStandDetailDto {
        id: stand.id,
        title: stand.title,
        description: stand.description,
        slug: stand.slug.as_str().to_string(),
        status: stand.status,
        purchasing_enabled,
        status_notice,
        cover_url_300,
        cover_url_800,
        cover_url_1600,
        youtube_url: stand.youtube_url,
        published_at: stand.published_at,
        items,
    }))
}

fn cover_urls(key: Option<Uuid>) -> (Option<String>, Option<String>, Option<String>) {
    match key {
        Some(k) => (
            Some(format!("/media/images/{k}/300.webp")),
            Some(format!("/media/images/{k}/800.webp")),
            Some(format!("/media/images/{k}/1600.webp")),
        ),
        None => (None, None, None),
    }
}

impl From<StandItem> for AdminStandItemDto {
    fn from(item: StandItem) -> Self {
        Self {
            product_id: item.product_id,
            position: item.position,
            product_status: item.product_status,
        }
    }
}

impl From<Stand> for AdminStandDto {
    fn from(s: Stand) -> Self {
        let (cover_url_300, cover_url_800, cover_url_1600) = cover_urls(s.cover_storage_key);
        Self {
            id: s.id,
            title: s.title,
            description: s.description,
            slug: s.slug.as_str().to_string(),
            status: s.status,
            has_ever_been_published: s.has_ever_been_published,
            cover_storage_key: s.cover_storage_key,
            cover_url_300,
            cover_url_800,
            cover_url_1600,
            youtube_url: s.youtube_url,
            items: s.items.into_iter().map(AdminStandItemDto::from).collect(),
            published_at: s.published_at,
            created_at: s.created_at,
            updated_at: s.updated_at,
        }
    }
}

impl From<Stand> for PublicStandSummaryDto {
    fn from(s: Stand) -> Self {
        let (cover_url_300, cover_url_800, cover_url_1600) = cover_urls(s.cover_storage_key);
        let active_product_count = s
            .items
            .iter()
            .filter(|i| i.product_status == ProductStatus::Active)
            .count();
        Self {
            id: s.id,
            title: s.title,
            description: s.description,
            slug: s.slug.as_str().to_string(),
            status: s.status,
            cover_url_300,
            cover_url_800,
            cover_url_1600,
            youtube_url: s.youtube_url,
            active_product_count,
            published_at: s.published_at,
        }
    }
}
