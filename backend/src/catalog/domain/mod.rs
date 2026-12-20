pub mod money;
pub mod product;
pub mod stand;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use thiserror::Error;
use uuid::Uuid;

use crate::catalog::domain::{
    money::{Money, ProductPrice},
    product::{ImageRepresentationKind, ProductModality, ProductStatus, Sku, Slug, TriStateFlag},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genus {
    pub id: Uuid,
    pub family_id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Species {
    pub id: Uuid,
    pub genus_id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductImage {
    pub id: Uuid,
    pub product_id: Uuid,
    pub storage_key: Uuid,
    pub position: i32,
    pub is_primary: bool,
    pub representation_kind: ImageRepresentationKind,
    pub alt_text: String,
    pub width_px: i32,
    pub height_px: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitComponent {
    pub component_id: Uuid,
    pub component_sku: String,
    pub component_name: String,
    pub component_modality: ProductModality,
    pub quantity: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: Uuid,
    pub sku: Sku,
    pub slug: Slug,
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
    pub price: ProductPrice,
    pub cost_price: Option<Money>,
    pub weight_grams: Option<i32>,
    pub length_cm: Option<Decimal>,
    pub width_cm: Option<Decimal>,
    pub height_cm: Option<Decimal>,
    pub images: Vec<ProductImage>,
    pub kit_components: Vec<KitComponent>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("invalid catalog input: {0}")]
    InvalidInput(String),
    #[error("catalog resource not found: {0}")]
    NotFound(String),
    #[error("catalog conflict: {0}")]
    Conflict(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("internal catalog error: {0}")]
    Internal(String),
}
