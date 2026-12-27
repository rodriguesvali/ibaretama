use chrono::Utc;
use ibaretama::bootstrap::MIGRATOR;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "MIGRATOR")]
async fn migration_0006_enforces_orders_payments_fk_and_single_applied_payment(pool: PgPool) {
    let customer_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(customer_id)
        .execute(&pool)
        .await
        .expect("seed user");

    let cart_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO carts (id, customer_id, status, version, last_activity_at, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, 1, NOW(), NOW() + INTERVAL '30 days')",
    )
    .bind(cart_id)
    .bind(customer_id)
    .execute(&pool)
    .await
    .expect("seed cart");

    // 1. Sequence generates IBA-00000001 format
    let seq_num: i64 = sqlx::query_scalar("SELECT nextval('order_public_number_seq')")
        .fetch_one(&pool)
        .await
        .expect("nextval order_public_number_seq");
    let public_number = format!("IBA-{seq_num:08}");

    // 2. FK stock_reservations.order_id -> orders(id) MUST block orphan reservations
    let orphan_order_id = Uuid::new_v4();
    let orphan_res = sqlx::query(
        "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at)
         VALUES ($1, $2, $3, 'idem-orphan', 'hash-orphan', 'ACTIVE'::reservation_status, NOW() + INTERVAL '30 minutes')",
    )
    .bind(Uuid::new_v4())
    .bind(customer_id)
    .bind(orphan_order_id)
    .execute(&pool)
    .await;
    assert!(
        orphan_res.is_err(),
        "fk_stock_reservations_order must reject orphan order_id"
    );

    // 3. Create valid order + verify total_amount = items_subtotal + shipping_amount
    let order_id = Uuid::new_v4();
    let bad_total = sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, cart_id, status,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at
         ) VALUES (
            $1, $2, $3, $4, 'PENDING_PAYMENT'::order_status,
            50.00, 20.00, 99.99,
            '{}'::jsonb, '{}'::jsonb, 'v1', $5
         )",
    )
    .bind(order_id)
    .bind(&public_number)
    .bind(customer_id)
    .bind(cart_id)
    .bind(Utc::now())
    .execute(&pool)
    .await;
    assert!(bad_total.is_err(), "total_amount mismatch must fail CHECK");

    sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, cart_id, status,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at
         ) VALUES (
            $1, $2, $3, $4, 'PENDING_PAYMENT'::order_status,
            50.00, 20.00, 70.00,
            '{}'::jsonb, '{}'::jsonb, 'v1', $5
         )",
    )
    .bind(order_id)
    .bind(&public_number)
    .bind(customer_id)
    .bind(cart_id)
    .bind(Utc::now())
    .execute(&pool)
    .await
    .expect("valid order");

    // 4. Duplicate order for the same cart_id MUST fail UNIQUE
    let dup_cart_order = sqlx::query(
        "INSERT INTO orders (
            id, public_number, customer_id, cart_id, status,
            items_subtotal, shipping_amount, total_amount,
            address_snapshot, shipping_snapshot, terms_version, accepted_at
         ) VALUES (
            $1, 'IBA-99999999', $2, $3, 'PENDING_PAYMENT'::order_status,
            50.00, 20.00, 70.00,
            '{}'::jsonb, '{}'::jsonb, 'v1', $4
         )",
    )
    .bind(Uuid::new_v4())
    .bind(customer_id)
    .bind(cart_id)
    .bind(Utc::now())
    .execute(&pool)
    .await;
    assert!(
        dup_cart_order.is_err(),
        "orders.cart_id UNIQUE must prevent duplicate order for same cart"
    );

    // 5. Reservation referencing existing order succeeds
    sqlx::query(
        "INSERT INTO stock_reservations (id, customer_id, order_id, idempotency_key, request_hash, status, expires_at)
         VALUES ($1, $2, $3, 'idem-valid-order', 'hash-valid-order', 'ACTIVE'::reservation_status, NOW() + INTERVAL '30 minutes')",
    )
    .bind(Uuid::new_v4())
    .bind(customer_id)
    .bind(order_id)
    .execute(&pool)
    .await
    .expect("reservation referencing existing order succeeds");

    // 6. payment_effects allows at most ONE APPLIED_TO_ORDER per order, while allowing exception rows
    sqlx::query(
        "INSERT INTO payment_effects (id, order_id, provider_code, provider_payment_id, effect_type, currency, amount, provider_status)
         VALUES ($1, $2, 'MERCADO_PAGO', 'mp-pay-1', 'APPLIED_TO_ORDER'::payment_effect_type, 'BRL', 70.00, 'approved')",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .execute(&pool)
    .await
    .expect("first applied payment effect");

    let second_applied = sqlx::query(
        "INSERT INTO payment_effects (id, order_id, provider_code, provider_payment_id, effect_type, currency, amount, provider_status)
         VALUES ($1, $2, 'MERCADO_PAGO', 'mp-pay-2', 'APPLIED_TO_ORDER'::payment_effect_type, 'BRL', 70.00, 'approved')",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .execute(&pool)
    .await;
    assert!(
        second_applied.is_err(),
        "partial unique index must block second APPLIED_TO_ORDER on same order"
    );

    sqlx::query(
        "INSERT INTO payment_effects (id, order_id, provider_code, provider_payment_id, effect_type, currency, amount, provider_status)
         VALUES ($1, $2, 'MERCADO_PAGO', 'mp-pay-2', 'DUPLICATE_PAYMENT_EXCEPTION'::payment_effect_type, 'BRL', 70.00, 'approved')",
    )
    .bind(Uuid::new_v4())
    .bind(order_id)
    .execute(&pool)
    .await
    .expect("duplicate payment exception recorded alongside applied effect");

    // 7. payment_inbox rejects unsigned events
    let unsigned_inbox = sqlx::query(
        "INSERT INTO payment_inbox (id, provider_code, dedup_key, event_type, provider_resource_id, signature_verified, payload)
         VALUES ($1, 'MERCADO_PAGO', 'dedup-unsigned', 'payment', '12345', FALSE, '{}'::jsonb)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;
    assert!(
        unsigned_inbox.is_err(),
        "payment_inbox must reject signature_verified = FALSE"
    );
}
