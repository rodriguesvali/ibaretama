use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use tower_sessions::Session;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::{
    adapters::{
        inbound::http::{
            CatalogHttpState, ProductImageDto, map_catalog_error, require_staff_mutation,
        },
        outbound::local_image_storage::LocalImageStorage,
    },
    application::{
        image_storage::{ImageStorage, ImageVariant, MAX_IMAGE_UPLOAD_BYTES},
        ports::{AddProductImageCommand, ReplaceProductImageCommand},
    },
    domain::product::ImageRepresentationKind,
};
use crate::shared::problem::{ApiError, ProblemDetails, extract_request_id};

/// 15 MB image payload + 256 KB multipart framing overhead, applied strictly to upload routes.
pub(crate) const MULTIPART_UPLOAD_LIMIT_BYTES: usize = MAX_IMAGE_UPLOAD_BYTES + 256 * 1024;

pub fn product_images_admin_routes(state: CatalogHttpState) -> Router {
    let upload_routes = Router::new()
        .route("/admin/products/{id}/images", post(upload_product_image))
        .route(
            "/admin/products/{id}/images/{image_id}",
            put(replace_product_image),
        )
        .layer(DefaultBodyLimit::max(MULTIPART_UPLOAD_LIMIT_BYTES));

    Router::new()
        .merge(upload_routes)
        .route(
            "/admin/products/{id}/images/order",
            put(reorder_product_images),
        )
        .route(
            "/admin/products/{id}/images/{image_id}",
            delete(delete_product_image),
        )
        .with_state(state)
}

pub fn media_public_routes(storage: LocalImageStorage) -> Router {
    Router::new()
        .route("/media/images/{key}/{variant_file}", get(serve_media_image))
        .with_state(storage)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReorderProductImagesRequest {
    pub image_ids: Vec<Uuid>,
    pub primary_image_id: Option<Uuid>,
}

struct ParsedImageUpload {
    file_bytes: Vec<u8>,
    representation_kind: ImageRepresentationKind,
    alt_text: String,
    is_primary: bool,
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/products/{id}/images",
    tag = "catalog-admin",
    params(
        ("id" = Uuid, Path, description = "ID do produto")
    ),
    responses(
        (status = 201, description = "Fotografia processada em WebP e associada ao produto", body = ProductImageDto),
        (status = 400, description = "Imagem inválida ou modalidade incompatível", body = ProblemDetails),
        (status = 401, description = "Não autenticado", body = ProblemDetails),
        (status = 403, description = "Sem permissão ou CSRF inválido", body = ProblemDetails),
        (status = 409, description = "Limite de 6 imagens atingido ou produto arquivado", body = ProblemDetails)
    )
)]
pub async fn upload_product_image(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(product_id): Path<Uuid>,
    multipart: Multipart,
) -> Result<Response, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let upload = parse_image_multipart(multipart, request_id.clone())
        .await
        .map_err(IntoResponse::into_response)?;

    // Process & store WebP outside any DB transaction (AGENTS.md).
    let stored = state
        .image_storage
        .process_and_store(upload.file_bytes)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let cmd = AddProductImageCommand {
        storage_key: stored.storage_key,
        representation_kind: upload.representation_kind,
        alt_text: upload.alt_text,
        width_px: stored.width_px,
        height_px: stored.height_px,
        make_primary: upload.is_primary,
    };

    match state
        .catalog_service
        .add_product_image(auth.user.role, product_id, &cmd)
        .await
    {
        Ok(image) => Ok((StatusCode::CREATED, Json(ProductImageDto::from(image))).into_response()),
        Err(err) => {
            if let Err(cleanup_err) = state.image_storage.delete(stored.storage_key).await {
                tracing::warn!(
                    error = %cleanup_err,
                    storage_key = %stored.storage_key,
                    "failed to clean up orphan image after DB rejection"
                );
            }
            Err(map_catalog_error(err, request_id).into_response())
        }
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/products/{id}/images/{image_id}",
    tag = "catalog-admin",
    params(
        ("id" = Uuid, Path, description = "ID do produto"),
        ("image_id" = Uuid, Path, description = "ID da imagem a substituir")
    ),
    responses(
        (status = 200, description = "Fotografia substituída atomicamente", body = ProductImageDto),
        (status = 400, description = "Imagem inválida", body = ProblemDetails),
        (status = 404, description = "Produto ou imagem não encontrado", body = ProblemDetails),
        (status = 409, description = "Produto arquivado", body = ProblemDetails)
    )
)]
pub async fn replace_product_image(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path((product_id, image_id)): Path<(Uuid, Uuid)>,
    multipart: Multipart,
) -> Result<Json<ProductImageDto>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let upload = parse_image_multipart(multipart, request_id.clone())
        .await
        .map_err(IntoResponse::into_response)?;

    let stored = state
        .image_storage
        .process_and_store(upload.file_bytes)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()).into_response())?;

    let cmd = ReplaceProductImageCommand {
        storage_key: stored.storage_key,
        representation_kind: upload.representation_kind,
        alt_text: upload.alt_text,
        width_px: stored.width_px,
        height_px: stored.height_px,
    };

    match state
        .catalog_service
        .replace_product_image(auth.user.role, product_id, image_id, &cmd)
        .await
    {
        Ok((updated, old_key)) => {
            if let Err(cleanup_err) = state.image_storage.delete(old_key).await {
                tracing::warn!(
                    error = %cleanup_err,
                    storage_key = %old_key,
                    "failed to delete replaced image files"
                );
            }
            Ok(Json(ProductImageDto::from(updated)))
        }
        Err(err) => {
            let _ = state.image_storage.delete(stored.storage_key).await;
            Err(map_catalog_error(err, request_id).into_response())
        }
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/products/{id}/images/order",
    tag = "catalog-admin",
    params(
        ("id" = Uuid, Path, description = "ID do produto")
    ),
    request_body = ReorderProductImagesRequest,
    responses(
        (status = 200, description = "Ordem e imagem principal atualizadas", body = [ProductImageDto]),
        (status = 400, description = "Lista de IDs inválida", body = ProblemDetails),
        (status = 404, description = "Produto não encontrado", body = ProblemDetails)
    )
)]
pub async fn reorder_product_images(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path(product_id): Path<Uuid>,
    Json(req): Json<ReorderProductImagesRequest>,
) -> Result<Json<Vec<ProductImageDto>>, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let images = state
        .catalog_service
        .reorder_product_images(
            auth.user.role,
            product_id,
            &req.image_ids,
            req.primary_image_id,
        )
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    Ok(Json(
        images.into_iter().map(ProductImageDto::from).collect(),
    ))
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/products/{id}/images/{image_id}",
    tag = "catalog-admin",
    params(
        ("id" = Uuid, Path, description = "ID do produto"),
        ("image_id" = Uuid, Path, description = "ID da imagem")
    ),
    responses(
        (status = 204, description = "Imagem removida"),
        (status = 404, description = "Produto ou imagem não encontrado", body = ProblemDetails),
        (status = 409, description = "Última foto de produto ACTIVE não pode ser removida", body = ProblemDetails)
    )
)]
pub async fn delete_product_image(
    State(state): State<CatalogHttpState>,
    headers: HeaderMap,
    session: Session,
    Path((product_id, image_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, Response> {
    let request_id = extract_request_id(&headers);
    let auth = require_staff_mutation(&state, &headers, &session, request_id.clone()).await?;

    let removed_key = state
        .catalog_service
        .delete_product_image(auth.user.role, product_id, image_id)
        .await
        .map_err(|err| map_catalog_error(err, request_id).into_response())?;

    if let Err(cleanup_err) = state.image_storage.delete(removed_key).await {
        tracing::warn!(
            error = %cleanup_err,
            storage_key = %removed_key,
            "failed to delete removed image files from disk"
        );
    }

    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/media/images/{key}/{variant_file}",
    tag = "media",
    params(
        ("key" = String, Path, description = "Chave UUID da imagem"),
        ("variant_file" = String, Path, description = "Variante WebP permitida: 300.webp, 800.webp ou 1600.webp")
    ),
    responses(
        (status = 200, description = "Imagem WebP imutável", content_type = "image/webp"),
        (status = 404, description = "Imagem ou variante inválida/inexistente", body = ProblemDetails)
    )
)]
pub async fn serve_media_image(
    State(storage): State<LocalImageStorage>,
    headers: HeaderMap,
    Path((key_raw, variant_file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let request_id = extract_request_id(&headers);

    // Strictly validate UUID and allowlisted WebP filenames before touching disk (anti path-traversal).
    let Ok(storage_key) = Uuid::parse_str(&key_raw) else {
        return Err(ProblemDetails::not_found("Image not found.")
            .with_request_id(request_id)
            .into());
    };

    let Some(variant_stem) = variant_file.strip_suffix(".webp") else {
        return Err(ProblemDetails::not_found("Image variant not found.")
            .with_request_id(request_id)
            .into());
    };

    let Some(variant) = ImageVariant::parse(variant_stem) else {
        return Err(ProblemDetails::not_found("Image variant not found.")
            .with_request_id(request_id)
            .into());
    };

    let bytes = storage
        .load_variant(storage_key, variant)
        .await
        .map_err(|err| map_catalog_error(err, request_id.clone()))?
        .ok_or_else(|| ProblemDetails::not_found("Image not found.").with_request_id(request_id))?;

    let response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"))
        .header(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        )
        .header(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        )
        .body(Body::from(bytes))
        .map_err(|_| ProblemDetails::internal_server_error())?;

    Ok(response)
}

async fn parse_image_multipart(
    mut multipart: Multipart,
    request_id: Option<String>,
) -> Result<ParsedImageUpload, ApiError> {
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut representation_kind: Option<ImageRepresentationKind> = None;
    let mut alt_text = String::new();
    let mut is_primary = false;

    while let Some(field) = multipart.next_field().await.map_err(|err| {
        ProblemDetails::bad_request(
            "INVALID_MULTIPART",
            format!("invalid multipart body: {err}"),
        )
        .with_request_id(request_id.clone())
    })? {
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "file" => {
                let bytes = field.bytes().await.map_err(|err| {
                    ProblemDetails::bad_request(
                        "INVALID_UPLOAD",
                        format!("failed to read uploaded file: {err}"),
                    )
                    .with_request_id(request_id.clone())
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
                    .into());
                }
                file_bytes = Some(bytes.to_vec());
            }
            "representation_kind" => {
                let raw = field.text().await.map_err(|err| {
                    ProblemDetails::bad_request("INVALID_MULTIPART", err.to_string())
                        .with_request_id(request_id.clone())
                })?;
                let parsed = ImageRepresentationKind::parse(raw.trim())
                    .map_err(|err| map_catalog_error(err, request_id.clone()))?;
                representation_kind = Some(parsed);
            }
            "alt_text" => {
                alt_text = field.text().await.map_err(|err| {
                    ProblemDetails::bad_request("INVALID_MULTIPART", err.to_string())
                        .with_request_id(request_id.clone())
                })?;
            }
            "is_primary" => {
                let raw = field.text().await.map_err(|err| {
                    ProblemDetails::bad_request("INVALID_MULTIPART", err.to_string())
                        .with_request_id(request_id.clone())
                })?;
                is_primary = matches!(raw.trim().to_ascii_lowercase().as_str(), "true" | "1");
            }
            _ => {}
        }
    }

    let Some(file_bytes) = file_bytes else {
        return Err(ProblemDetails::bad_request(
            "VALIDATION_ERROR",
            "multipart field 'file' is required",
        )
        .with_request_id(request_id)
        .into());
    };

    let Some(representation_kind) = representation_kind else {
        return Err(ProblemDetails::bad_request(
            "VALIDATION_ERROR",
            "multipart field 'representation_kind' (REAL or REPRESENTATIVE) is required",
        )
        .with_request_id(request_id)
        .into());
    };

    Ok(ParsedImageUpload {
        file_bytes,
        representation_kind,
        alt_text,
        is_primary,
    })
}
