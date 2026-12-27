use chrono::{Duration, Utc};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn inventory_operations_and_reservations_migration_enforces_constraints(pool: PgPool) {
    // 1. Default singleton inventory_settings exists with TTL = 30 min; out-of-range rejected
    let ttl: i32 = sqlx::query_scalar("SELECT reservation_ttl_minutes FROM inventory_settings")
        .fetch_one(&pool)
        .await
        .expect("default inventory_settings row");
    assert_eq!(ttl, 30);

    let bad_ttl = sqlx::query("UPDATE inventory_settings SET reservation_ttl_minutes = 2")
        .execute(&pool)
        .await;
    assert!(bad_ttl.is_err(), "TTL below 5 min must violate CHECK");

    // 2. Seed user & product for reservation/incident FK checks
    let customer_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(customer_id)
        .execute(&pool)
        .await
        .unwrap();

    let product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality)
         VALUES ($1, 'MIG-INV-1', 'mig-inv-1', 'Planta Migracao', 'STANDARD'::product_modality)",
    )
    .bind(product_id)
    .execute(&pool)
    .await
    .unwrap();

    // 3. Partial unique index blocks two open (ACTIVE/RECONCILING) reservations for the same customer
    let seed_order = |pool: PgPool, cust: Uuid| async move {
        let oid = Uuid::new_v4();
        let seq: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO orders (id, public_number, customer_id, status, items_subtotal, shipping_amount, total_amount, address_snapshot, shipping_snapshot, terms_version, accepted_at)
             VALUES ($1, $2, $3, 'PENDING_PAYMENT'::order_status, 10.00, 0.00, 10.00, '{}'::jsonb, '{}'::jsonb, 'v1', NOW())",
        )
        .bind(oid)
        .bind(format!("IBA-{seq:08}"))
        .bind(cust)
        .execute(&pool)
        .await
        .unwrap();
        oid
    };

    let res1 = Uuid::new_v4();
    let order1 = seed_order(pool.clone(), customer_id).await;
    let order2 = seed_order(pool.clone(), customer_id).await;
    let order3 = seed_order(pool.clone(), customer_id).await;
    let expires = Utc::now() + Duration::minutes(30);
    sqlx::query(
        "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at)
         VALUES ($1, $2, $3, 'idem-1', 'hash-1', 'ACTIVE'::reservation_status, $4)",
    )
    .bind(res1)
    .bind(customer_id)
    .bind(order1)
    .bind(expires)
    .execute(&pool)
    .await
    .unwrap();

    let dup_open = sqlx::query(
        "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at)
         VALUES ($1, $2, $3, 'idem-2', 'hash-2', 'RECONCILING'::reservation_status, $4)",
    )
    .bind(Uuid::new_v4())
    .bind(customer_id)
    .bind(order2)
    .bind(expires)
    .execute(&pool)
    .await;
    assert!(
        dup_open.is_err(),
        "customer cannot hold two open (ACTIVE/RECONCILING) reservations simultaneously"
    );

    // Finalizing res1 as CONSUMED allows a new ACTIVE reservation for the same customer
    sqlx::query(
        "UPDATE stock_reservations
         SET status = 'CONSUMED'::reservation_status, finalized_at = NOW()
         WHERE id = $1",
    )
    .bind(res1)
    .execute(&pool)
    .await
    .unwrap();

    let res2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at)
         VALUES ($1, $2, $3, 'idem-3', 'hash-3', 'ACTIVE'::reservation_status, $4)",
    )
    .bind(res2)
    .bind(customer_id)
    .bind(order3)
    .bind(expires)
    .execute(&pool)
    .await
    .expect("new reservation allowed after previous reached terminal state");

    // 4. reservation_items blocks deficit_qty > quantity
    let bad_deficit = sqlx::query(
        "INSERT INTO reservation_items (reservation_id, product_id, quantity, deficit_qty)
         VALUES ($1, $2, 1, 2)",
    )
    .bind(res2)
    .bind(product_id)
    .execute(&pool)
    .await;
    assert!(
        bad_deficit.is_err(),
        "deficit_qty > quantity must fail CHECK"
    );

    // 5. stock_incidents enforces OPEN/RESOLVED consistency
    let bad_incident = sqlx::query(
        "INSERT INTO stock_incidents (id, product_id, incident_type, status, quantity, remaining_qty, blocking, reason, actor_id)
         VALUES ($1, $2, 'QUARANTINE'::stock_incident_type, 'OPEN'::stock_incident_status, 2, 0, FALSE, 'Teste', $3)",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(customer_id)
    .execute(&pool)
    .await;
    assert!(
        bad_incident.is_err(),
        "OPEN incident with remaining_qty = 0 must fail CHECK"
    );
}
