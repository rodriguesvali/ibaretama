use std::future::Future;

use uuid::Uuid;

use crate::catalog::domain::{
    CatalogError,
    product::Slug,
    stand::{Stand, StandStatus, normalize_youtube_url},
};
use crate::identity::domain::Role;
use crate::inventory::application::ports::InventoryRepository;

#[derive(Debug, Clone)]
pub struct CreateStandCommand {
    pub title: String,
    pub description: String,
    pub slug: Slug,
    pub youtube_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpdateStandCommand {
    pub title: String,
    pub description: String,
    pub slug: Slug,
    pub youtube_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DuplicateStandCommand {
    pub slug: Slug,
    pub title: Option<String>,
}

pub trait StandRepository: Send + Sync {
    fn create_stand(
        &self,
        cmd: &CreateStandCommand,
    ) -> impl Future<Output = Result<Stand, CatalogError>> + Send;

    fn update_stand(
        &self,
        stand_id: Uuid,
        cmd: &UpdateStandCommand,
    ) -> impl Future<Output = Result<Stand, CatalogError>> + Send;

    /// Sets a new cover storage key and returns `(updated_stand, previous_key_if_unreferenced)`.
    fn set_stand_cover(
        &self,
        stand_id: Uuid,
        cover_storage_key: Uuid,
    ) -> impl Future<Output = Result<(Stand, Option<Uuid>), CatalogError>> + Send;

    fn set_stand_items(
        &self,
        stand_id: Uuid,
        product_ids: &[Uuid],
    ) -> impl Future<Output = Result<Stand, CatalogError>> + Send;

    fn transition_stand_status(
        &self,
        stand_id: Uuid,
        target: StandStatus,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<Stand, CatalogError>> + Send;

    /// Deletes a never-published DRAFT stand and returns its cover key if no other stand references it.
    fn delete_draft_stand(
        &self,
        stand_id: Uuid,
    ) -> impl Future<Output = Result<Option<Uuid>, CatalogError>> + Send;

    fn duplicate_stand(
        &self,
        source_stand_id: Uuid,
        cmd: &DuplicateStandCommand,
    ) -> impl Future<Output = Result<Stand, CatalogError>> + Send;

    fn find_stand_by_id(
        &self,
        stand_id: Uuid,
    ) -> impl Future<Output = Result<Option<Stand>, CatalogError>> + Send;

    fn find_public_stand_by_slug(
        &self,
        slug: &str,
    ) -> impl Future<Output = Result<Option<Stand>, CatalogError>> + Send;

    fn list_admin_stands(
        &self,
        status: Option<StandStatus>,
    ) -> impl Future<Output = Result<Vec<Stand>, CatalogError>> + Send;

    fn list_published_stands(
        &self,
    ) -> impl Future<Output = Result<Vec<Stand>, CatalogError>> + Send;
}

#[derive(Debug, Clone)]
pub struct StandService<SR, IR> {
    stand_repo: SR,
    inventory_repo: IR,
}

impl<SR: StandRepository, IR: InventoryRepository> StandService<SR, IR> {
    pub fn new(stand_repo: SR, inventory_repo: IR) -> Self {
        Self {
            stand_repo,
            inventory_repo,
        }
    }

    pub async fn create_stand(
        &self,
        actor_role: Role,
        mut cmd: CreateStandCommand,
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;
        cmd.title = validate_title(&cmd.title)?;
        cmd.description = cmd.description.trim().to_string();
        cmd.youtube_url = normalize_youtube_url(cmd.youtube_url.as_deref())?;
        self.stand_repo.create_stand(&cmd).await
    }

    pub async fn update_stand(
        &self,
        actor_role: Role,
        stand_id: Uuid,
        mut cmd: UpdateStandCommand,
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;
        cmd.title = validate_title(&cmd.title)?;
        cmd.description = cmd.description.trim().to_string();
        cmd.youtube_url = normalize_youtube_url(cmd.youtube_url.as_deref())?;
        self.stand_repo.update_stand(stand_id, &cmd).await
    }

    pub async fn set_stand_cover(
        &self,
        actor_role: Role,
        stand_id: Uuid,
        cover_storage_key: Uuid,
    ) -> Result<(Stand, Option<Uuid>), CatalogError> {
        require_staff(actor_role)?;
        self.stand_repo
            .set_stand_cover(stand_id, cover_storage_key)
            .await
    }

    pub async fn set_stand_items(
        &self,
        actor_role: Role,
        stand_id: Uuid,
        product_ids: &[Uuid],
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;
        let mut seen = std::collections::HashSet::with_capacity(product_ids.len());
        for pid in product_ids {
            if !seen.insert(*pid) {
                return Err(CatalogError::InvalidInput(
                    "duplicate product_id in stand items".into(),
                ));
            }
        }
        self.stand_repo.set_stand_items(stand_id, product_ids).await
    }

    /// DOM-05 / DOM-06: Publishes a DRAFT stand or reactivates a SUSPENDED stand.
    /// Consults Inventory context to verify at least one ACTIVE associated product has positive available stock.
    pub async fn publish_stand(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        stand_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;

        let stand = self
            .stand_repo
            .find_stand_by_id(stand_id)
            .await?
            .ok_or_else(|| CatalogError::NotFound("stand not found".into()))?;

        if !stand.status.can_transition_to(StandStatus::Published) {
            return Err(CatalogError::Conflict(format!(
                "cannot publish stand from status {}",
                stand.status.as_str()
            )));
        }

        stand.validate_publish_prerequisites()?;

        let active_ids = stand.active_product_ids();
        let availabilities = self
            .inventory_repo
            .list_availabilities(&active_ids)
            .await
            .map_err(|err| CatalogError::Internal(err.to_string()))?;

        let has_available_stock = active_ids.iter().any(|pid| {
            availabilities
                .get(pid)
                .is_some_and(|snap| snap.available_qty > 0)
        });

        if !has_available_stock {
            return Err(CatalogError::Conflict(
                "stand requires at least one ACTIVE product with positive available stock to publish (DOM-06)"
                    .into(),
            ));
        }

        self.stand_repo
            .transition_stand_status(stand_id, StandStatus::Published, actor_id, request_id)
            .await
    }

    pub async fn suspend_stand(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        stand_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;
        self.stand_repo
            .transition_stand_status(stand_id, StandStatus::Suspended, actor_id, request_id)
            .await
    }

    pub async fn close_stand(
        &self,
        actor_id: Uuid,
        actor_role: Role,
        stand_id: Uuid,
        request_id: Option<String>,
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;
        self.stand_repo
            .transition_stand_status(stand_id, StandStatus::Closed, actor_id, request_id)
            .await
    }

    pub async fn delete_draft_stand(
        &self,
        actor_role: Role,
        stand_id: Uuid,
    ) -> Result<Option<Uuid>, CatalogError> {
        require_staff(actor_role)?;
        self.stand_repo.delete_draft_stand(stand_id).await
    }

    pub async fn duplicate_stand(
        &self,
        actor_role: Role,
        source_stand_id: Uuid,
        mut cmd: DuplicateStandCommand,
    ) -> Result<Stand, CatalogError> {
        require_staff(actor_role)?;
        if let Some(ref title) = cmd.title {
            cmd.title = Some(validate_title(title)?);
        }
        self.stand_repo.duplicate_stand(source_stand_id, &cmd).await
    }

    pub async fn find_stand_by_id(&self, stand_id: Uuid) -> Result<Option<Stand>, CatalogError> {
        self.stand_repo.find_stand_by_id(stand_id).await
    }

    pub async fn find_public_stand_by_slug(
        &self,
        slug: &str,
    ) -> Result<Option<Stand>, CatalogError> {
        self.stand_repo.find_public_stand_by_slug(slug).await
    }

    pub async fn list_admin_stands(
        &self,
        status: Option<StandStatus>,
    ) -> Result<Vec<Stand>, CatalogError> {
        self.stand_repo.list_admin_stands(status).await
    }

    pub async fn list_published_stands(&self) -> Result<Vec<Stand>, CatalogError> {
        self.stand_repo.list_published_stands().await
    }
}

fn require_staff(role: Role) -> Result<(), CatalogError> {
    if !role.is_staff() {
        return Err(CatalogError::Forbidden(
            "only ADMIN or MANAGER can manage stands".into(),
        ));
    }
    Ok(())
}

fn validate_title(raw: &str) -> Result<String, CatalogError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CatalogError::InvalidInput(
            "stand title cannot be empty".into(),
        ));
    }
    Ok(trimmed.to_string())
}
