use chrono::{Duration, Utc};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

async fn seed_customer(pool: &PgPool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn seed_product(pool: &PgPool, sku: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated, price_regular)
         VALUES ($1, $2, $3, $4, 'STANDARD'::product_modality, 'ACTIVE'::product_status, TRUE, 45.00)",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn migration_0004_enforces_single_active_cart_per_owner_and_item_constraints(pool: PgPool) {
    let customer_id = seed_customer(&pool).await;
    let product_id = seed_product(&pool, "CART-MIG-01").await;
    let expires_at = Utc::now() + Duration::days(30);
    let token_hash = "a".repeat(64);

    // 1. Customer can have one ACTIVE cart
    let cust_cart_1 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO carts (id, customer_id, status, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, $3)",
    )
    .bind(cust_cart_1)
    .bind(customer_id)
    .bind(expires_at)
    .execute(&pool)
    .await
    .unwrap();

    // Second ACTIVE cart for the same customer must fail (uq_carts_active_customer)
    let dup_cust = sqlx::query(
        "INSERT INTO carts (id, customer_id, status, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, $3)",
    )
    .bind(Uuid::new_v4())
    .bind(customer_id)
    .bind(expires_at)
    .execute(&pool)
    .await;
    assert!(dup_cust.is_err());

    // After marking first cart CONVERTED, customer can open a new ACTIVE cart
    sqlx::query(
        "UPDATE carts SET status = 'CONVERTED'::cart_status, converted_at = NOW() WHERE id = $1",
    )
    .bind(cust_cart_1)
    .execute(&pool)
    .await
    .unwrap();

    let cust_cart_2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO carts (id, customer_id, status, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, $3)",
    )
    .bind(cust_cart_2)
    .bind(customer_id)
    .bind(expires_at)
    .execute(&pool)
    .await
    .unwrap();

    // 2. Anonymous cart enforces unique active token hash and exclusive ownership
    let anon_cart = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO carts (id, anonymous_token_hash, status, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, $3)",
    )
    .bind(anon_cart)
    .bind(&token_hash)
    .bind(expires_at)
    .execute(&pool)
    .await
    .unwrap();

    let dup_anon = sqlx::query(
        "INSERT INTO carts (id, anonymous_token_hash, status, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, $3)",
    )
    .bind(Uuid::new_v4())
    .bind(&token_hash)
    .bind(expires_at)
    .execute(&pool)
    .await;
    assert!(dup_anon.is_err());

    // Cannot set both customer_id and anonymous_token_hash
    let dual_owner = sqlx::query(
        "INSERT INTO carts (id, customer_id, anonymous_token_hash, status, expires_at)
         VALUES ($1, $2, $3, 'ACTIVE'::cart_status, $4)",
    )
    .bind(Uuid::new_v4())
    .bind(customer_id)
    .bind("b".repeat(64))
    .bind(expires_at)
    .execute(&pool)
    .await;
    assert!(dual_owner.is_err());

    // 3. cart_items enforces UNIQUE(cart_id, product_id) and quantity > 0
    sqlx::query(
        "INSERT INTO cart_items (id, cart_id, product_id, quantity, seen_unit_price)
         VALUES ($1, $2, $3, 2, $4)",
    )
    .bind(Uuid::new_v4())
    .bind(cust_cart_2)
    .bind(product_id)
    .bind(Decimal::new(4500, 2))
    .execute(&pool)
    .await
    .unwrap();

    let dup_item = sqlx::query(
        "INSERT INTO cart_items (id, cart_id, product_id, quantity, seen_unit_price)
         VALUES ($1, $2, $3, 1, $4)",
    )
    .bind(Uuid::new_v4())
    .bind(cust_cart_2)
    .bind(product_id)
    .bind(Decimal::new(4500, 2))
    .execute(&pool)
    .await;
    assert!(dup_item.is_err());

    let zero_qty = sqlx::query(
        "INSERT INTO cart_items (id, cart_id, product_id, quantity, seen_unit_price)
         VALUES ($1, $2, $3, 0, $4)",
    )
    .bind(Uuid::new_v4())
    .bind(anon_cart)
    .bind(product_id)
    .bind(Decimal::new(4500, 2))
    .execute(&pool)
    .await;
    assert!(zero_qty.is_err());
}
