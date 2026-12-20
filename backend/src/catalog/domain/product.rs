use std::collections::HashSet;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::catalog::domain::{CatalogError, money::ProductPrice};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct Sku(String);

impl Sku {
    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        let normalized = raw.trim().to_ascii_uppercase();
        if !(2..=64).contains(&normalized.len())
            || !normalized
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(CatalogError::InvalidInput(
                "sku must be 2-64 ASCII alphanumeric characters, '-' or '_'".into(),
            ));
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct Slug(String);

impl Slug {
    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        let normalized = raw.trim().to_ascii_lowercase();
        let valid_chars = normalized
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');

        if !(2..=120).contains(&normalized.len())
            || !valid_chars
            || normalized.starts_with('-')
            || normalized.ends_with('-')
            || normalized.contains("--")
        {
            return Err(CatalogError::InvalidInput(
                "slug must be 2-120 lowercase ASCII letters, digits or single hyphens".into(),
            ));
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub fn normalize_taxonomy_name(raw: &str) -> Result<(String, String), CatalogError> {
    let trimmed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() || trimmed.len() > 120 {
        return Err(CatalogError::InvalidInput(
            "taxonomy name must be between 1 and 120 characters".into(),
        ));
    }
    let normalized = trimmed.to_lowercase();
    Ok((trimmed, normalized))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProductModality {
    Standard,
    Unique,
    Kit,
}

impl ProductModality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "STANDARD",
            Self::Unique => "UNIQUE",
            Self::Kit => "KIT",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        match raw {
            "STANDARD" => Ok(Self::Standard),
            "UNIQUE" => Ok(Self::Unique),
            "KIT" => Ok(Self::Kit),
            _ => Err(CatalogError::InvalidInput(format!(
                "invalid product modality: {raw}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProductStatus {
    Draft,
    Active,
    Inactive,
    Archived,
}

impl ProductStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "DRAFT",
            Self::Active => "ACTIVE",
            Self::Inactive => "INACTIVE",
            Self::Archived => "ARCHIVED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        match raw {
            "DRAFT" => Ok(Self::Draft),
            "ACTIVE" => Ok(Self::Active),
            "INACTIVE" => Ok(Self::Inactive),
            "ARCHIVED" => Ok(Self::Archived),
            _ => Err(CatalogError::InvalidInput(format!(
                "invalid product status: {raw}"
            ))),
        }
    }

    /// DOM-01.4 FSM: DRAFT->ACTIVE; ACTIVE->INACTIVE|ARCHIVED; INACTIVE->ACTIVE|ARCHIVED; ARCHIVED terminal.
    pub fn can_transition_to(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Draft, Self::Active)
                | (Self::Active, Self::Inactive | Self::Archived)
                | (Self::Inactive, Self::Active | Self::Archived)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TriStateFlag {
    Yes,
    No,
    Unknown,
}

impl TriStateFlag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "YES",
            Self::No => "NO",
            Self::Unknown => "UNKNOWN",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        match raw {
            "YES" => Ok(Self::Yes),
            "NO" => Ok(Self::No),
            "UNKNOWN" => Ok(Self::Unknown),
            _ => Err(CatalogError::InvalidInput(format!(
                "invalid tri-state flag: {raw}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ImageRepresentationKind {
    Real,
    Representative,
}

impl ImageRepresentationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Real => "REAL",
            Self::Representative => "REPRESENTATIVE",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        match raw {
            "REAL" => Ok(Self::Real),
            "REPRESENTATIVE" => Ok(Self::Representative),
            _ => Err(CatalogError::InvalidInput(format!(
                "invalid image representation kind: {raw}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KitComponentSpec {
    pub component_id: Uuid,
    pub component_modality: ProductModality,
    pub quantity: i32,
}

/// DOM-04.1..04.3: validates kit composition invariants.
pub fn validate_kit_composition(
    kit_id: Uuid,
    components: &[KitComponentSpec],
) -> Result<(), CatalogError> {
    let mut seen = HashSet::with_capacity(components.len());
    let mut total_units: i32 = 0;

    for comp in components {
        if comp.component_id == kit_id {
            return Err(CatalogError::InvalidInput(
                "kit cannot reference itself as a component".into(),
            ));
        }
        if !seen.insert(comp.component_id) {
            return Err(CatalogError::InvalidInput(
                "kit cannot contain duplicate component products".into(),
            ));
        }
        if comp.component_modality == ProductModality::Kit {
            return Err(CatalogError::InvalidInput(
                "nested kits are not allowed in the MVP (DOM-04)".into(),
            ));
        }
        if comp.quantity <= 0 {
            return Err(CatalogError::InvalidInput(
                "kit component quantity must be a positive integer".into(),
            ));
        }
        if comp.component_modality == ProductModality::Unique && comp.quantity > 1 {
            return Err(CatalogError::InvalidInput(
                "UNIQUE component cannot have quantity greater than 1 in a kit".into(),
            ));
        }
        total_units = total_units.saturating_add(comp.quantity);
    }

    if total_units < 2 {
        return Err(CatalogError::InvalidInput(
            "kit must contain at least 2 total plant units (DOM-04)".into(),
        ));
    }

    Ok(())
}

pub struct ActivationCheck<'a> {
    pub product_id: Uuid,
    pub commercial_name: &'a str,
    pub description: &'a str,
    pub modality: ProductModality,
    pub family_id: Option<Uuid>,
    pub genus_id: Option<Uuid>,
    pub species_id: Option<Uuid>,
    pub cultivar: Option<&'a str>,
    pub hybrid: Option<&'a str>,
    pub price: ProductPrice,
    pub weight_grams: Option<i32>,
    pub length_cm: Option<Decimal>,
    pub width_cm: Option<Decimal>,
    pub height_cm: Option<Decimal>,
    pub image_kinds: &'a [ImageRepresentationKind],
    pub kit_components: &'a [KitComponentSpec],
}

/// DOM-01..04 & DOM-09: validates all requirements before activating or reactivating a product.
/// Intentionally does NOT require positive stock (DOM-01.5).
pub fn validate_product_activation(input: &ActivationCheck<'_>) -> Result<(), CatalogError> {
    if input.commercial_name.trim().is_empty() {
        return Err(CatalogError::InvalidInput(
            "commercial_name is required for activation".into(),
        ));
    }
    if input.description.trim().is_empty() {
        return Err(CatalogError::InvalidInput(
            "description is required for activation".into(),
        ));
    }

    if input.price.regular.is_none() {
        return Err(CatalogError::InvalidInput(
            "positive regular price is required for activation (DOM-09)".into(),
        ));
    }
    input.price.validate()?;

    let valid_dimensions = input.weight_grams.is_some_and(|w| w > 0)
        && input.length_cm.is_some_and(|d| d > Decimal::ZERO)
        && input.width_cm.is_some_and(|d| d > Decimal::ZERO)
        && input.height_cm.is_some_and(|d| d > Decimal::ZERO);
    if !valid_dimensions {
        return Err(CatalogError::InvalidInput(
            "weight_grams and positive dimensions (length/width/height cm) are required for activation (DOM-02)".into(),
        ));
    }

    if !(1..=6).contains(&input.image_kinds.len()) {
        return Err(CatalogError::InvalidInput(
            "commercializable product must have between 1 and 6 photographs (DOM-03)".into(),
        ));
    }

    match input.modality {
        ProductModality::Standard | ProductModality::Unique => {
            if input.family_id.is_none() || input.genus_id.is_none() {
                return Err(CatalogError::InvalidInput(
                    "family and genus are required for single plants (DOM-02)".into(),
                ));
            }
            let has_species_or_cultivar_or_hybrid = input.species_id.is_some()
                || input.cultivar.is_some_and(|c| !c.trim().is_empty())
                || input.hybrid.is_some_and(|h| !h.trim().is_empty());
            if !has_species_or_cultivar_or_hybrid {
                return Err(CatalogError::InvalidInput(
                    "species is required for single plants unless cultivar or hybrid is specified (DOM-02)".into(),
                ));
            }
            if input.modality == ProductModality::Unique
                && input
                    .image_kinds
                    .iter()
                    .any(|kind| *kind != ImageRepresentationKind::Real)
            {
                return Err(CatalogError::InvalidInput(
                    "UNIQUE product photographs must all be marked as REAL (DOM-03)".into(),
                ));
            }
        }
        ProductModality::Kit => {
            validate_kit_composition(input.product_id, input.kit_components)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use uuid::Uuid;

    use super::{
        ActivationCheck, ImageRepresentationKind, KitComponentSpec, ProductModality, ProductStatus,
        Sku, Slug, validate_kit_composition, validate_product_activation,
    };
    use crate::catalog::domain::money::{Money, ProductPrice};

    #[test]
    fn validates_sku_slug_and_product_fsm_transitions() {
        assert_eq!(Sku::parse(" suc-01 ").unwrap().as_str(), "SUC-01");
        assert!(Sku::parse("a").is_err());
        assert_eq!(
            Slug::parse("echeveria-lola").unwrap().as_str(),
            "echeveria-lola"
        );
        assert!(Slug::parse("Bad--Slug").is_err());

        assert!(ProductStatus::Draft.can_transition_to(ProductStatus::Active));
        assert!(!ProductStatus::Draft.can_transition_to(ProductStatus::Archived));
        assert!(ProductStatus::Active.can_transition_to(ProductStatus::Inactive));
        assert!(ProductStatus::Active.can_transition_to(ProductStatus::Archived));
        assert!(ProductStatus::Inactive.can_transition_to(ProductStatus::Active));
        assert!(!ProductStatus::Archived.can_transition_to(ProductStatus::Active));
    }

    #[test]
    fn enforces_kit_composition_rules_dom_04() {
        let kit_id = Uuid::new_v4();
        let c1 = Uuid::new_v4();
        let c2 = Uuid::new_v4();

        // Single unit total rejected
        assert!(
            validate_kit_composition(
                kit_id,
                &[KitComponentSpec {
                    component_id: c1,
                    component_modality: ProductModality::Standard,
                    quantity: 1,
                }]
            )
            .is_err()
        );

        // Nested kit rejected
        assert!(
            validate_kit_composition(
                kit_id,
                &[KitComponentSpec {
                    component_id: c1,
                    component_modality: ProductModality::Kit,
                    quantity: 2,
                }]
            )
            .is_err()
        );

        // UNIQUE qty > 1 rejected
        assert!(
            validate_kit_composition(
                kit_id,
                &[KitComponentSpec {
                    component_id: c1,
                    component_modality: ProductModality::Unique,
                    quantity: 2,
                }]
            )
            .is_err()
        );

        // Valid mix of 1 UNIQUE + 1 STANDARD succeeds
        assert!(
            validate_kit_composition(
                kit_id,
                &[
                    KitComponentSpec {
                        component_id: c1,
                        component_modality: ProductModality::Unique,
                        quantity: 1,
                    },
                    KitComponentSpec {
                        component_id: c2,
                        component_modality: ProductModality::Standard,
                        quantity: 1,
                    },
                ]
            )
            .is_ok()
        );
    }

    #[test]
    fn enforces_unique_real_photo_and_cultivar_species_exemption_on_activation() {
        let base_price = ProductPrice {
            regular: Some(Money::parse_positive("65.00").unwrap()),
            promo: None,
            promo_starts_at: None,
            promo_ends_at: None,
        };

        // UNIQUE with cultivar (no species) + REAL photo -> valid
        let valid_unique = ActivationCheck {
            product_id: Uuid::new_v4(),
            commercial_name: "Echeveria Lola Matriz",
            description: "Exemplar unico em raiz nua",
            modality: ProductModality::Unique,
            family_id: Some(Uuid::new_v4()),
            genus_id: Some(Uuid::new_v4()),
            species_id: None,
            cultivar: Some("Lola"),
            hybrid: None,
            price: base_price,
            weight_grams: Some(150),
            length_cm: Some(Decimal::new(12, 0)),
            width_cm: Some(Decimal::new(12, 0)),
            height_cm: Some(Decimal::new(10, 0)),
            image_kinds: &[ImageRepresentationKind::Real],
            kit_components: &[],
        };
        assert!(validate_product_activation(&valid_unique).is_ok());

        // UNIQUE with REPRESENTATIVE photo -> rejected (DOM-03)
        let bad_photo = ActivationCheck {
            image_kinds: &[ImageRepresentationKind::Representative],
            ..valid_unique
        };
        assert!(validate_product_activation(&bad_photo).is_err());

        // Without photo -> rejected (DOM-03)
        let no_photo = ActivationCheck {
            image_kinds: &[],
            ..valid_unique
        };
        assert!(validate_product_activation(&no_photo).is_err());
    }
}
