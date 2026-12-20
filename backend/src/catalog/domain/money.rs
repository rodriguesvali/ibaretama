use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Serialize, Serializer};

use crate::catalog::domain::CatalogError;

/// Commercial BRL amount with fixed 2-decimal precision and half-up rounding (ADR-024 / DOM-09 / TEC-25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money(Decimal);

impl Money {
    pub fn from_decimal_non_negative(value: Decimal) -> Result<Self, CatalogError> {
        if value.is_sign_negative() {
            return Err(CatalogError::InvalidInput(
                "monetary amount cannot be negative".into(),
            ));
        }
        let rounded = value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
        if rounded >= Decimal::new(1_000_000_000_000, 0) {
            return Err(CatalogError::InvalidInput(
                "monetary amount exceeds NUMERIC(14,2) limit".into(),
            ));
        }
        Ok(Self(rounded))
    }

    pub fn from_decimal_positive(value: Decimal) -> Result<Self, CatalogError> {
        let money = Self::from_decimal_non_negative(value)?;
        if money.0.is_zero() {
            return Err(CatalogError::InvalidInput(
                "monetary amount must be greater than zero".into(),
            ));
        }
        Ok(money)
    }

    pub fn parse_positive(raw: &str) -> Result<Self, CatalogError> {
        let decimal = Decimal::from_str(raw.trim()).map_err(|_| {
            CatalogError::InvalidInput(format!("invalid decimal monetary value: '{raw}'"))
        })?;
        Self::from_decimal_positive(decimal)
    }

    pub fn parse_non_negative(raw: &str) -> Result<Self, CatalogError> {
        let decimal = Decimal::from_str(raw.trim()).map_err(|_| {
            CatalogError::InvalidInput(format!("invalid decimal monetary value: '{raw}'"))
        })?;
        Self::from_decimal_non_negative(decimal)
    }

    pub fn as_decimal(self) -> Decimal {
        self.0
    }

    pub fn to_brl_string(self) -> String {
        format!("{:.2}", self.0)
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}", self.0)
    }
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_brl_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductPrice {
    pub regular: Option<Money>,
    pub promo: Option<Money>,
    pub promo_starts_at: Option<DateTime<Utc>>,
    pub promo_ends_at: Option<DateTime<Utc>>,
}

impl ProductPrice {
    pub fn validate(&self) -> Result<(), CatalogError> {
        if let Some(promo) = self.promo {
            let Some(regular) = self.regular else {
                return Err(CatalogError::InvalidInput(
                    "promotional price requires a regular price".into(),
                ));
            };
            if promo >= regular {
                return Err(CatalogError::InvalidInput(
                    "promotional price must be strictly lower than regular price".into(),
                ));
            }
        }

        if let (Some(start), Some(end)) = (self.promo_starts_at, self.promo_ends_at)
            && start >= end
        {
            return Err(CatalogError::InvalidInput(
                "promo_starts_at must be earlier than promo_ends_at".into(),
            ));
        }

        Ok(())
    }

    pub fn is_promo_active(&self, now: DateTime<Utc>) -> bool {
        let Some(_) = self.promo else {
            return false;
        };
        let after_start = self.promo_starts_at.is_none_or(|start| now >= start);
        let before_end = self.promo_ends_at.is_none_or(|end| now <= end);
        after_start && before_end
    }

    pub fn effective_price(&self, now: DateTime<Utc>) -> Option<Money> {
        if self.is_promo_active(now) {
            self.promo
        } else {
            self.regular
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, Utc};
    use rust_decimal::Decimal;

    use super::{Money, ProductPrice};

    #[test]
    fn money_rounds_half_up_and_formats_exact_two_decimal_strings() {
        let m = Money::from_decimal_positive(Decimal::new(1005, 3)).expect("1.005 rounds half-up");
        assert_eq!(m.to_brl_string(), "1.01");

        let exact = Money::parse_positive("49.9").expect("49.9 parses");
        assert_eq!(exact.to_brl_string(), "49.90");
        assert_eq!(
            serde_json::to_string(&exact).expect("json string"),
            "\"49.90\""
        );

        assert!(Money::parse_positive("0").is_err());
        assert!(Money::parse_non_negative("0").is_ok());
        assert!(Money::parse_non_negative("-1.00").is_err());
    }

    #[test]
    fn product_price_evaluates_promotional_window_and_rejects_invalid_promo() {
        let now = Utc::now();
        let regular = Money::parse_positive("50.00").unwrap();
        let promo = Money::parse_positive("39.90").unwrap();

        let invalid = ProductPrice {
            regular: Some(regular),
            promo: Some(regular),
            promo_starts_at: None,
            promo_ends_at: None,
        };
        assert!(invalid.validate().is_err());

        let active_promo = ProductPrice {
            regular: Some(regular),
            promo: Some(promo),
            promo_starts_at: Some(now - Duration::hours(1)),
            promo_ends_at: Some(now + Duration::hours(1)),
        };
        assert!(active_promo.validate().is_ok());
        assert_eq!(active_promo.effective_price(now), Some(promo));
        assert_eq!(
            active_promo.effective_price(now + Duration::hours(2)),
            Some(regular)
        );
    }
}
