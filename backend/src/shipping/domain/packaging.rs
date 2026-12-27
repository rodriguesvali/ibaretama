use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::shipping::domain::ShippingError;

/// Versioned physical box profile approved for bare-root succulent shipping (LOG-02).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxProfile {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub rule_version: i32,
    pub inner_length_cm: Decimal,
    pub inner_width_cm: Decimal,
    pub inner_height_cm: Decimal,
    pub outer_length_cm: Decimal,
    pub outer_width_cm: Decimal,
    pub outer_height_cm: Decimal,
    pub tare_grams: i32,
    pub max_gross_weight_grams: i32,
    pub protection_margin_grams: i32,
    pub fill_factor_percent: i32,
    pub is_active: bool,
}

impl BoxProfile {
    pub fn outer_volume_cm3(&self) -> Decimal {
        self.outer_length_cm * self.outer_width_cm * self.outer_height_cm
    }

    pub fn usable_inner_volume_cm3(&self) -> Decimal {
        let inner = self.inner_length_cm * self.inner_width_cm * self.inner_height_cm;
        let factor = Decimal::from(self.fill_factor_percent) / Decimal::from(100);
        (inner * factor).round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
    }

    fn sorted_inner_dims_desc(&self) -> [Decimal; 3] {
        let mut dims = [
            self.inner_length_cm,
            self.inner_width_cm,
            self.inner_height_cm,
        ];
        dims.sort_by(|a, b| b.cmp(a));
        dims
    }
}

/// Physical dimensions of a single prepared bare-root plant SKU (kits must be expanded before packing
/// so components are consolidated without double packaging per LOG-02).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlantPhysicalSpec {
    pub product_id: Uuid,
    pub sku: String,
    pub quantity: i32,
    pub weight_grams: i32,
    pub length_cm: Decimal,
    pub width_cm: Decimal,
    pub height_cm: Decimal,
}

impl PlantPhysicalSpec {
    fn sorted_dims_desc(&self) -> [Decimal; 3] {
        let mut dims = [self.length_cm, self.width_cm, self.height_cm];
        dims.sort_by(|a, b| b.cmp(a));
        dims
    }

    fn unit_volume_cm3(&self) -> Decimal {
        self.length_cm * self.width_cm * self.height_cm
    }
}

/// Selected single-volume box and gross package measurements sent to carrier quote API (LOG-02).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PackagePlan {
    pub box_profile_id: Uuid,
    pub box_code: String,
    pub box_name: String,
    pub rule_version: i32,
    pub plant_count: i32,
    pub net_plants_weight_grams: i32,
    pub protection_weight_grams: i32,
    pub tare_grams: i32,
    pub gross_weight_grams: i32,
    pub outer_length_cm: String,
    pub outer_width_cm: String,
    pub outer_height_cm: String,
    pub used_volume_cm3: String,
    pub usable_volume_cm3: String,
}

impl PackagePlan {
    /// Returns gross weight in kilograms rounded up conservatively to 3 decimal places (grams).
    pub fn gross_weight_kg(&self) -> Decimal {
        Decimal::new(i64::from(self.gross_weight_grams), 3)
    }
}

/// LOG-02: Conservative single-volume box selection.
/// Consolidates all standalone plants and expanded kit components without double packaging,
/// picks the smallest active box profile that satisfies weight, per-plant orthogonal fit,
/// and conservative fill-factor volume limits, or rejects clearly instructing the customer
/// to split the purchase if no approved box can hold the shipment.
pub fn select_single_volume_box(
    items: &[PlantPhysicalSpec],
    boxes: &[BoxProfile],
) -> Result<PackagePlan, ShippingError> {
    if items.is_empty() {
        return Err(ShippingError::InvalidInput(
            "nao e possivel calcular embalagem para carrinho vazio".into(),
        ));
    }

    let mut plant_count: i32 = 0;
    let mut net_weight_grams: i32 = 0;
    let mut used_volume_cm3 = Decimal::ZERO;

    for item in items {
        if item.quantity <= 0 {
            return Err(ShippingError::InvalidInput(format!(
                "quantidade invalida para o SKU {}",
                item.sku
            )));
        }
        if item.weight_grams <= 0
            || item.length_cm <= Decimal::ZERO
            || item.width_cm <= Decimal::ZERO
            || item.height_cm <= Decimal::ZERO
        {
            return Err(ShippingError::Unprocessable(format!(
                "o produto {} nao possui peso ou dimensoes logisticas cadastradas para cotacao",
                item.sku
            )));
        }

        plant_count = plant_count.checked_add(item.quantity).ok_or_else(|| {
            ShippingError::Unprocessable("quantidade de plantas excede limite".into())
        })?;

        let item_weight = item
            .weight_grams
            .checked_mul(item.quantity)
            .ok_or_else(|| ShippingError::Unprocessable("peso total excede limite".into()))?;
        net_weight_grams = net_weight_grams
            .checked_add(item_weight)
            .ok_or_else(|| ShippingError::Unprocessable("peso total excede limite".into()))?;

        used_volume_cm3 += item.unit_volume_cm3() * Decimal::from(item.quantity);
    }

    used_volume_cm3 =
        used_volume_cm3.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);

    let mut candidates: Vec<&BoxProfile> = boxes.iter().filter(|b| b.is_active).collect();
    if candidates.is_empty() {
        return Err(ShippingError::Unprocessable(
            "nenhum perfil de caixa homologado esta ativo no momento".into(),
        ));
    }

    // Always try smallest approved box first (LOG-02)
    candidates.sort_by(|a, b| {
        a.outer_volume_cm3()
            .cmp(&b.outer_volume_cm3())
            .then_with(|| a.max_gross_weight_grams.cmp(&b.max_gross_weight_grams))
            .then_with(|| a.code.cmp(&b.code))
    });

    for candidate in candidates {
        let Some(protection_weight) = plant_count.checked_mul(candidate.protection_margin_grams)
        else {
            continue;
        };
        let Some(gross_weight) = net_weight_grams
            .checked_add(protection_weight)
            .and_then(|w| w.checked_add(candidate.tare_grams))
        else {
            continue;
        };

        if gross_weight > candidate.max_gross_weight_grams {
            continue;
        }

        let box_dims = candidate.sorted_inner_dims_desc();
        let all_plants_fit_orthogonally = items.iter().all(|item| {
            let p_dims = item.sorted_dims_desc();
            p_dims[0] <= box_dims[0] && p_dims[1] <= box_dims[1] && p_dims[2] <= box_dims[2]
        });
        if !all_plants_fit_orthogonally {
            continue;
        }

        let usable_volume = candidate.usable_inner_volume_cm3();
        if used_volume_cm3 > usable_volume {
            continue;
        }

        return Ok(PackagePlan {
            box_profile_id: candidate.id,
            box_code: candidate.code.clone(),
            box_name: candidate.name.clone(),
            rule_version: candidate.rule_version,
            plant_count,
            net_plants_weight_grams: net_weight_grams,
            protection_weight_grams: protection_weight,
            tare_grams: candidate.tare_grams,
            gross_weight_grams: gross_weight,
            outer_length_cm: format!("{:.2}", candidate.outer_length_cm),
            outer_width_cm: format!("{:.2}", candidate.outer_width_cm),
            outer_height_cm: format!("{:.2}", candidate.outer_height_cm),
            used_volume_cm3: format!("{used_volume_cm3:.2}"),
            usable_volume_cm3: format!("{usable_volume:.2}"),
        });
    }

    Err(ShippingError::Unprocessable(
        "Os itens selecionados excedem a capacidade da maior caixa homologada para envio em volume unico; divida a compra em pedidos menores.".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_boxes() -> Vec<BoxProfile> {
        vec![
            BoxProfile {
                id: Uuid::new_v4(),
                code: "BOX-P-V1".into(),
                name: "Caixa P".into(),
                rule_version: 1,
                inner_length_cm: Decimal::from(18),
                inner_width_cm: Decimal::from(14),
                inner_height_cm: Decimal::from(10),
                outer_length_cm: Decimal::from(20),
                outer_width_cm: Decimal::from(16),
                outer_height_cm: Decimal::from(12),
                tare_grams: 140,
                max_gross_weight_grams: 1500,
                protection_margin_grams: 25,
                fill_factor_percent: 75,
                is_active: true,
            },
            BoxProfile {
                id: Uuid::new_v4(),
                code: "BOX-M-V1".into(),
                name: "Caixa M".into(),
                rule_version: 1,
                inner_length_cm: Decimal::from(26),
                inner_width_cm: Decimal::from(20),
                inner_height_cm: Decimal::from(14),
                outer_length_cm: Decimal::from(28),
                outer_width_cm: Decimal::from(22),
                outer_height_cm: Decimal::from(16),
                tare_grams: 240,
                max_gross_weight_grams: 3500,
                protection_margin_grams: 30,
                fill_factor_percent: 75,
                is_active: true,
            },
        ]
    }

    #[test]
    fn consolidates_kit_and_standalone_into_smallest_box_without_double_packaging() {
        let boxes = default_boxes();
        // 1 standalone + 2 components expanded from a kit = 3 plants consolidated in 1 single box P
        let specs = vec![
            PlantPhysicalSpec {
                product_id: Uuid::new_v4(),
                sku: "STD-1".into(),
                quantity: 1,
                weight_grams: 120,
                length_cm: Decimal::from(8),
                width_cm: Decimal::from(8),
                height_cm: Decimal::from(7),
            },
            PlantPhysicalSpec {
                product_id: Uuid::new_v4(),
                sku: "KIT-COMP-1".into(),
                quantity: 2,
                weight_grams: 110,
                length_cm: Decimal::from(7),
                width_cm: Decimal::from(7),
                height_cm: Decimal::from(6),
            },
        ];

        let plan = select_single_volume_box(&specs, &boxes).unwrap();
        assert_eq!(plan.box_code, "BOX-P-V1");
        assert_eq!(plan.plant_count, 3);
        // Gross = 120 + 220 (plants) + 3*25 (protection) + 140 (single box tare!) = 555g
        assert_eq!(plan.gross_weight_grams, 555);
        assert_eq!(plan.gross_weight_kg(), Decimal::new(555, 3));
    }

    #[test]
    fn upgrades_to_medium_box_and_rejects_oversized_single_volume() {
        let boxes = default_boxes();

        // A tall specimen (22cm) does not fit inside BOX-P (18cm max), so it selects BOX-M
        let tall_plant = vec![PlantPhysicalSpec {
            product_id: Uuid::new_v4(),
            sku: "UNQ-TALL".into(),
            quantity: 1,
            weight_grams: 400,
            length_cm: Decimal::from(22),
            width_cm: Decimal::from(12),
            height_cm: Decimal::from(10),
        }];
        let plan = select_single_volume_box(&tall_plant, &boxes).unwrap();
        assert_eq!(plan.box_code, "BOX-M-V1");

        // Excess weight/volume exceeding largest box is rejected cleanly (LOG-02)
        let too_many = vec![PlantPhysicalSpec {
            product_id: Uuid::new_v4(),
            sku: "STD-BULK".into(),
            quantity: 30,
            weight_grams: 200,
            length_cm: Decimal::from(8),
            width_cm: Decimal::from(8),
            height_cm: Decimal::from(8),
        }];
        let err = select_single_volume_box(&too_many, &boxes).unwrap_err();
        assert!(matches!(err, ShippingError::Unprocessable(_)));
    }
}
