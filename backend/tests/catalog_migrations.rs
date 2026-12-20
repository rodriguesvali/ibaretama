use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn catalog_and_inventory_migration_enforces_domain_constraints(pool: PgPool) {
    let prod_id = Uuid::new_v4();

    // 1. Valid DRAFT product with valid regular + promo prices
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, price_regular, price_promo)
         VALUES ($1, 'SUC-001', 'echeveria-elegans', 'Echeveria elegans', 'STANDARD'::product_modality, 45.00, 39.90)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .expect("valid product insert should succeed");

    // 2. Promo price >= regular price must fail CHECK (23514)
    let bad_promo = sqlx::query("UPDATE products SET price_promo = 45.00 WHERE id = $1")
        .bind(prod_id)
        .execute(&pool)
        .await
        .expect_err("promo >= regular must violate CHECK");
    assert_eq!(
        bad_promo
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23514")
    );

    // 3. Kit self-reference must fail CHECK (23514)
    let self_ref = sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $1, 1)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .expect_err("kit self-reference must violate CHECK");
    assert_eq!(
        self_ref
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23514")
    );

    // 4. Single primary image per product (23505)
    sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, width_px, height_px)
         VALUES ($1, $2, $3, 0, TRUE, 'REAL'::image_representation_kind, 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(prod_id)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .expect("first primary image should succeed");

    let dup_primary = sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, width_px, height_px)
         VALUES ($1, $2, $3, 1, TRUE, 'REAL'::image_representation_kind, 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(prod_id)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .expect_err("second primary image must violate partial unique index");
    assert_eq!(
        dup_primary
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23505")
    );

    // 5. Inventory commitments cannot exceed physical_qty (23514)
    let bad_inv = sqlx::query(
        "INSERT INTO inventories (product_id, physical_qty, reserved_qty, sold_qty)
         VALUES ($1, 1, 1, 1)",
    )
    .bind(prod_id)
    .execute(&pool)
    .await
    .expect_err("reserved + sold > physical must violate CHECK");
    assert_eq!(
        bad_inv
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23514")
    );
}
