use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::domain::{
    CatalogError,
    product::{ProductStatus, Slug},
};

/// DOM-06: Stand virtual lifecycle states (`CLOSED` is terminal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StandStatus {
    Draft,
    Published,
    Suspended,
    Closed,
}

impl StandStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "DRAFT",
            Self::Published => "PUBLISHED",
            Self::Suspended => "SUSPENDED",
            Self::Closed => "CLOSED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "DRAFT" => Ok(Self::Draft),
            "PUBLISHED" => Ok(Self::Published),
            "SUSPENDED" => Ok(Self::Suspended),
            "CLOSED" => Ok(Self::Closed),
            other => Err(CatalogError::InvalidInput(format!(
                "invalid stand status: '{other}'"
            ))),
        }
    }

    /// DOM-06 transition matrix:
    /// - DRAFT -> PUBLISHED
    /// - PUBLISHED -> SUSPENDED | CLOSED
    /// - SUSPENDED -> PUBLISHED | CLOSED
    /// - CLOSED -> none (terminal)
    pub fn can_transition_to(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Draft, Self::Published)
                | (Self::Published, Self::Suspended | Self::Closed)
                | (Self::Suspended, Self::Published | Self::Closed)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandItem {
    pub product_id: Uuid,
    pub position: i32,
    pub product_status: ProductStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stand {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub slug: Slug,
    pub status: StandStatus,
    pub has_ever_been_published: bool,
    pub cover_storage_key: Option<Uuid>,
    pub youtube_url: Option<String>,
    pub items: Vec<StandItem>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Stand {
    /// DOM-05 / DOM-06: Checks structural prerequisites before publication or reactivation.
    /// Positive available stock check against Inventory is enforced by `StandService`.
    pub fn validate_publish_prerequisites(&self) -> Result<(), CatalogError> {
        if self.title.trim().is_empty() {
            return Err(CatalogError::InvalidInput(
                "stand title is required to publish (DOM-05)".into(),
            ));
        }
        if self.description.trim().is_empty() {
            return Err(CatalogError::InvalidInput(
                "stand description is required to publish (DOM-05)".into(),
            ));
        }
        if self.cover_storage_key.is_none() {
            return Err(CatalogError::Conflict(
                "stand requires a cover photograph before publishing (DOM-05)".into(),
            ));
        }
        if self.items.is_empty() {
            return Err(CatalogError::Conflict(
                "stand requires at least one associated product before publishing (DOM-05)".into(),
            ));
        }
        if !self
            .items
            .iter()
            .any(|item| item.product_status == ProductStatus::Active)
        {
            return Err(CatalogError::Conflict(
                "stand requires at least one ACTIVE product before publishing (DOM-06)".into(),
            ));
        }
        Ok(())
    }

    pub fn validate_slug_change(&self, next_slug: &Slug) -> Result<(), CatalogError> {
        if self.has_ever_been_published && &self.slug != next_slug {
            return Err(CatalogError::Conflict(
                "stand slug is immutable after first publication (DOM-06)".into(),
            ));
        }
        Ok(())
    }

    pub fn can_be_deleted(&self) -> bool {
        self.status == StandStatus::Draft && !self.has_ever_been_published
    }

    pub fn active_product_ids(&self) -> Vec<Uuid> {
        self.items
            .iter()
            .filter(|item| item.product_status == ProductStatus::Active)
            .map(|item| item.product_id)
            .collect()
    }
}

/// Validates optional YouTube URL (https://youtube.com/... or https://youtu.be/...) preventing javascript:/data: XSS.
pub fn normalize_youtube_url(raw: Option<&str>) -> Result<Option<String>, CatalogError> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };

    if trimmed.len() > 500 || trimmed.chars().any(char::is_whitespace) {
        return Err(CatalogError::InvalidInput(
            "invalid youtube_url format".into(),
        ));
    }

    let lower = trimmed.to_ascii_lowercase();
    let allowed = lower.starts_with("https://www.youtube.com/")
        || lower.starts_with("https://youtube.com/")
        || lower.starts_with("https://m.youtube.com/")
        || lower.starts_with("https://youtu.be/");

    if !allowed {
        return Err(CatalogError::InvalidInput(
            "youtube_url must be a valid https:// YouTube link".into(),
        ));
    }

    Ok(Some(trimmed.to_string()))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::{Stand, StandItem, StandStatus, normalize_youtube_url};
    use crate::catalog::domain::product::{ProductStatus, Slug};

    fn sample_stand() -> Stand {
        let now = Utc::now();
        Stand {
            id: Uuid::new_v4(),
            title: "Stand Colecao Verao".into(),
            description: "Selecao especial em raiz nua".into(),
            slug: Slug::parse("stand-colecao-verao").unwrap(),
            status: StandStatus::Draft,
            has_ever_been_published: false,
            cover_storage_key: Some(Uuid::new_v4()),
            youtube_url: None,
            items: vec![StandItem {
                product_id: Uuid::new_v4(),
                position: 0,
                product_status: ProductStatus::Active,
            }],
            published_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn enforces_dom_06_fsm_transitions_and_terminal_closed() {
        assert!(StandStatus::Draft.can_transition_to(StandStatus::Published));
        assert!(!StandStatus::Draft.can_transition_to(StandStatus::Suspended));
        assert!(!StandStatus::Draft.can_transition_to(StandStatus::Closed));

        assert!(StandStatus::Published.can_transition_to(StandStatus::Suspended));
        assert!(StandStatus::Published.can_transition_to(StandStatus::Closed));
        assert!(!StandStatus::Published.can_transition_to(StandStatus::Draft));

        assert!(StandStatus::Suspended.can_transition_to(StandStatus::Published));
        assert!(StandStatus::Suspended.can_transition_to(StandStatus::Closed));

        assert!(!StandStatus::Closed.can_transition_to(StandStatus::Published));
        assert!(!StandStatus::Closed.can_transition_to(StandStatus::Suspended));
        assert!(!StandStatus::Closed.can_transition_to(StandStatus::Draft));
    }

    #[test]
    fn enforces_publish_prerequisites_slug_immutability_and_safe_youtube_url() {
        let mut stand = sample_stand();
        assert!(stand.validate_publish_prerequisites().is_ok());
        assert!(stand.can_be_deleted());

        stand.cover_storage_key = None;
        assert!(stand.validate_publish_prerequisites().is_err());
        stand.cover_storage_key = Some(Uuid::new_v4());

        stand.items[0].product_status = ProductStatus::Draft;
        assert!(stand.validate_publish_prerequisites().is_err());

        stand.has_ever_been_published = true;
        assert!(!stand.can_be_deleted());
        let other_slug = Slug::parse("outro-slug").unwrap();
        assert!(stand.validate_slug_change(&other_slug).is_err());
        assert!(stand.validate_slug_change(&stand.slug.clone()).is_ok());

        assert!(normalize_youtube_url(Some("https://youtu.be/abc123")).is_ok());
        assert!(normalize_youtube_url(Some("https://www.youtube.com/watch?v=abc")).is_ok());
        assert!(normalize_youtube_url(Some("javascript:alert(1)")).is_err());
        assert!(normalize_youtube_url(Some("http://youtube.com/watch?v=abc")).is_err());
    }
}
