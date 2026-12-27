use ibaretama::bootstrap::MIGRATOR;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "MIGRATOR")]
async fn migration_0007_enforces_single_active_shipment_evidence_and_compliance_docs(pool: PgPool) {
    let customer_id = Uuid::new_v4();
    let staff_id = Uuid::new_v4();
    for (id, role) in [(customer_id, "CUSTOMER"), (staff_id, "MANAGER")] {
        sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, $2::user_role, TRUE)")
            .bind(id)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
    }

    let order_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, status,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at, paid_at
         ) VALUES (
            $1, 'IBA-00000501', $2, 'PAID'::order_status,
            100.00, 22.00, 122.00,
            '{}'::jsonb, '{}'::jsonb, '2026-v1', NOW(), NOW()
         )",
    )
    .bind(order_id)
    .bind(customer_id)
    .execute(&pool)
    .await
    .unwrap();

    // 1. Insert first active shipment
    let ship1 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO shipments (
            id, order_id, status, service_code, service_name, carrier,
            quoted_shipping_amount, idempotency_key
         ) VALUES (
            $1, $2, 'PREPARING'::shipment_status, '2', 'SEDEX', 'Correios',
            22.00, 'ship-idem-1'
         )",
    )
    .bind(ship1)
    .bind(order_id)
    .execute(&pool)
    .await
    .unwrap();

    // 2. Second active shipment for the SAME order MUST violate uq_shipments_single_active_order (LOG-05)
    let dup_active = sqlx::query(
        "INSERT INTO shipments (
            id, order_id, status, service_code, service_name, carrier,
            quoted_shipping_amount, idempotency_key
         ) VALUES (
            $1, $2, 'LABEL_PENDING'::shipment_status, '2', 'SEDEX', 'Correios',
            22.00, 'ship-idem-2'
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .execute(&pool)
    .await;
    assert!(
        dup_active.is_err(),
        "only ONE non-CANCELLED shipment is permitted per order"
    );

    // 3. SHIPPED without handoff_evidence MUST fail CHECK
    let bad_ship = sqlx::query(
        "UPDATE shipments SET status = 'SHIPPED'::shipment_status, shipped_at = NOW() WHERE id = $1",
    )
    .bind(ship1)
    .execute(&pool)
    .await;
    assert!(
        bad_ship.is_err(),
        "SHIPPED status must require handoff_evidence"
    );

    // 4. Cancelling ship1 (clearing label_url) unlocks audited re-issuance of ship2!
    sqlx::query(
        "UPDATE shipments
         SET status = 'CANCELLED'::shipment_status, cancelled_at = NOW(), label_url = NULL
         WHERE id = $1",
    )
    .bind(ship1)
    .execute(&pool)
    .await
    .unwrap();

    let ship2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO shipments (
            id, order_id, status, service_code, service_name, carrier,
            quoted_shipping_amount, idempotency_key
         ) VALUES (
            $1, $2, 'PREPARING'::shipment_status, '2', 'SEDEX', 'Correios',
            22.00, 'ship-idem-reissued'
         )",
    )
    .bind(ship2)
    .bind(order_id)
    .execute(&pool)
    .await
    .expect("re-issuance allowed once prior shipment is CANCELLED");

    // 5. Compliance document inserts cleanly (LOG-10)
    sqlx::query(
        "INSERT INTO order_compliance_documents (
            id, order_id, document_type, reference_code, notes, recorded_by
         ) VALUES (
            $1, $2, 'NFE_ACCESS_KEY', '31261200000000000000550010000000011000000010', 'NF-e emitida', $3
         )",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .bind(staff_id)
    .execute(&pool)
    .await
    .expect("compliance document");
}
