use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::orders::domain::OrderStatus;

/// LOG-09: Operational financial metrics for a single order.
/// Missing product `cost_price` stays explicitly unknown (`known_product_cost = None`,
/// `operational_margin = None`, `cost_complete = false`) — NEVER assumed zero!
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FinancialOrderLine {
    pub order_id: Uuid,
    pub public_number: String,
    pub order_status: OrderStatus,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub gross_products_amount: String,
    pub shipping_charged_amount: String,
    pub captured_amount: String,
    pub gateway_fee_amount: String,
    pub gateway_fee_confirmed: bool,
    pub confirmed_refunds_amount: String,
    pub net_revenue_amount: String,
    pub actual_label_cost_amount: Option<String>,
    pub shipping_difference_amount: Option<String>,
    pub known_product_cost_amount: Option<String>,
    pub cost_complete: bool,
    pub operational_margin_amount: Option<String>,
    pub settlement_status: String,
    pub reconciliation_reference: Option<String>,
    pub reconciled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FinancialSummaryReport {
    pub orders_count: i64,
    pub paid_orders_count: i64,
    pub gross_products_total: String,
    pub shipping_charged_total: String,
    pub captured_total: String,
    pub gateway_fees_total: String,
    pub confirmed_refunds_total: String,
    pub net_revenue_total: String,
    pub actual_label_cost_total: String,
    pub shipping_difference_total: String,
    pub receivable_orders_count: i64,
    pub confirmed_settled_orders_count: i64,
    pub reconciled_orders_count: i64,
    pub orders_with_complete_cost_count: i64,
    pub orders_with_unknown_cost_count: i64,
    /// Sum of operational margins ONLY over orders where product cost AND actual label cost are both known.
    /// Explicitly `None` when no order has complete cost data; never treats unknown cost as zero (LOG-09).
    pub margin_on_complete_cost_orders: Option<String>,
}

/// Pure LOG-09 financial computation for a single order.
#[derive(Debug, Clone, Copy)]
pub struct OrderFinancialCalcInput {
    pub captured_amount: Decimal,
    pub shipping_charged: Decimal,
    pub gateway_fee: Decimal,
    pub confirmed_refunds: Decimal,
    pub actual_label_cost: Option<Decimal>,
    pub known_product_cost: Option<Decimal>,
    pub cost_complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderFinancialCalcOutput {
    pub net_revenue: Decimal,
    pub shipping_difference: Option<Decimal>,
    pub operational_margin: Option<Decimal>,
}

/// LOG-09 normative formula:
/// - `net_revenue = captured_amount - confirmed_refunds - gateway_fee`
/// - `shipping_difference = actual_label_cost.map(|actual| shipping_charged - actual)`
/// - `operational_margin = effective_revenue - confirmed_refunds - gateway_fee - actual_label_cost - known_product_cost`
///   computed ONLY when `cost_complete == true` AND both `known_product_cost` and `actual_label_cost` are known!
pub fn calculate_order_financials(input: OrderFinancialCalcInput) -> OrderFinancialCalcOutput {
    let net_revenue =
        (input.captured_amount - input.confirmed_refunds - input.gateway_fee).round_dp(2);
    let shipping_difference = input
        .actual_label_cost
        .map(|actual| (input.shipping_charged - actual).round_dp(2));

    let operational_margin = if input.cost_complete {
        match (input.known_product_cost, input.actual_label_cost) {
            (Some(cost), Some(label_cost)) => Some(
                (input.captured_amount
                    - input.confirmed_refunds
                    - input.gateway_fee
                    - label_cost
                    - cost)
                    .round_dp(2),
            ),
            _ => None,
        }
    } else {
        None
    };

    OrderFinancialCalcOutput {
        net_revenue,
        shipping_difference,
        operational_margin,
    }
}

/// RFC 4180 CSV escaping with CSV formula-injection protection (prefixes `=`, `+`, `-`, `@`, `\t`, `\r`).
pub fn escape_csv_cell(raw: &str) -> String {
    let starts_with_control = raw.chars().next().is_some_and(|c| matches!(c, '\t' | '\r'));
    let trimmed_start = raw.trim_start();
    let starts_with_formula = trimmed_start
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@'));
    let needs_formula_guard =
        (starts_with_control || starts_with_formula) && raw.parse::<Decimal>().is_err();

    let safe = if needs_formula_guard {
        format!("'{raw}")
    } else {
        raw.to_string()
    };

    if safe.contains(',') || safe.contains('"') || safe.contains('\n') || safe.contains('\r') {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log09_margin_never_treats_unknown_cost_as_zero_and_avoids_double_deduction() {
        // Order: products 100.00 + shipping 25.00 = captured 125.00
        // fee 5.00, refund 0.00, actual label 22.00, known product cost 40.00
        // net_revenue = 125 - 0 - 5 = 120.00
        // shipping_difference = 25 - 22 = +3.00
        // operational_margin = 125 - 0 - 5 - 22 - 40 = 58.00 (NO double deduction!)
        let complete = calculate_order_financials(OrderFinancialCalcInput {
            captured_amount: Decimal::new(12500, 2),
            shipping_charged: Decimal::new(2500, 2),
            gateway_fee: Decimal::new(500, 2),
            confirmed_refunds: Decimal::ZERO,
            actual_label_cost: Some(Decimal::new(2200, 2)),
            known_product_cost: Some(Decimal::new(4000, 2)),
            cost_complete: true,
        });
        assert_eq!(complete.net_revenue, Decimal::new(12000, 2));
        assert_eq!(complete.shipping_difference, Some(Decimal::new(300, 2)));
        assert_eq!(complete.operational_margin, Some(Decimal::new(5800, 2)));

        // Missing cost -> operational_margin MUST stay None (never treated as zero!)
        let unknown_cost = calculate_order_financials(OrderFinancialCalcInput {
            captured_amount: Decimal::new(12500, 2),
            shipping_charged: Decimal::new(2500, 2),
            gateway_fee: Decimal::new(500, 2),
            confirmed_refunds: Decimal::ZERO,
            actual_label_cost: Some(Decimal::new(2200, 2)),
            known_product_cost: None,
            cost_complete: false,
        });
        assert_eq!(unknown_cost.net_revenue, Decimal::new(12000, 2));
        assert_eq!(unknown_cost.operational_margin, None);
    }

    #[test]
    fn csv_escaping_blocks_spreadsheet_formula_injection_while_keeping_negative_decimals() {
        assert_eq!(escape_csv_cell("=CMD|'/C calc'!A0"), "'=CMD|'/C calc'!A0");
        assert_eq!(escape_csv_cell("+1+1"), "'+1+1");
        assert_eq!(escape_csv_cell("\t=1+1"), "'\t=1+1");
        assert_eq!(escape_csv_cell("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(escape_csv_cell("-3.50"), "-3.50");
        assert_eq!(
            escape_csv_cell("Nota, \"oficial\""),
            "\"Nota, \"\"oficial\"\"\""
        );
    }
}
