use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrations = "tests/poc_migrations")]
async fn migration_applies_and_enforces_non_negative_available_check(pool: PgPool) {
    let product_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO poc_inventories (product_id, sku, physical_qty, reserved_qty, sold_qty)
         VALUES ($1, $2, 1, 0, 0)",
    )
    .bind(product_id)
    .bind("SUC-UNIQ-001")
    .execute(&pool)
    .await
    .expect("valid inventory row should insert");

    let err = sqlx::query("UPDATE poc_inventories SET reserved_qty = 2 WHERE product_id = $1")
        .bind(product_id)
        .execute(&pool)
        .await
        .expect_err("over-reserving beyond physical_qty must violate CHECK constraint");

    let db_err = err
        .as_database_error()
        .expect("should be a PostgreSQL database error");
    assert_eq!(
        db_err.code().as_deref(),
        Some("23514"),
        "expected PostgreSQL check_violation (23514)"
    );
}

#[sqlx::test(migrations = "tests/poc_migrations")]
async fn partial_unique_index_limits_customer_to_one_open_reservation(pool: PgPool) {
    let product_id = Uuid::new_v4();
    let customer_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO poc_inventories (product_id, sku, physical_qty, reserved_qty, sold_qty)
         VALUES ($1, $2, 5, 0, 0)",
    )
    .bind(product_id)
    .bind("SUC-STD-001")
    .execute(&pool)
    .await
    .expect("inventory insert should succeed");

    sqlx::query(
        "INSERT INTO poc_stock_reservations (id, product_id, customer_id, quantity, status)
         VALUES ($1, $2, $3, 1, 'ACTIVE')",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(customer_id)
    .execute(&pool)
    .await
    .expect("first open reservation should succeed");

    let err = sqlx::query(
        "INSERT INTO poc_stock_reservations (id, product_id, customer_id, quantity, status)
         VALUES ($1, $2, $3, 1, 'RECONCILING')",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(customer_id)
    .execute(&pool)
    .await
    .expect_err("second open reservation for same customer must violate partial unique index");

    let db_err = err
        .as_database_error()
        .expect("should be a PostgreSQL database error");
    assert_eq!(
        db_err.code().as_deref(),
        Some("23505"),
        "expected PostgreSQL unique_violation (23505)"
    );
}
