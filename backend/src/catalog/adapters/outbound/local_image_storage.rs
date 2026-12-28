use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, imageops::FilterType,
    metadata::Orientation,
};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::catalog::{
    application::image_storage::{
        ImageStorage, ImageVariant, MAX_IMAGE_PIXELS, MAX_IMAGE_UPLOAD_BYTES, StoredImage,
        WEBP_QUALITY,
    },
    domain::CatalogError,
};

/// Maximum memory allocation permitted for decoding a single image (256 MiB safety cap per TEC-23).
const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
const MAX_DIMENSION_EDGE: u32 = 25_000;
/// Cap concurrent 50 MP decodes to protect single-VPS memory from OOM spikes (H6).
const MAX_CONCURRENT_DECODES: usize = 2;

/// Local filesystem adapter for persistent WebP image variants (ADR-013 / ADR-022 / TEC-23).
#[derive(Debug, Clone)]
pub struct LocalImageStorage {
    root_dir: PathBuf,
    decode_semaphore: Arc<Semaphore>,
}

impl LocalImageStorage {
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
            decode_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DECODES)),
        }
    }

    fn item_dir(&self, storage_key: Uuid) -> PathBuf {
        self.root_dir.join(storage_key.to_string())
    }

    fn variant_path(&self, storage_key: Uuid, variant: ImageVariant) -> PathBuf {
        self.item_dir(storage_key)
            .join(format!("{}.webp", variant.as_str()))
    }
}

impl ImageStorage for LocalImageStorage {
    async fn process_and_store(&self, raw_bytes: Vec<u8>) -> Result<StoredImage, CatalogError> {
        if raw_bytes.is_empty() {
            return Err(CatalogError::InvalidInput(
                "uploaded image payload is empty".into(),
            ));
        }
        if raw_bytes.len() > MAX_IMAGE_UPLOAD_BYTES {
            return Err(CatalogError::InvalidInput(format!(
                "image exceeds maximum allowed size of {} bytes",
                MAX_IMAGE_UPLOAD_BYTES
            )));
        }

        let _permit = self
            .decode_semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| CatalogError::Internal("image decode semaphore closed".into()))?;
        let root_dir = self.root_dir.clone();
        tokio::task::spawn_blocking(move || process_and_write_blocking(&root_dir, &raw_bytes))
            .await
            .map_err(|err| CatalogError::Internal(format!("image worker join error: {err}")))?
    }

    async fn load_variant(
        &self,
        storage_key: Uuid,
        variant: ImageVariant,
    ) -> Result<Option<Vec<u8>>, CatalogError> {
        let path = self.variant_path(storage_key, variant);
        tokio::task::spawn_blocking(move || match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(CatalogError::Internal(format!(
                "failed to read stored image variant: {err}"
            ))),
        })
        .await
        .map_err(|err| CatalogError::Internal(format!("image read worker join error: {err}")))?
    }

    async fn delete(&self, storage_key: Uuid) -> Result<(), CatalogError> {
        let dir = self.item_dir(storage_key);
        tokio::task::spawn_blocking(move || match fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(CatalogError::Internal(format!(
                "failed to delete stored image directory: {err}"
            ))),
        })
        .await
        .map_err(|err| CatalogError::Internal(format!("image delete worker join error: {err}")))?
    }
}

fn process_and_write_blocking(
    root_dir: &Path,
    raw_bytes: &[u8],
) -> Result<StoredImage, CatalogError> {
    // 1. Validate true content via magic bytes (never trust file extension or Content-Type).
    let mut reader = ImageReader::new(Cursor::new(raw_bytes))
        .with_guessed_format()
        .map_err(|err| CatalogError::InvalidInput(format!("unable to inspect image: {err}")))?;

    let format = reader.format().ok_or_else(|| {
        CatalogError::InvalidInput("unsupported or unrecognized image format".into())
    })?;

    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP
    ) {
        return Err(CatalogError::InvalidInput(
            "only JPEG, PNG, and WebP images are supported".into(),
        ));
    }

    // 2. Enforce decoder memory/dimension limits before decoding pixels.
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION_EDGE);
    limits.max_image_height = Some(MAX_DIMENSION_EDGE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    reader.limits(limits);

    let mut decoder = reader.into_decoder().map_err(|err| {
        CatalogError::InvalidInput(format!("invalid or oversized image data: {err}"))
    })?;

    let (raw_w, raw_h) = decoder.dimensions();
    if raw_w == 0 || raw_h == 0 {
        return Err(CatalogError::InvalidInput(
            "image dimensions must be positive".into(),
        ));
    }
    let pixel_count = u64::from(raw_w).saturating_mul(u64::from(raw_h));
    if pixel_count > MAX_IMAGE_PIXELS {
        return Err(CatalogError::InvalidInput(format!(
            "image exceeds maximum allowed resolution of {} megapixels",
            MAX_IMAGE_PIXELS / 1_000_000
        )));
    }

    // 3. Read EXIF orientation and decode; applying orientation fixes mobile camera rotation.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(|err| {
        CatalogError::InvalidInput(format!("failed to decode image pixels: {err}"))
    })?;
    image.apply_orientation(orientation);

    // 4. Cascade resize 1600 -> 800 -> 300 without upscaling (avoids 3x resizes from a 50 MP source)
    // and reuse encoded WebP bytes whenever a smaller variant does not shrink dimensions further.
    let storage_key = Uuid::new_v4();
    let item_dir = root_dir.join(storage_key.to_string());
    fs::create_dir_all(&item_dir).map_err(|err| {
        CatalogError::Internal(format!("failed to create image storage directory: {err}"))
    })?;

    let large = resize_without_upscaling(&image, ImageVariant::Large1600.max_dimension());
    let large_dims = (large.width(), large.height());
    let medium = resize_without_upscaling(&large, ImageVariant::Medium800.max_dimension());
    let small = resize_without_upscaling(&medium, ImageVariant::Small300.max_dimension());

    let large_encoded = encode_webp_strip_metadata(&large)?;
    let medium_encoded = if (medium.width(), medium.height()) == large_dims {
        None
    } else {
        Some(encode_webp_strip_metadata(&medium)?)
    };
    let small_encoded = if (small.width(), small.height()) == (medium.width(), medium.height()) {
        None
    } else {
        Some(encode_webp_strip_metadata(&small)?)
    };

    let medium_bytes: &[u8] = medium_encoded.as_deref().unwrap_or(&*large_encoded);
    let small_bytes: &[u8] = small_encoded.as_deref().unwrap_or(medium_bytes);

    for (variant, bytes) in [
        (ImageVariant::Large1600, &*large_encoded),
        (ImageVariant::Medium800, medium_bytes),
        (ImageVariant::Small300, small_bytes),
    ] {
        let final_path = item_dir.join(format!("{}.webp", variant.as_str()));
        let tmp_path = item_dir.join(format!("{}.webp.tmp", variant.as_str()));

        if let Err(err) =
            fs::write(&tmp_path, bytes).and_then(|()| fs::rename(&tmp_path, &final_path))
        {
            let _ = fs::remove_dir_all(&item_dir);
            return Err(CatalogError::Internal(format!(
                "failed to persist WebP variant {}: {err}",
                variant.as_str()
            )));
        }
    }

    let width_px = i32::try_from(large_dims.0)
        .map_err(|_| CatalogError::Internal("image width overflow".into()))?;
    let height_px = i32::try_from(large_dims.1)
        .map_err(|_| CatalogError::Internal("image height overflow".into()))?;

    Ok(StoredImage {
        storage_key,
        width_px,
        height_px,
    })
}

fn resize_without_upscaling(image: &DynamicImage, max_edge: u32) -> DynamicImage {
    if image.width().max(image.height()) <= max_edge {
        image.clone()
    } else {
        image.resize(max_edge, max_edge, FilterType::Lanczos3)
    }
}

fn encode_webp_strip_metadata(image: &DynamicImage) -> Result<webp::WebPMemory, CatalogError> {
    if image.color().has_alpha() {
        let rgba = image.to_rgba8();
        let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
        Ok(encoder.encode(WEBP_QUALITY))
    } else {
        // Avoid allocating/encoding an unused alpha channel for opaque JPEGs (~33% RAM saved).
        let rgb = image.to_rgb8();
        let encoder = webp::Encoder::from_rgb(rgb.as_raw(), rgb.width(), rgb.height());
        Ok(encoder.encode(WEBP_QUALITY))
    }
}
