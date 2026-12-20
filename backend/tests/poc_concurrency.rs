use std::sync::Arc;

use sqlx::PgPool;
use tokio::sync::Barrier;
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
enum ReserveOutcome {
    Reserved(Uuid),
    InsufficientStock,
}

async fn try_reserve_last_unit(
    pool: &PgPool,
    product_id: Uuid,
    customer_id: Uuid,
    barrier: Arc<Barrier>,
) -> Result<ReserveOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;

    // Synchronize all competing tasks so both transactions hit SELECT ... FOR UPDATE concurrently.
    barrier.wait().await;

    let (physical, reserved, sold): (i32, i32, i32) = sqlx::query_as(
        "SELECT physical_qty, reserved_qty, sold_qty
         FROM poc_inventories
         WHERE product_id = $1
         FOR UPDATE",
    )
    .bind(product_id)
    .fetch_one(&mut *tx)
    .await?;

    let available = physical - reserved - sold;
    if available < 1 {
        tx.rollback().await?;
        return Ok(ReserveOutcome::InsufficientStock);
    }

    let new_reserved = reserved + 1;
    let reservation_id = Uuid::new_v4();

    sqlx::query(
        "UPDATE poc_inventories
         SET reserved_qty = $1, updated_at = NOW()
         WHERE product_id = $2",
    )
    .bind(new_reserved)
    .bind(product_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO poc_stock_reservations (id, product_id, customer_id, quantity, status)
         VALUES ($1, $2, $3, 1, 'ACTIVE')",
    )
    .bind(reservation_id)
    .bind(product_id)
    .bind(customer_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO poc_inventory_movements (
            id, product_id, reservation_id, movement_type, quantity,
            physical_before, physical_after,
            reserved_before, reserved_after,
            sold_before, sold_after
         ) VALUES ($1, $2, $3, 'RESERVE', 1, $4, $4, $5, $6, $7, $7)",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(reservation_id)
    .bind(physical)
    .bind(reserved)
    .bind(new_reserved)
    .bind(sold)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(ReserveOutcome::Reserved(reservation_id))
}

#[sqlx::test(migrations = "tests/poc_migrations")]
async fn two_concurrent_transactions_disputing_last_unit_produce_single_commitment(pool: PgPool) {
    let product_id = Uuid::new_v4();
    let customer_a = Uuid::new_v4();
    let customer_b = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO poc_inventories (product_id, sku, physical_qty, reserved_qty, sold_qty)
         VALUES ($1, $2, 1, 0, 0)",
    )
    .bind(product_id)
    .bind("SUC-UNIQ-RACE-001")
    .execute(&pool)
    .await
    .expect("seed inventory should succeed");

    let barrier = Arc::new(Barrier::new(2));

    let (res_a, res_b) = tokio::join!(
        try_reserve_last_unit(&pool, product_id, customer_a, Arc::clone(&barrier)),
        try_reserve_last_unit(&pool, product_id, customer_b, Arc::clone(&barrier)),
    );

    let outcomes = [
        res_a.expect("tx A should not error at DB level"),
        res_b.expect("tx B should not error at DB level"),
    ];

    let reserved_count = outcomes
        .iter()
        .filter(|o| matches!(o, ReserveOutcome::Reserved(_)))
        .count();
    let insufficient_count = outcomes
        .iter()
        .filter(|o| matches!(o, ReserveOutcome::InsufficientStock))
        .count();

    assert_eq!(reserved_count, 1, "exactly one transaction must win");
    assert_eq!(
        insufficient_count, 1,
        "exactly one transaction must fail with InsufficientStock"
    );

    let (physical, reserved, sold): (i32, i32, i32) = sqlx::query_as(
        "SELECT physical_qty, reserved_qty, sold_qty
         FROM poc_inventories
         WHERE product_id = $1",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("inventory query should succeed");

    assert_eq!((physical, reserved, sold), (1, 1, 0));

    let reservation_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM poc_stock_reservations WHERE product_id = $1")
            .bind(product_id)
            .fetch_one(&pool)
            .await
            .expect("reservation count should succeed");
    assert_eq!(reservation_rows, 1);

    let movement_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM poc_inventory_movements WHERE product_id = $1")
            .bind(product_id)
            .fetch_one(&pool)
            .await
            .expect("movement count should succeed");
    assert_eq!(movement_rows, 1);
}

#[sqlx::test(migrations = "tests/poc_migrations")]
async fn repeated_concurrent_contention_rounds_preserve_invariants(pool: PgPool) {
    for round in 0..10 {
        let product_id = Uuid::new_v4();
        let sku = format!("SUC-UNIQ-ROUND-{round:02}");

        sqlx::query(
            "INSERT INTO poc_inventories (product_id, sku, physical_qty, reserved_qty, sold_qty)
             VALUES ($1, $2, 1, 0, 0)",
        )
        .bind(product_id)
        .bind(&sku)
        .execute(&pool)
        .await
        .expect("seed inventory should succeed");

        let competitors = 4;
        let barrier = Arc::new(Barrier::new(competitors));
        let mut handles = Vec::with_capacity(competitors);

        for _ in 0..competitors {
            let pool_clone = pool.clone();
            let barrier_clone = Arc::clone(&barrier);
            let customer_id = Uuid::new_v4();
            handles.push(tokio::spawn(async move {
                try_reserve_last_unit(&pool_clone, product_id, customer_id, barrier_clone).await
            }));
        }

        let mut winners = 0usize;
        let mut rejections = 0usize;
        for handle in handles {
            match handle
                .await
                .expect("task should not panic")
                .expect("tx should not fail at DB level")
            {
                ReserveOutcome::Reserved(_) => winners += 1,
                ReserveOutcome::InsufficientStock => rejections += 1,
            }
        }

        assert_eq!(winners, 1, "round {round}: exactly 1 winner expected");
        assert_eq!(
            rejections,
            competitors - 1,
            "round {round}: remaining competitors must get InsufficientStock"
        );
    }

    let total_reservations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM poc_stock_reservations")
        .fetch_one(&pool)
        .await
        .expect("count query should succeed");
    assert_eq!(total_reservations, 10);

    let total_movements: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM poc_inventory_movements")
        .fetch_one(&pool)
        .await
        .expect("movement count query should succeed");
    assert_eq!(total_movements, 10);
}
