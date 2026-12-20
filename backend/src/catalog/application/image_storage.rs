use std::future::Future;

use uuid::Uuid;

use crate::catalog::domain::CatalogError;

/// TEC-23: Maximum raw upload payload size (15 MB).
pub const MAX_IMAGE_UPLOAD_BYTES: usize = 15 * 1024 * 1024;
/// TEC-23: Maximum decoded pixel count (50 megapixels).
pub const MAX_IMAGE_PIXELS: u64 = 50_000_000;
/// TEC-23: Initial WebP quality (85%), preserving chromatic fidelity without artificial filters.
pub const WEBP_QUALITY: f32 = 85.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageVariant {
    Small300,
    Medium800,
    Large1600,
}

impl ImageVariant {
    pub const ALL: [Self; 3] = [Self::Small300, Self::Medium800, Self::Large1600];

    pub fn max_dimension(self) -> u32 {
        match self {
            Self::Small300 => 300,
            Self::Medium800 => 800,
            Self::Large1600 => 1600,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small300 => "300",
            Self::Medium800 => "800",
            Self::Large1600 => "1600",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "300" => Some(Self::Small300),
            "800" => Some(Self::Medium800),
            "1600" => Some(Self::Large1600),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredImage {
    pub storage_key: Uuid,
    pub width_px: i32,
    pub height_px: i32,
}

/// Outbound port isolating domain/application logic from image storage mechanics (ADR-013).
pub trait ImageStorage: Send + Sync {
    fn process_and_store(
        &self,
        raw_bytes: Vec<u8>,
    ) -> impl Future<Output = Result<StoredImage, CatalogError>> + Send;

    fn load_variant(
        &self,
        storage_key: Uuid,
        variant: ImageVariant,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, CatalogError>> + Send;

    fn delete(&self, storage_key: Uuid) -> impl Future<Output = Result<(), CatalogError>> + Send;
}
