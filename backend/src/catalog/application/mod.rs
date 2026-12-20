pub mod image_storage;
pub mod ports;
pub mod stand_service;

use uuid::Uuid;

use crate::catalog::{
    application::ports::{
        AddProductImageCommand, AdminProductFilter, CatalogRepository, CreateProductCommand,
        KitComponentInput, PaginatedProducts, PublicProductFilter, ReplaceProductImageCommand,
        UpdateProductCommand,
    },
    domain::{
        CatalogError, Family, Genus, Product, ProductImage, Species,
        product::{ProductModality, ProductStatus, normalize_taxonomy_name},
    },
};
use crate::identity::domain::Role;

#[derive(Debug, Clone)]
pub struct CatalogService<R> {
    repository: R,
}

impl<R: CatalogRepository> CatalogService<R> {
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub async fn upsert_family(&self, name: &str) -> Result<Family, CatalogError> {
        let (clean, normalized) = normalize_taxonomy_name(name)?;
        self.repository.upsert_family(&clean, &normalized).await
    }

    pub async fn list_families(&self, query: Option<&str>) -> Result<Vec<Family>, CatalogError> {
        self.repository.list_families(query).await
    }

    pub async fn upsert_genus(&self, family_id: Uuid, name: &str) -> Result<Genus, CatalogError> {
        let (clean, normalized) = normalize_taxonomy_name(name)?;
        self.repository
            .upsert_genus(family_id, &clean, &normalized)
            .await
    }

    pub async fn list_genera(
        &self,
        family_id: Option<Uuid>,
        query: Option<&str>,
    ) -> Result<Vec<Genus>, CatalogError> {
        self.repository.list_genera(family_id, query).await
    }

    pub async fn upsert_species(
        &self,
        genus_id: Uuid,
        name: &str,
    ) -> Result<Species, CatalogError> {
        let (clean, normalized) = normalize_taxonomy_name(name)?;
        self.repository
            .upsert_species(genus_id, &clean, &normalized)
            .await
    }

    pub async fn list_species(
        &self,
        genus_id: Option<Uuid>,
        query: Option<&str>,
    ) -> Result<Vec<Species>, CatalogError> {
        self.repository.list_species(genus_id, query).await
    }

    pub async fn create_product(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        cmd: &CreateProductCommand,
        request_id: Option<String>,
    ) -> Result<Product, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can create products".into(),
            ));
        }
        // ADR-006 / LOG-09: internal product cost is strictly ADMIN-only.
        if cmd.cost_price.is_some() && actor_role != Role::Admin {
            return Err(CatalogError::Forbidden(
                "only ADMIN can set product cost_price".into(),
            ));
        }
        if cmd.commercial_name.trim().is_empty() {
            return Err(CatalogError::InvalidInput(
                "commercial_name cannot be empty".into(),
            ));
        }
        if cmd.modality == ProductModality::Kit
            && (cmd.family_id.is_some()
                || cmd.genus_id.is_some()
                || cmd.species_id.is_some()
                || cmd.cultivar.is_some()
                || cmd.hybrid.is_some())
        {
            return Err(CatalogError::InvalidInput(
                "KIT products do not carry own taxonomy; taxonomy comes from components (DOM-02)"
                    .into(),
            ));
        }
        cmd.price.validate()?;

        self.repository
            .create_product(cmd, actor_id, request_id)
            .await
    }

    pub async fn update_product(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        product_id: Uuid,
        cmd: &UpdateProductCommand,
        request_id: Option<String>,
    ) -> Result<Product, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can update products".into(),
            ));
        }
        if cmd.cost_price_update.is_some() && actor_role != Role::Admin {
            return Err(CatalogError::Forbidden(
                "only ADMIN can modify product cost_price".into(),
            ));
        }
        if cmd.commercial_name.trim().is_empty() {
            return Err(CatalogError::InvalidInput(
                "commercial_name cannot be empty".into(),
            ));
        }
        if cmd.modality == ProductModality::Kit
            && (cmd.family_id.is_some()
                || cmd.genus_id.is_some()
                || cmd.species_id.is_some()
                || cmd.cultivar.is_some()
                || cmd.hybrid.is_some())
        {
            return Err(CatalogError::InvalidInput(
                "KIT products do not carry own taxonomy (DOM-02)".into(),
            ));
        }
        cmd.price.validate()?;

        self.repository
            .update_product(product_id, cmd, actor_id, request_id)
            .await
    }

    pub async fn transition_product_status(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        product_id: Uuid,
        target: ProductStatus,
        request_id: Option<String>,
    ) -> Result<Product, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can change product status".into(),
            ));
        }
        self.repository
            .transition_product_status(product_id, target, actor_id, request_id)
            .await
    }

    pub async fn delete_draft_product(
        &self,
        actor_role: Role,
        product_id: Uuid,
    ) -> Result<(), CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can delete draft products".into(),
            ));
        }
        self.repository.delete_draft_product(product_id).await
    }

    pub async fn set_kit_components(
        &self,
        actor_role: Role,
        kit_id: Uuid,
        components: &[KitComponentInput],
    ) -> Result<Product, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can edit kit composition".into(),
            ));
        }
        self.repository.set_kit_components(kit_id, components).await
    }

    pub async fn find_product_by_id(
        &self,
        product_id: Uuid,
    ) -> Result<Option<Product>, CatalogError> {
        self.repository.find_product_by_id(product_id).await
    }

    pub async fn find_active_product_by_slug(
        &self,
        slug: &str,
    ) -> Result<Option<Product>, CatalogError> {
        self.repository.find_active_product_by_slug(slug).await
    }

    pub async fn find_active_products_by_ids(
        &self,
        product_ids: &[Uuid],
    ) -> Result<Vec<Product>, CatalogError> {
        self.repository
            .find_active_products_by_ids(product_ids)
            .await
    }

    pub async fn list_admin_products(
        &self,
        filter: &AdminProductFilter,
    ) -> Result<PaginatedProducts, CatalogError> {
        self.repository.list_admin_products(filter).await
    }

    pub async fn list_public_products(
        &self,
        filter: &PublicProductFilter,
    ) -> Result<PaginatedProducts, CatalogError> {
        self.repository.list_public_products(filter).await
    }

    pub async fn add_product_image(
        &self,
        actor_role: Role,
        product_id: Uuid,
        cmd: &AddProductImageCommand,
    ) -> Result<ProductImage, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can upload product images".into(),
            ));
        }
        self.repository.add_product_image(product_id, cmd).await
    }

    pub async fn replace_product_image(
        &self,
        actor_role: Role,
        product_id: Uuid,
        image_id: Uuid,
        cmd: &ReplaceProductImageCommand,
    ) -> Result<(ProductImage, Uuid), CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can replace product images".into(),
            ));
        }
        self.repository
            .replace_product_image(product_id, image_id, cmd)
            .await
    }

    pub async fn reorder_product_images(
        &self,
        actor_role: Role,
        product_id: Uuid,
        ordered_image_ids: &[Uuid],
        primary_image_id: Option<Uuid>,
    ) -> Result<Vec<ProductImage>, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can reorder product images".into(),
            ));
        }
        self.repository
            .reorder_product_images(product_id, ordered_image_ids, primary_image_id)
            .await
    }

    pub async fn delete_product_image(
        &self,
        actor_role: Role,
        product_id: Uuid,
        image_id: Uuid,
    ) -> Result<Uuid, CatalogError> {
        if !actor_role.is_staff() {
            return Err(CatalogError::Forbidden(
                "only ADMIN or MANAGER can delete product images".into(),
            ));
        }
        self.repository
            .delete_product_image(product_id, image_id)
            .await
    }
}
