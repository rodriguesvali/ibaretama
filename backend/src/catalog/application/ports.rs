use std::future::Future;

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::catalog::domain::{
    CatalogError, Family, Genus, Product, ProductImage, Species,
    money::{Money, ProductPrice},
    product::{ImageRepresentationKind, ProductModality, ProductStatus, Sku, Slug, TriStateFlag},
};

#[derive(Debug, Clone)]
pub struct CreateProductCommand {
    pub sku: Sku,
    pub slug: Slug,
    pub commercial_name: String,
    pub description: String,
    pub modality: ProductModality,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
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
}

#[derive(Debug, Clone)]
pub struct UpdateProductCommand {
    pub sku: Sku,
    pub slug: Slug,
    pub commercial_name: String,
    pub description: String,
    pub modality: ProductModality,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub cultivar: Option<String>,
    pub hybrid: Option<String>,
    pub variegation: TriStateFlag,
    pub cristation: TriStateFlag,
    pub light_care: Option<String>,
    pub watering_care: Option<String>,
    pub price: ProductPrice,
    /// `Some(Some(m))` sets cost, `Some(None)` clears cost, `None` leaves cost untouched (used by MANAGER).
    pub cost_price_update: Option<Option<Money>>,
    pub weight_grams: Option<i32>,
    pub length_cm: Option<Decimal>,
    pub width_cm: Option<Decimal>,
    pub height_cm: Option<Decimal>,
}

#[derive(Debug, Clone)]
pub struct AddProductImageCommand {
    pub storage_key: Uuid,
    pub representation_kind: ImageRepresentationKind,
    pub alt_text: String,
    pub width_px: i32,
    pub height_px: i32,
    pub make_primary: bool,
}

#[derive(Debug, Clone)]
pub struct ReplaceProductImageCommand {
    pub storage_key: Uuid,
    pub representation_kind: ImageRepresentationKind,
    pub alt_text: String,
    pub width_px: i32,
    pub height_px: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KitComponentInput {
    pub component_id: Uuid,
    pub quantity: i32,
}

#[derive(Debug, Clone, Default)]
pub struct AdminProductFilter {
    pub status: Option<ProductStatus>,
    pub modality: Option<ProductModality>,
    pub query: Option<String>,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone, Default)]
pub struct PublicProductFilter {
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub cultivar: Option<String>,
    pub hybrid: Option<String>,
    pub variegation: Option<TriStateFlag>,
    pub cristation: Option<TriStateFlag>,
    pub modality: Option<ProductModality>,
    pub available_only: bool,
    pub query: Option<String>,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone)]
pub struct PaginatedProducts {
    pub items: Vec<Product>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

pub trait CatalogRepository: Send + Sync {
    fn upsert_family(
        &self,
        name: &str,
        normalized_name: &str,
    ) -> impl Future<Output = Result<Family, CatalogError>> + Send;

    fn list_families(
        &self,
        query: Option<&str>,
    ) -> impl Future<Output = Result<Vec<Family>, CatalogError>> + Send;

    fn upsert_genus(
        &self,
        family_id: Uuid,
        name: &str,
        normalized_name: &str,
    ) -> impl Future<Output = Result<Genus, CatalogError>> + Send;

    fn list_genera(
        &self,
        family_id: Option<Uuid>,
        query: Option<&str>,
    ) -> impl Future<Output = Result<Vec<Genus>, CatalogError>> + Send;

    fn upsert_species(
        &self,
        genus_id: Uuid,
        name: &str,
        normalized_name: &str,
    ) -> impl Future<Output = Result<Species, CatalogError>> + Send;

    fn list_species(
        &self,
        genus_id: Option<Uuid>,
        query: Option<&str>,
    ) -> impl Future<Output = Result<Vec<Species>, CatalogError>> + Send;

    fn create_product(
        &self,
        cmd: &CreateProductCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<Product, CatalogError>> + Send;

    fn update_product(
        &self,
        product_id: Uuid,
        cmd: &UpdateProductCommand,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<Product, CatalogError>> + Send;

    fn transition_product_status(
        &self,
        product_id: Uuid,
        target: ProductStatus,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<Product, CatalogError>> + Send;

    fn delete_draft_product(
        &self,
        product_id: Uuid,
    ) -> impl Future<Output = Result<(), CatalogError>> + Send;

    fn set_kit_components(
        &self,
        kit_id: Uuid,
        components: &[KitComponentInput],
    ) -> impl Future<Output = Result<Product, CatalogError>> + Send;

    fn find_product_by_id(
        &self,
        product_id: Uuid,
    ) -> impl Future<Output = Result<Option<Product>, CatalogError>> + Send;

    fn find_active_product_by_slug(
        &self,
        slug: &str,
    ) -> impl Future<Output = Result<Option<Product>, CatalogError>> + Send;

    fn find_active_products_by_ids(
        &self,
        product_ids: &[Uuid],
    ) -> impl Future<Output = Result<Vec<Product>, CatalogError>> + Send;

    fn list_admin_products(
        &self,
        filter: &AdminProductFilter,
    ) -> impl Future<Output = Result<PaginatedProducts, CatalogError>> + Send;

    fn list_public_products(
        &self,
        filter: &PublicProductFilter,
    ) -> impl Future<Output = Result<PaginatedProducts, CatalogError>> + Send;

    fn add_product_image(
        &self,
        product_id: Uuid,
        cmd: &AddProductImageCommand,
    ) -> impl Future<Output = Result<ProductImage, CatalogError>> + Send;

    fn replace_product_image(
        &self,
        product_id: Uuid,
        image_id: Uuid,
        cmd: &ReplaceProductImageCommand,
    ) -> impl Future<Output = Result<(ProductImage, Uuid), CatalogError>> + Send;

    fn reorder_product_images(
        &self,
        product_id: Uuid,
        ordered_image_ids: &[Uuid],
        primary_image_id: Option<Uuid>,
    ) -> impl Future<Output = Result<Vec<ProductImage>, CatalogError>> + Send;

    fn delete_product_image(
        &self,
        product_id: Uuid,
        image_id: Uuid,
    ) -> impl Future<Output = Result<Uuid, CatalogError>> + Send;
}
