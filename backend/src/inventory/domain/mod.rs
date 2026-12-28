pub mod operations;
pub mod reservation;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PublicAvailability {
    Available,
    LowStock,
    UniqueAvailable,
    OutOfStock,
}

impl PublicAvailability {
    /// DOM-09 simplified public availability badge (never leaks exact admin counts).
    pub fn from_single(available_qty: i32, is_unique: bool) -> Self {
        if available_qty <= 0 {
            Self::OutOfStock
        } else if is_unique {
            Self::UniqueAvailable
        } else if available_qty <= 3 {
            Self::LowStock
        } else {
            Self::Available
        }
    }

    pub fn from_kit(available_kits: i32) -> Self {
        if available_kits <= 0 {
            Self::OutOfStock
        } else if available_kits <= 3 {
            Self::LowStock
        } else {
            Self::Available
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StockBalance {
    pub physical: i32,
    pub reserved: i32,
    pub sold: i32,
}

impl StockBalance {
    pub fn new(physical: i32, reserved: i32, sold: i32) -> Result<Self, InventoryError> {
        if physical < 0 || reserved < 0 || sold < 0 {
            return Err(InventoryError::InvalidInput(
                "stock balances cannot be negative".into(),
            ));
        }
        if physical < reserved + sold {
            return Err(InventoryError::InvalidInput(
                "physical stock cannot be less than reserved + sold".into(),
            ));
        }
        Ok(Self {
            physical,
            reserved,
            sold,
        })
    }

    pub fn zero() -> Self {
        Self {
            physical: 0,
            reserved: 0,
            sold: 0,
        }
    }

    pub fn available(self) -> i32 {
        self.physical - self.reserved - self.sold
    }

    pub fn apply_initial_entry(quantity: i32, is_unique: bool) -> Result<Self, InventoryError> {
        if quantity <= 0 {
            return Err(InventoryError::InvalidInput(
                "initial entry quantity must be positive".into(),
            ));
        }
        if is_unique && quantity > 1 {
            return Err(InventoryError::InvalidInput(
                "UNIQUE product cannot exceed 1 physical unit".into(),
            ));
        }
        Self::new(quantity, 0, 0)
    }
}

/// DOM-04: Derives kit availability as min(floor(component_available / required_qty)).
/// Any inactive or missing component immediately yields 0 available kits.
pub fn derive_kit_availability(components: &[(i32, i32, bool)]) -> i32 {
    if components.is_empty() {
        return 0;
    }

    components
        .iter()
        .map(|&(available_qty, required_qty, is_active)| {
            if !is_active || required_qty <= 0 || available_qty <= 0 {
                0
            } else {
                available_qty / required_qty
            }
        })
        .min()
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductAvailabilitySnapshot {
    pub product_id: Uuid,
    pub available_qty: i32,
    pub public_availability: PublicAvailability,
    pub stock_balance: Option<StockBalance>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialEntryResult {
    pub product_id: Uuid,
    pub movement_id: Uuid,
    pub balance: StockBalance,
}

#[derive(Debug, Error)]
pub enum InventoryError {
    #[error("invalid inventory input: {0}")]
    InvalidInput(String),
    #[error("product not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error(
        "payment verified after terminal reservation release; financial exception required: {0}"
    )]
    LatePaymentAfterRelease(String),
    #[error("kits do not hold independent inventory; stock is derived from components")]
    KitHasNoOwnStock,
    #[error("internal inventory error: {0}")]
    Internal(String),
}

#[cfg(test)]
mod tests {
    use super::{PublicAvailability, StockBalance, derive_kit_availability};

    #[test]
    fn stock_balance_enforces_invariants_and_unique_cap() {
        assert!(StockBalance::apply_initial_entry(0, false).is_err());
        assert!(StockBalance::apply_initial_entry(2, true).is_err());

        let unique = StockBalance::apply_initial_entry(1, true).expect("unique 1 unit valid");
        assert_eq!(unique.available(), 1);
        assert_eq!(
            PublicAvailability::from_single(unique.available(), true),
            PublicAvailability::UniqueAvailable
        );

        assert_eq!(
            PublicAvailability::from_single(3, false),
            PublicAvailability::LowStock
        );
        assert_eq!(
            PublicAvailability::from_single(4, false),
            PublicAvailability::Available
        );
        assert_eq!(
            PublicAvailability::from_single(0, false),
            PublicAvailability::OutOfStock
        );
    }

    #[test]
    fn derives_kit_availability_from_limiting_active_component() {
        assert_eq!(derive_kit_availability(&[]), 0);
        // Component 1: 10 avail / 2 req = 5; Component 2: 7 avail / 3 req = 2 -> min = 2
        assert_eq!(derive_kit_availability(&[(10, 2, true), (7, 3, true)]), 2);
        // Any inactive component zeroes kit availability
        assert_eq!(derive_kit_availability(&[(10, 2, true), (7, 3, false)]), 0);
        // Unique component (1 avail / 1 req) limits kit to 1
        assert_eq!(derive_kit_availability(&[(10, 1, true), (1, 1, true)]), 1);
    }
}
