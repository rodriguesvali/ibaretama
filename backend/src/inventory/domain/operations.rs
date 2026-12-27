use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::inventory::domain::{InventoryError, StockBalance};

pub const MIN_RESERVATION_TTL_MINUTES: i32 = 5;
pub const MAX_RESERVATION_TTL_MINUTES: i32 = 120;
pub const DEFAULT_RESERVATION_TTL_MINUTES: i32 = 30;

/// Full 5-bucket materialized inventory balance per single SKU (DOM-07 / LOG-06 / DAT-02).
/// `available = physical - reserved - sold` (commitments in deficit are tracked explicitly outside apt balances).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InventoryBalances {
    pub physical: i32,
    pub reserved: i32,
    pub sold: i32,
    pub reserved_deficit: i32,
    pub sold_deficit: i32,
}

impl InventoryBalances {
    pub fn new(
        physical: i32,
        reserved: i32,
        sold: i32,
        reserved_deficit: i32,
        sold_deficit: i32,
    ) -> Result<Self, InventoryError> {
        if physical < 0 || reserved < 0 || sold < 0 || reserved_deficit < 0 || sold_deficit < 0 {
            return Err(InventoryError::InvalidInput(
                "inventory balances and deficits cannot be negative".into(),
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
            reserved_deficit,
            sold_deficit,
        })
    }

    pub fn zero() -> Self {
        Self {
            physical: 0,
            reserved: 0,
            sold: 0,
            reserved_deficit: 0,
            sold_deficit: 0,
        }
    }

    pub fn available(self) -> i32 {
        self.physical - self.reserved - self.sold
    }

    pub fn to_stock_balance(self) -> StockBalance {
        StockBalance {
            physical: self.physical,
            reserved: self.reserved,
            sold: self.sold,
        }
    }

    /// DOM-07: Restock is allowed for STANDARD products; strictly forbidden for UNIQUE products.
    pub fn apply_restock(self, quantity: i32, is_unique: bool) -> Result<Self, InventoryError> {
        require_positive(quantity, "restock")?;
        if is_unique {
            return Err(InventoryError::Conflict(
                "UNIQUE product cannot be restocked with another specimen (DOM-07)".into(),
            ));
        }
        let next_physical = self
            .physical
            .checked_add(quantity)
            .ok_or_else(|| InventoryError::InvalidInput("physical stock overflow".into()))?;
        Self::new(
            next_physical,
            self.reserved,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// DOM-07 / LOG-06: Removes free (uncommitted) commercial units (LOSS, ADJUSTMENT_OUT, QUARANTINE_OUT, TRANSFER_OUT).
    pub fn apply_free_outflow(self, quantity: i32, op_name: &str) -> Result<Self, InventoryError> {
        require_positive(quantity, op_name)?;
        if self.available() < quantity {
            return Err(InventoryError::Conflict(format!(
                "insufficient available stock for {op_name}: available {}, requested {quantity}",
                self.available()
            )));
        }
        Self::new(
            self.physical - quantity,
            self.reserved,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// DOM-07: Returns sellable units to physical stock (UNIQUE remains capped at 1 unit).
    pub fn apply_return(self, quantity: i32, is_unique: bool) -> Result<Self, InventoryError> {
        require_positive(quantity, "return")?;
        let next_physical = self
            .physical
            .checked_add(quantity)
            .ok_or_else(|| InventoryError::InvalidInput("physical stock overflow".into()))?;
        if is_unique && next_physical > 1 {
            return Err(InventoryError::Conflict(
                "UNIQUE product cannot exceed 1 physical unit (DOM-07)".into(),
            ));
        }
        Self::new(
            next_physical,
            self.reserved,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// DOM-07: Positive inventory adjustment (UNIQUE capped at 1 unit and cannot restock sold specimen).
    pub fn apply_adjustment_in(
        self,
        quantity: i32,
        is_unique: bool,
    ) -> Result<Self, InventoryError> {
        require_positive(quantity, "adjustment_in")?;
        let next_physical = self
            .physical
            .checked_add(quantity)
            .ok_or_else(|| InventoryError::InvalidInput("physical stock overflow".into()))?;
        if is_unique && (next_physical > 1 || self.sold > 0 || self.sold_deficit > 0) {
            return Err(InventoryError::Conflict(
                "UNIQUE product cannot exceed 1 unit or be restocked after sale (DOM-07)".into(),
            ));
        }
        Self::new(
            next_physical,
            self.reserved,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// LOG-06: Returns recovered specimen(s) from quarantine back to apt commercial stock.
    pub fn apply_quarantine_in(
        self,
        quantity: i32,
        is_unique: bool,
    ) -> Result<Self, InventoryError> {
        require_positive(quantity, "quarantine_in")?;
        let next_physical = self
            .physical
            .checked_add(quantity)
            .ok_or_else(|| InventoryError::InvalidInput("physical stock overflow".into()))?;
        if is_unique && next_physical > 1 {
            return Err(InventoryError::Conflict(
                "UNIQUE product cannot exceed 1 physical unit (DOM-07)".into(),
            ));
        }
        Self::new(
            next_physical,
            self.reserved,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// LOG-06: Incoming correlated SKU transfer (UNIQUE destination cannot exceed 1 unit or already be committed).
    pub fn apply_transfer_in(self, quantity: i32, is_unique: bool) -> Result<Self, InventoryError> {
        require_positive(quantity, "transfer_in")?;
        let next_physical = self
            .physical
            .checked_add(quantity)
            .ok_or_else(|| InventoryError::InvalidInput("physical stock overflow".into()))?;
        if is_unique
            && (next_physical > 1 || self.reserved > 0 || self.sold > 0 || self.sold_deficit > 0)
        {
            return Err(InventoryError::Conflict(
                "UNIQUE destination SKU cannot exceed 1 unit or receive stock while committed (DOM-07)"
                    .into(),
            ));
        }
        Self::new(
            next_physical,
            self.reserved,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// LOG-06: Loss of committed (reserved or sold) specimen.
    /// Removes apt physical stock and reclassifies the affected commitment as explicit deficit
    /// without altering available stock (never creates fictitious available units).
    pub fn apply_committed_loss(
        self,
        quantity: i32,
        pool: CommittedPool,
    ) -> Result<Self, InventoryError> {
        require_positive(quantity, "committed_loss")?;
        match pool {
            CommittedPool::Reserved => {
                if self.reserved < quantity {
                    return Err(InventoryError::Conflict(format!(
                        "insufficient reserved stock for committed loss: reserved {}, requested {quantity}",
                        self.reserved
                    )));
                }
                Self::new(
                    self.physical - quantity,
                    self.reserved - quantity,
                    self.sold,
                    self.reserved_deficit + quantity,
                    self.sold_deficit,
                )
            }
            CommittedPool::Sold => {
                if self.sold < quantity {
                    return Err(InventoryError::Conflict(format!(
                        "insufficient sold stock for committed loss: sold {}, requested {quantity}",
                        self.sold
                    )));
                }
                Self::new(
                    self.physical - quantity,
                    self.reserved,
                    self.sold - quantity,
                    self.reserved_deficit,
                    self.sold_deficit + quantity,
                )
            }
        }
    }

    /// LOG-06: Reallocates available STANDARD units to cover an explicit reserved or sold deficit.
    /// Strictly forbidden for UNIQUE specimens (requires customer decision / refund).
    pub fn apply_reallocate_deficit(
        self,
        quantity: i32,
        pool: CommittedPool,
        is_unique: bool,
    ) -> Result<Self, InventoryError> {
        require_positive(quantity, "reallocate_deficit")?;
        if is_unique {
            return Err(InventoryError::Conflict(
                "UNIQUE deficit cannot be reallocated unilaterally; requires customer resolution or refund (LOG-06)"
                    .into(),
            ));
        }
        if self.available() < quantity {
            return Err(InventoryError::Conflict(format!(
                "insufficient available stock to reallocate deficit: available {}, requested {quantity}",
                self.available()
            )));
        }
        match pool {
            CommittedPool::Reserved => {
                if self.reserved_deficit < quantity {
                    return Err(InventoryError::Conflict(format!(
                        "reserved deficit ({}) is smaller than requested reallocation ({quantity})",
                        self.reserved_deficit
                    )));
                }
                Self::new(
                    self.physical,
                    self.reserved + quantity,
                    self.sold,
                    self.reserved_deficit - quantity,
                    self.sold_deficit,
                )
            }
            CommittedPool::Sold => {
                if self.sold_deficit < quantity {
                    return Err(InventoryError::Conflict(format!(
                        "sold deficit ({}) is smaller than requested reallocation ({quantity})",
                        self.sold_deficit
                    )));
                }
                Self::new(
                    self.physical,
                    self.reserved,
                    self.sold + quantity,
                    self.reserved_deficit,
                    self.sold_deficit - quantity,
                )
            }
        }
    }

    /// DOM-07 / DOM-08: Reserves available units without reducing physical stock.
    pub fn apply_reserve(self, quantity: i32) -> Result<Self, InventoryError> {
        require_positive(quantity, "reserve")?;
        if self.available() < quantity {
            return Err(InventoryError::Conflict(format!(
                "insufficient available stock to reserve: available {}, requested {quantity}",
                self.available()
            )));
        }
        Self::new(
            self.physical,
            self.reserved + quantity,
            self.sold,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// DOM-07 / LOG-06: Converts reserved units to sold on verified payment.
    /// Any portion in reserved deficit converts directly to sold deficit while preserving blocking incident.
    pub fn apply_sale(self, normal_qty: i32, deficit_qty: i32) -> Result<Self, InventoryError> {
        if normal_qty < 0 || deficit_qty < 0 || (normal_qty + deficit_qty) <= 0 {
            return Err(InventoryError::InvalidInput(
                "sale quantities must be non-negative and total > 0".into(),
            ));
        }
        if self.reserved < normal_qty || self.reserved_deficit < deficit_qty {
            return Err(InventoryError::Conflict(
                "reserved or reserved_deficit balance insufficient for sale conversion".into(),
            ));
        }
        Self::new(
            self.physical,
            self.reserved - normal_qty,
            self.sold + normal_qty,
            self.reserved_deficit - deficit_qty,
            self.sold_deficit + deficit_qty,
        )
    }

    /// DOM-07 / LOG-06: Releases a reservation cleanly.
    /// Apt reserved units return to available; deficit portion clears reserved_deficit without increasing available.
    pub fn apply_release(self, normal_qty: i32, deficit_qty: i32) -> Result<Self, InventoryError> {
        if normal_qty < 0 || deficit_qty < 0 || (normal_qty + deficit_qty) <= 0 {
            return Err(InventoryError::InvalidInput(
                "release quantities must be non-negative and total > 0".into(),
            ));
        }
        if self.reserved < normal_qty || self.reserved_deficit < deficit_qty {
            return Err(InventoryError::Conflict(
                "reserved or reserved_deficit balance insufficient for release".into(),
            ));
        }
        Self::new(
            self.physical,
            self.reserved - normal_qty,
            self.sold,
            self.reserved_deficit - deficit_qty,
            self.sold_deficit,
        )
    }

    /// DOM-07 / LOG-04: Physical shipment handoff reduces physical and sold equally, once, without changing available.
    pub fn apply_shipment(self, quantity: i32) -> Result<Self, InventoryError> {
        if quantity <= 0 {
            return Err(InventoryError::InvalidInput(
                "shipment quantity must be positive".into(),
            ));
        }
        if self.sold < quantity || self.physical < quantity {
            return Err(InventoryError::Conflict(
                "sold or physical balance insufficient for physical shipment".into(),
            ));
        }
        Self::new(
            self.physical - quantity,
            self.reserved,
            self.sold - quantity,
            self.reserved_deficit,
            self.sold_deficit,
        )
    }

    /// COM-09 / LOG-06: Pre-dispatch cancellation of a PAID/PREPARING order.
    /// - `apt_qty`: apt units return from `sold` to `available` (physical unchanged).
    /// - `loss_qty`: damaged/inapt units leave both `physical` and `sold` (never become available).
    /// - `deficit_qty`: previously lost committed units clear `sold_deficit` (never become available).
    pub fn apply_cancel_sold(
        self,
        apt_qty: i32,
        loss_qty: i32,
        deficit_qty: i32,
    ) -> Result<Self, InventoryError> {
        if apt_qty < 0 || loss_qty < 0 || deficit_qty < 0 || (apt_qty + loss_qty + deficit_qty) <= 0
        {
            return Err(InventoryError::InvalidInput(
                "cancel_sold quantities must be non-negative and total > 0".into(),
            ));
        }
        let sold_reduction = apt_qty
            .checked_add(loss_qty)
            .ok_or_else(|| InventoryError::InvalidInput("cancel_sold quantity overflow".into()))?;
        if self.sold < sold_reduction || self.physical < loss_qty || self.sold_deficit < deficit_qty
        {
            return Err(InventoryError::Conflict(
                "sold, physical, or sold_deficit balance insufficient for pre-dispatch cancellation"
                    .into(),
            ));
        }
        Self::new(
            self.physical - loss_qty,
            self.reserved,
            self.sold - sold_reduction,
            self.reserved_deficit,
            self.sold_deficit - deficit_qty,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CommittedPool {
    Reserved,
    Sold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MovementType {
    InitialEntry,
    Restock,
    Reserve,
    Release,
    Sale,
    Shipment,
    Loss,
    Return,
    AdjustmentIn,
    AdjustmentOut,
    QuarantineOut,
    QuarantineIn,
    TransferOut,
    TransferIn,
    CommittedLoss,
    DeficitReallocated,
}

impl MovementType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InitialEntry => "INITIAL_ENTRY",
            Self::Restock => "RESTOCK",
            Self::Reserve => "RESERVE",
            Self::Release => "RELEASE",
            Self::Sale => "SALE",
            Self::Shipment => "SHIPMENT",
            Self::Loss => "LOSS",
            Self::Return => "RETURN",
            Self::AdjustmentIn => "ADJUSTMENT_IN",
            Self::AdjustmentOut => "ADJUSTMENT_OUT",
            Self::QuarantineOut => "QUARANTINE_OUT",
            Self::QuarantineIn => "QUARANTINE_IN",
            Self::TransferOut => "TRANSFER_OUT",
            Self::TransferIn => "TRANSFER_IN",
            Self::CommittedLoss => "COMMITTED_LOSS",
            Self::DeficitReallocated => "DEFICIT_REALLOCATED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, InventoryError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "INITIAL_ENTRY" => Ok(Self::InitialEntry),
            "RESTOCK" => Ok(Self::Restock),
            "RESERVE" => Ok(Self::Reserve),
            "RELEASE" => Ok(Self::Release),
            "SALE" => Ok(Self::Sale),
            "SHIPMENT" => Ok(Self::Shipment),
            "LOSS" => Ok(Self::Loss),
            "RETURN" => Ok(Self::Return),
            "ADJUSTMENT_IN" => Ok(Self::AdjustmentIn),
            "ADJUSTMENT_OUT" => Ok(Self::AdjustmentOut),
            "QUARANTINE_OUT" => Ok(Self::QuarantineOut),
            "QUARANTINE_IN" => Ok(Self::QuarantineIn),
            "TRANSFER_OUT" => Ok(Self::TransferOut),
            "TRANSFER_IN" => Ok(Self::TransferIn),
            "COMMITTED_LOSS" => Ok(Self::CommittedLoss),
            "DEFICIT_REALLOCATED" => Ok(Self::DeficitReallocated),
            other => Err(InventoryError::InvalidInput(format!(
                "invalid movement_type: '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StockIncidentType {
    Quarantine,
    CommittedReservedDeficit,
    CommittedSoldDeficit,
}

impl StockIncidentType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quarantine => "QUARANTINE",
            Self::CommittedReservedDeficit => "COMMITTED_RESERVED_DEFICIT",
            Self::CommittedSoldDeficit => "COMMITTED_SOLD_DEFICIT",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, InventoryError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "QUARANTINE" => Ok(Self::Quarantine),
            "COMMITTED_RESERVED_DEFICIT" => Ok(Self::CommittedReservedDeficit),
            "COMMITTED_SOLD_DEFICIT" => Ok(Self::CommittedSoldDeficit),
            other => Err(InventoryError::InvalidInput(format!(
                "invalid stock_incident_type: '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StockIncidentStatus {
    Open,
    Resolved,
}

impl StockIncidentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "OPEN",
            Self::Resolved => "RESOLVED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, InventoryError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "OPEN" => Ok(Self::Open),
            "RESOLVED" => Ok(Self::Resolved),
            other => Err(InventoryError::InvalidInput(format!(
                "invalid stock_incident_status: '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QuarantineResolutionAction {
    ReturnToStock,
    DeclareLoss,
}

pub fn validate_reservation_ttl_minutes(minutes: i32) -> Result<i32, InventoryError> {
    if !(MIN_RESERVATION_TTL_MINUTES..=MAX_RESERVATION_TTL_MINUTES).contains(&minutes) {
        return Err(InventoryError::InvalidInput(format!(
            "reservation_ttl_minutes must be between {MIN_RESERVATION_TTL_MINUTES} and {MAX_RESERVATION_TTL_MINUTES}"
        )));
    }
    Ok(minutes)
}

fn require_positive(quantity: i32, op_name: &str) -> Result<(), InventoryError> {
    if quantity <= 0 {
        return Err(InventoryError::InvalidInput(format!(
            "{op_name} quantity must be positive"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CommittedPool, InventoryBalances, validate_reservation_ttl_minutes};

    #[test]
    fn unique_blocks_restock_and_caps_physical_at_one() {
        let one_unique = InventoryBalances::new(1, 0, 0, 0, 0).unwrap();
        assert!(one_unique.apply_restock(1, true).is_err());
        assert!(one_unique.apply_adjustment_in(1, true).is_err());
        assert!(one_unique.apply_transfer_in(1, true).is_err());

        // Sold UNIQUE cannot be restocked by adjustment_in
        let sold_unique = InventoryBalances::new(1, 0, 1, 0, 0).unwrap();
        assert!(sold_unique.apply_adjustment_in(1, true).is_err());
    }

    #[test]
    fn committed_loss_never_creates_fictitious_available_stock_and_handles_payment_or_release() {
        // Unique plant reserved (1 physical, 1 reserved -> 0 available)
        let reserved_unique = InventoryBalances::new(1, 1, 0, 0, 0).unwrap();
        assert_eq!(reserved_unique.available(), 0);

        // Specimen is lost while reserved -> 0 physical, 0 reserved, 1 reserved_deficit, STILL 0 available!
        let deficit = reserved_unique
            .apply_committed_loss(1, CommittedPool::Reserved)
            .unwrap();
        assert_eq!(deficit.physical, 0);
        assert_eq!(deficit.reserved, 0);
        assert_eq!(deficit.reserved_deficit, 1);
        assert_eq!(deficit.available(), 0);

        // Payment arrives during deficit -> converts reserved_deficit to sold_deficit, available remains 0
        let paid_deficit = deficit.apply_sale(0, 1).unwrap();
        assert_eq!(paid_deficit.reserved_deficit, 0);
        assert_eq!(paid_deficit.sold_deficit, 1);
        assert_eq!(paid_deficit.available(), 0);

        // Alternatively, cancellation/expiration clears reserved_deficit WITHOUT increasing available!
        let cancelled_deficit = deficit.apply_release(0, 1).unwrap();
        assert_eq!(cancelled_deficit.reserved_deficit, 0);
        assert_eq!(cancelled_deficit.physical, 0);
        assert_eq!(cancelled_deficit.available(), 0);

        // UNIQUE cannot reallocate deficit even if somehow attempted
        assert!(
            deficit
                .apply_reallocate_deficit(1, CommittedPool::Reserved, true)
                .is_err()
        );
    }

    #[test]
    fn standard_can_restock_and_reallocate_to_cover_committed_deficit() {
        let start = InventoryBalances::new(2, 2, 0, 0, 0).unwrap();
        // 1 reserved unit lost -> 1 physical, 1 reserved, 1 reserved_deficit, 0 available
        let lost = start
            .apply_committed_loss(1, CommittedPool::Reserved)
            .unwrap();
        assert_eq!(lost.available(), 0);
        assert_eq!(lost.reserved_deficit, 1);

        // Restock 2 equivalent STANDARD units -> 3 physical, 1 reserved, 2 available
        let restocked = lost.apply_restock(2, false).unwrap();
        assert_eq!(restocked.available(), 2);

        // Reallocate 1 unit to cover reserved deficit -> 3 physical, 2 reserved, 0 deficit, 1 available
        let reallocated = restocked
            .apply_reallocate_deficit(1, CommittedPool::Reserved, false)
            .unwrap();
        assert_eq!(reallocated.reserved, 2);
        assert_eq!(reallocated.reserved_deficit, 0);
        assert_eq!(reallocated.available(), 1);
    }

    #[test]
    fn validates_reservation_ttl_bounds() {
        assert!(validate_reservation_ttl_minutes(4).is_err());
        assert_eq!(validate_reservation_ttl_minutes(30).unwrap(), 30);
        assert!(validate_reservation_ttl_minutes(121).is_err());
    }
}
