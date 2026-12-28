use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::{PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use crate::orders::domain::OrderStatus;
use crate::payments::domain::{
    PaymentError,
    financial::{
        FinancialOrderLine, FinancialSummaryReport, OrderFinancialCalcInput,
        calculate_order_financials, escape_csv_cell,
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct FinancialPeriodFilter {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone)]
pub struct PgFinancialRepository {
    pool: PgPool,
}

impl PgFinancialRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list_financial_orders(
        &self,
        filter: &FinancialPeriodFilter,
    ) -> Result<Vec<FinancialOrderLine>, PaymentError> {
        let limit = filter.limit.clamp(1, 500);
        let offset = filter.offset.max(0);

        sqlx::query(FINANCIAL_ORDERS)
            .bind(filter.from)
            .bind(filter.to)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?
            .iter()
            .map(financial_order_line)
            .collect()
    }

    pub async fn get_financial_summary(
        &self,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Result<FinancialSummaryReport, PaymentError> {
        // Compute financial totals directly in PostgreSQL via pre-aggregated CTEs (no full row streaming / ORDER BY).
        let row = sqlx::query(
            "WITH refunds_by_order AS (
                SELECT order_id, SUM(requested_amount)::numeric(14,2) AS confirmed_refunds
                FROM refund_requests
                WHERE status = 'CONFIRMED'
                GROUP BY order_id
             ),
             latest_shipment AS (
                SELECT DISTINCT ON (order_id) order_id, actual_label_cost
                FROM shipments
                WHERE status <> 'CANCELLED'
                ORDER BY order_id, created_at DESC
             ),
             cost_by_order AS (
                SELECT order_id,
                       BOOL_AND(unit_cost_snapshot IS NOT NULL) AS cost_complete,
                       SUM(quantity * unit_cost_snapshot)::numeric(14,2) AS known_product_cost
                FROM order_items
                GROUP BY order_id
             ),
             base AS (
                SELECT
                    o.items_subtotal,
                    o.shipping_amount,
                    COALESCE(pe.amount, 0)::numeric(14,2) AS captured_amount,
                    COALESCE(fe.gateway_fee_amount, 0)::numeric(14,2) AS gateway_fee_amount,
                    COALESCE(fe.settlement_status, 'RECEIVABLE') AS settlement_status,
                    COALESCE(r.confirmed_refunds, 0)::numeric(14,2) AS confirmed_refunds_amount,
                    ls.actual_label_cost,
                    COALESCE(c.cost_complete, FALSE) AS cost_complete,
                    c.known_product_cost
                FROM orders o
                LEFT JOIN payment_effects pe
                  ON pe.order_id = o.id AND pe.effect_type = 'APPLIED_TO_ORDER'
                LEFT JOIN financial_order_entries fe ON fe.order_id = o.id
                LEFT JOIN refunds_by_order r ON r.order_id = o.id
                LEFT JOIN latest_shipment ls ON ls.order_id = o.id
                LEFT JOIN cost_by_order c ON c.order_id = o.id
                WHERE ($1::timestamptz IS NULL OR o.created_at >= $1)
                  AND ($2::timestamptz IS NULL OR o.created_at <= $2)
             )
             SELECT
                COUNT(*)::bigint AS orders_count,
                COUNT(*) FILTER (WHERE captured_amount > 0)::bigint AS paid_orders_count,
                COALESCE(SUM(items_subtotal) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS gross_products_total,
                COALESCE(SUM(shipping_amount) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS shipping_charged_total,
                COALESCE(SUM(captured_amount) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS captured_total,
                COALESCE(SUM(gateway_fee_amount) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS gateway_fees_total,
                COALESCE(SUM(confirmed_refunds_amount) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS confirmed_refunds_total,
                COALESCE(SUM(captured_amount - confirmed_refunds_amount - gateway_fee_amount) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS net_revenue_total,
                COALESCE(SUM(COALESCE(actual_label_cost, 0)) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS actual_label_cost_total,
                COALESCE(SUM(CASE WHEN actual_label_cost IS NOT NULL THEN shipping_amount - actual_label_cost ELSE 0 END) FILTER (WHERE captured_amount > 0), 0)::numeric(14,2) AS shipping_difference_total,
                COUNT(*) FILTER (WHERE captured_amount > 0 AND settlement_status NOT IN ('CONFIRMED_SETTLED', 'RECONCILED'))::bigint AS receivable_orders_count,
                COUNT(*) FILTER (WHERE captured_amount > 0 AND settlement_status = 'CONFIRMED_SETTLED')::bigint AS confirmed_settled_orders_count,
                COUNT(*) FILTER (WHERE captured_amount > 0 AND settlement_status = 'RECONCILED')::bigint AS reconciled_orders_count,
                COUNT(*) FILTER (WHERE captured_amount > 0 AND cost_complete)::bigint AS orders_with_complete_cost_count,
                COUNT(*) FILTER (WHERE captured_amount > 0 AND NOT cost_complete)::bigint AS orders_with_unknown_cost_count,
                SUM(
                    captured_amount - confirmed_refunds_amount - gateway_fee_amount
                    - actual_label_cost - known_product_cost
                ) FILTER (
                    WHERE captured_amount > 0 AND cost_complete AND actual_label_cost IS NOT NULL AND known_product_cost IS NOT NULL
                )::numeric(14,2) AS complete_margin_sum
             FROM base",
        )
        .bind(from)
        .bind(to)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        let complete_margin_sum: Option<Decimal> = row.get("complete_margin_sum");
        Ok(FinancialSummaryReport {
            orders_count: row.get("orders_count"),
            paid_orders_count: row.get("paid_orders_count"),
            gross_products_total: format!("{:.2}", row.get::<Decimal, _>("gross_products_total")),
            shipping_charged_total: format!(
                "{:.2}",
                row.get::<Decimal, _>("shipping_charged_total")
            ),
            captured_total: format!("{:.2}", row.get::<Decimal, _>("captured_total")),
            gateway_fees_total: format!("{:.2}", row.get::<Decimal, _>("gateway_fees_total")),
            confirmed_refunds_total: format!(
                "{:.2}",
                row.get::<Decimal, _>("confirmed_refunds_total")
            ),
            net_revenue_total: format!("{:.2}", row.get::<Decimal, _>("net_revenue_total")),
            actual_label_cost_total: format!(
                "{:.2}",
                row.get::<Decimal, _>("actual_label_cost_total")
            ),
            shipping_difference_total: format!(
                "{:.2}",
                row.get::<Decimal, _>("shipping_difference_total")
            ),
            receivable_orders_count: row.get("receivable_orders_count"),
            confirmed_settled_orders_count: row.get("confirmed_settled_orders_count"),
            reconciled_orders_count: row.get("reconciled_orders_count"),
            orders_with_complete_cost_count: row.get("orders_with_complete_cost_count"),
            orders_with_unknown_cost_count: row.get("orders_with_unknown_cost_count"),
            margin_on_complete_cost_orders: complete_margin_sum.map(|m| format!("{:.2}", m)),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_order_reconciliation(
        &self,
        order_id: Uuid,
        gateway_fee_amount: Decimal,
        gateway_fee_confirmed: bool,
        settlement_status: &str,
        reconciliation_reference: Option<&str>,
        notes: &str,
        admin_actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<(), PaymentError> {
        if gateway_fee_amount < Decimal::ZERO {
            return Err(PaymentError::InvalidInput(
                "gateway_fee_amount nao pode ser negativo.".into(),
            ));
        }
        if !matches!(
            settlement_status,
            "RECEIVABLE" | "CONFIRMED_SETTLED" | "RECONCILED"
        ) {
            return Err(PaymentError::InvalidInput(
                "settlement_status invalido; esperado RECEIVABLE, CONFIRMED_SETTLED ou RECONCILED."
                    .into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let exists: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
                .bind(order_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
        if exists.is_none() {
            return Err(PaymentError::NotFound(format!(
                "order {order_id} not found"
            )));
        }

        let clean_ref = reconciliation_reference
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let reconciled_at = (settlement_status == "RECONCILED").then_some(now);
        let reconciled_by = (settlement_status == "RECONCILED").then_some(admin_actor_id);

        sqlx::query(
            "INSERT INTO financial_order_entries (
                order_id, gateway_fee_amount, gateway_fee_confirmed, settlement_status,
                reconciliation_reference, notes, reconciled_by, reconciled_at, created_at, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)
             ON CONFLICT (order_id) DO UPDATE SET
                gateway_fee_amount = EXCLUDED.gateway_fee_amount,
                gateway_fee_confirmed = EXCLUDED.gateway_fee_confirmed,
                settlement_status = EXCLUDED.settlement_status,
                reconciliation_reference = EXCLUDED.reconciliation_reference,
                notes = EXCLUDED.notes,
                reconciled_by = EXCLUDED.reconciled_by,
                reconciled_at = EXCLUDED.reconciled_at,
                updated_at = EXCLUDED.updated_at",
        )
        .bind(order_id)
        .bind(gateway_fee_amount)
        .bind(gateway_fee_confirmed)
        .bind(settlement_status)
        .bind(clean_ref)
        .bind(notes.trim())
        .bind(reconciled_by)
        .bind(reconciled_at)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(admin_actor_id),
            "FINANCIAL_ORDER_RECONCILED",
            "ORDER",
            order_id.to_string(),
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "gateway_fee_amount": format!("{:.2}", gateway_fee_amount),
            "gateway_fee_confirmed": gateway_fee_confirmed,
            "settlement_status": settlement_status,
            "reconciliation_reference": clean_ref,
        }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn export_financial_csv(
        &self,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
        admin_actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<String, PaymentError> {
        // Safety ceiling avoids unbounded in-memory CSV allocation on giant date ranges (H4).
        const MAX_CSV_EXPORT_ROWS: i64 = 10_000;
        let mut rows = sqlx::query(FINANCIAL_ORDERS)
            .bind(from)
            .bind(to)
            .bind(Some(MAX_CSV_EXPORT_ROWS))
            .bind(0_i64)
            .fetch(&self.pool);

        let mut csv = String::from(
            "public_number,order_status,created_at,paid_at,gross_products_brl,shipping_charged_brl,captured_brl,gateway_fee_brl,gateway_fee_confirmed,confirmed_refunds_brl,net_revenue_brl,actual_label_cost_brl,shipping_difference_brl,known_product_cost_brl,cost_complete,operational_margin_brl,settlement_status,reconciliation_reference\n",
        );

        let mut rows_exported = 0;
        while let Some(row) = rows.try_next().await.map_err(db_err)? {
            let l = financial_order_line(&row)?;
            rows_exported += 1;
            let row = [
                escape_csv_cell(&l.public_number),
                escape_csv_cell(l.order_status.as_db_str()),
                escape_csv_cell(&l.created_at.to_rfc3339()),
                escape_csv_cell(&l.paid_at.map(|d| d.to_rfc3339()).unwrap_or_default()),
                escape_csv_cell(&l.gross_products_amount),
                escape_csv_cell(&l.shipping_charged_amount),
                escape_csv_cell(&l.captured_amount),
                escape_csv_cell(&l.gateway_fee_amount),
                escape_csv_cell(if l.gateway_fee_confirmed {
                    "true"
                } else {
                    "false"
                }),
                escape_csv_cell(&l.confirmed_refunds_amount),
                escape_csv_cell(&l.net_revenue_amount),
                escape_csv_cell(l.actual_label_cost_amount.as_deref().unwrap_or("UNKNOWN")),
                escape_csv_cell(l.shipping_difference_amount.as_deref().unwrap_or("UNKNOWN")),
                escape_csv_cell(l.known_product_cost_amount.as_deref().unwrap_or("UNKNOWN")),
                escape_csv_cell(if l.cost_complete { "true" } else { "false" }),
                escape_csv_cell(l.operational_margin_amount.as_deref().unwrap_or("UNKNOWN")),
                escape_csv_cell(&l.settlement_status),
                escape_csv_cell(l.reconciliation_reference.as_deref().unwrap_or("")),
            ]
            .join(",");
            csv.push_str(&row);
            csv.push('\n');
        }

        drop(rows);
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let audit_entry = AuditEntry::new(
            AuditActor::User(admin_actor_id),
            "FINANCIAL_CSV_EXPORTED",
            "FINANCIAL_REPORT",
            "operational_csv",
        )
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({ "rows_exported": rows_exported }))
        .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| PaymentError::Internal(format!("audit error: {e}")))?;
        tx.commit().await.map_err(db_err)?;

        Ok(csv)
    }
}

fn financial_input(row: &PgRow) -> OrderFinancialCalcInput {
    let cost_complete = row.get::<Option<bool>, _>("cost_complete").unwrap_or(false);
    OrderFinancialCalcInput {
        captured_amount: row.get("captured_amount"),
        shipping_charged: row.get("shipping_amount"),
        gateway_fee: row.get("gateway_fee_amount"),
        confirmed_refunds: row.get("confirmed_refunds_amount"),
        actual_label_cost: row.get("actual_label_cost_amount"),
        known_product_cost: if cost_complete {
            row.get("known_product_cost_raw")
        } else {
            None
        },
        cost_complete,
    }
}

fn financial_order_line(r: &PgRow) -> Result<FinancialOrderLine, PaymentError> {
    let order_status = OrderStatus::from_db_str(r.get("order_status"))
        .map_err(|e| PaymentError::Internal(e.to_string()))?;
    let items_subtotal: Decimal = r.get("items_subtotal");
    let input = financial_input(r);
    let calc = calculate_order_financials(input);
    Ok(FinancialOrderLine {
        order_id: r.get("order_id"),
        public_number: r.get("public_number"),
        order_status,
        created_at: r.get("created_at"),
        paid_at: r.get("paid_at"),
        gross_products_amount: format!("{:.2}", items_subtotal),
        shipping_charged_amount: format!("{:.2}", input.shipping_charged),
        captured_amount: format!("{:.2}", input.captured_amount),
        gateway_fee_amount: format!("{:.2}", input.gateway_fee),
        gateway_fee_confirmed: r.get("gateway_fee_confirmed"),
        confirmed_refunds_amount: format!("{:.2}", input.confirmed_refunds),
        net_revenue_amount: format!("{:.2}", calc.net_revenue),
        actual_label_cost_amount: input.actual_label_cost.map(|d| format!("{:.2}", d)),
        shipping_difference_amount: calc.shipping_difference.map(|d| format!("{:.2}", d)),
        known_product_cost_amount: input.known_product_cost.map(|d| format!("{:.2}", d)),
        cost_complete: input.cost_complete,
        operational_margin_amount: calc.operational_margin.map(|d| format!("{:.2}", d)),
        settlement_status: r.get("settlement_status"),
        reconciliation_reference: r.get("reconciliation_reference"),
        reconciled_at: r.get("reconciled_at"),
    })
}

const FINANCIAL_ORDERS: &str = "SELECT
                o.id AS order_id,
                o.public_number,
                o.status::text AS order_status,
                o.created_at,
                o.paid_at,
                o.items_subtotal,
                o.shipping_amount,
                COALESCE(pe.amount, 0)::numeric(14,2) AS captured_amount,
                COALESCE(fe.gateway_fee_amount, 0)::numeric(14,2) AS gateway_fee_amount,
                COALESCE(fe.gateway_fee_confirmed, FALSE) AS gateway_fee_confirmed,
                COALESCE(fe.settlement_status, 'RECEIVABLE') AS settlement_status,
                fe.reconciliation_reference,
                fe.reconciled_at,
                COALESCE((
                    SELECT SUM(rr.requested_amount)
                    FROM refund_requests rr
                    WHERE rr.order_id = o.id AND rr.status = 'CONFIRMED'
                ), 0)::numeric(14,2) AS confirmed_refunds_amount,
                (
                    SELECT s.actual_label_cost
                    FROM shipments s
                    WHERE s.order_id = o.id AND s.status <> 'CANCELLED'
                    ORDER BY s.created_at DESC
                    LIMIT 1
                ) AS actual_label_cost_amount,
                cost.cost_complete,
                cost.known_product_cost_raw
             FROM orders o
             LEFT JOIN payment_effects pe
               ON pe.order_id = o.id AND pe.effect_type = 'APPLIED_TO_ORDER'
             LEFT JOIN financial_order_entries fe
               ON fe.order_id = o.id
             LEFT JOIN LATERAL (
                 SELECT BOOL_AND(oi.unit_cost_snapshot IS NOT NULL) AS cost_complete,
                        SUM(oi.quantity * oi.unit_cost_snapshot) AS known_product_cost_raw
                 FROM order_items oi WHERE oi.order_id = o.id
             ) cost ON TRUE
             WHERE ($1::timestamptz IS NULL OR o.created_at >= $1)
               AND ($2::timestamptz IS NULL OR o.created_at <= $2)
             ORDER BY o.created_at DESC, o.id DESC
             LIMIT $3 OFFSET $4";

fn db_err(err: sqlx::Error) -> PaymentError {
    PaymentError::Internal(format!("database error in financial repository: {err}"))
}
