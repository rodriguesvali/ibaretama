use chrono::{Duration, Utc};
use ibaretama::{
    checkout::{
        adapters::outbound::pg_cart_repository::PgCartRepository,
        application::{
            CartService,
            ports::{AddCartItemCommand, CartMergeOutcome, CartOwner, UpdateCartItemCommand},
        },
        domain::{
            CheckoutError,
            cart::{CartDivergenceKind, CartStatus, hash_anonymous_token},
        },
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
};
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

async fn seed_active_product(pool: &PgPool, sku: &str, modality: &str, price: Decimal) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated, price_regular)
         VALUES ($1, $2, $3, $4, $5::product_modality, 'ACTIVE'::product_status, TRUE, $6)",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .bind(modality)
    .bind(price)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn kit_component_swap_with_same_price_persists_divergence_across_reads_until_explicit_acceptance(
    pool: PgPool,
) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let staff = Uuid::new_v4();
    let customer = seed_customer(&pool).await;

    let comp_a = seed_active_product(&pool, "KIT-COMP-A", "STANDARD", Decimal::new(3000, 2)).await;
    let comp_b = seed_active_product(&pool, "KIT-COMP-B", "STANDARD", Decimal::new(3000, 2)).await;
    let comp_c = seed_active_product(&pool, "KIT-COMP-C", "STANDARD", Decimal::new(3000, 2)).await;
    let kit_id = seed_active_product(&pool, "KIT-SWAP-1", "KIT", Decimal::new(8500, 2)).await;

    for pid in [comp_a, comp_b, comp_c] {
        inv_svc
            .register_initial_entry(pid, 5, staff, "Inicial", None)
            .await
            .unwrap();
    }

    sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 1), ($1, $3, 1)",
    )
    .bind(kit_id)
    .bind(comp_a)
    .bind(comp_b)
    .execute(&pool)
    .await
    .unwrap();

    let now = Utc::now();
    let owner = CartOwner::Customer(customer);

    let added = cart_svc
        .add_item(AddCartItemCommand {
            owner: owner.clone(),
            product_id: kit_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    assert!(!added.evaluated.requires_acceptance);
    assert_eq!(added.evaluated.subtotal, Decimal::new(8500, 2));

    // COM-01 acceptance scenario: swap kit component B -> C while keeping exact same price R$ 85,00!
    sqlx::query("DELETE FROM kit_components WHERE kit_id = $1 AND component_id = $2")
        .bind(kit_id)
        .bind(comp_b)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 1)")
        .bind(kit_id)
        .bind(comp_c)
        .execute(&pool)
        .await
        .unwrap();

    // Reading the cart TWICE MUST keep signaling KitCompositionChanged (read never updates seen offer!)
    let read_1 = cart_svc.get_cart(&owner, now).await.unwrap();
    assert!(read_1.evaluated.requires_acceptance);
    assert_eq!(
        read_1.evaluated.divergences[0].kind,
        CartDivergenceKind::KitCompositionChanged
    );

    let read_2 = cart_svc.get_cart(&owner, now).await.unwrap();
    assert!(read_2.evaluated.requires_acceptance);
    assert_eq!(
        read_2.evaluated.divergences[0].kind,
        CartDivergenceKind::KitCompositionChanged
    );

    // Stale expected_version returns 409 Conflict!
    let stale = cart_svc
        .accept_divergences(&owner, Some(read_2.version + 99), now)
        .await;
    assert!(matches!(stale, Err(CheckoutError::Conflict(_))));

    // Explicit acceptance clears the divergence and advances version
    let accepted = cart_svc
        .accept_divergences(&owner, Some(read_2.version), now)
        .await
        .unwrap();
    assert!(!accepted.evaluated.requires_acceptance);
    assert!(accepted.evaluated.divergences.is_empty());
    assert!(accepted.version > read_2.version);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn anonymous_cart_merge_on_login_is_idempotent_caps_unique_and_expires_only_origin(
    pool: PgPool,
) {
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let staff = Uuid::new_v4();
    let cust_link = seed_customer(&pool).await;
    let cust_merge = seed_customer(&pool).await;

    let std_id = seed_active_product(&pool, "MRG-STD-1", "STANDARD", Decimal::new(4000, 2)).await;
    let unq_id = seed_active_product(&pool, "MRG-UNQ-1", "UNIQUE", Decimal::new(19000, 2)).await;
    inv_svc
        .register_initial_entry(std_id, 10, staff, "Inicial STD", None)
        .await
        .unwrap();
    inv_svc
        .register_initial_entry(unq_id, 1, staff, "Inicial UNQ", None)
        .await
        .unwrap();

    let now = Utc::now();

    // Case 1: Customer WITHOUT existing cart -> anonymous cart is linked directly and stays ACTIVE
    let anon_1 = cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::AnonymousNew,
            product_id: std_id,
            quantity: 2,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    let raw_token_1 = anon_1.new_anonymous_token.clone().unwrap();

    let link_outcome = cart_svc
        .merge_anonymous_cart_on_login(&raw_token_1, cust_link, now, Some("req-link".into()))
        .await
        .unwrap();
    assert_eq!(
        link_outcome,
        CartMergeOutcome::LinkedAnonymousToCustomer {
            cart_id: anon_1.cart_id.unwrap()
        }
    );

    // Repeated login with the same old token is a strict no-op (never duplicates items!)
    let repeat_link = cart_svc
        .merge_anonymous_cart_on_login(&raw_token_1, cust_link, now, None)
        .await
        .unwrap();
    assert_eq!(repeat_link, CartMergeOutcome::NoAnonymousCart);

    let linked_view = cart_svc
        .get_cart(&CartOwner::Customer(cust_link), now)
        .await
        .unwrap();
    assert_eq!(linked_view.cart_id, anon_1.cart_id);
    assert_eq!(linked_view.evaluated.items[0].quantity, 2);

    // Case 2: Customer WITH existing cart -> sums STANDARD, caps UNIQUE at 1, expires ONLY anonymous cart!
    let cust_owner = CartOwner::Customer(cust_merge);
    let cust_cart = cart_svc
        .add_item(AddCartItemCommand {
            owner: cust_owner.clone(),
            product_id: std_id,
            quantity: 2,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    cart_svc
        .add_item(AddCartItemCommand {
            owner: cust_owner.clone(),
            product_id: unq_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();

    // Anonymous cart also has 3x std_id and 1x unq_id
    let anon_2 = cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::AnonymousNew,
            product_id: std_id,
            quantity: 3,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    let raw_token_2 = anon_2.new_anonymous_token.clone().unwrap();
    cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::AnonymousTokenHash(hash_anonymous_token(&raw_token_2)),
            product_id: unq_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();

    let merge_outcome = cart_svc
        .merge_anonymous_cart_on_login(&raw_token_2, cust_merge, now, Some("req-merge".into()))
        .await
        .unwrap();
    assert_eq!(
        merge_outcome,
        CartMergeOutcome::MergedIntoCustomerCart {
            customer_cart_id: cust_cart.cart_id.unwrap(),
            expired_anonymous_cart_id: anon_2.cart_id.unwrap(),
        }
    );

    // Repeated login does NOT double-sum!
    assert_eq!(
        cart_svc
            .merge_anonymous_cart_on_login(&raw_token_2, cust_merge, now, None)
            .await
            .unwrap(),
        CartMergeOutcome::NoAnonymousCart
    );

    let merged_view = cart_svc.get_cart(&cust_owner, now).await.unwrap();
    let m_std = merged_view
        .evaluated
        .items
        .iter()
        .find(|i| i.product_id == std_id)
        .unwrap();
    let m_unq = merged_view
        .evaluated
        .items
        .iter()
        .find(|i| i.product_id == unq_id)
        .unwrap();
    assert_eq!(m_std.quantity, 5);
    assert_eq!(m_unq.quantity, 1);

    // Verify ONLY the anonymous origin cart is EXPIRED (MERGED) and its token hash was cleared
    let (anon_status, anon_reason, anon_hash): (String, Option<String>, Option<String>) =
        sqlx::query_as(
            "SELECT status::text, expire_reason::text, anonymous_token_hash FROM carts WHERE id = $1",
        )
        .bind(anon_2.cart_id.unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(anon_status, "EXPIRED");
    assert_eq!(anon_reason.as_deref(), Some("MERGED"));
    assert!(anon_hash.is_none());

    // Verify 30-day inactivity expiration and +30-day purge (COM-02)
    let after_31_days = now + Duration::days(31);
    let m1 = cart_svc
        .expire_and_purge_inactive_carts(after_31_days)
        .await
        .unwrap();
    assert_eq!(m1.expired_inactive_count, 2);
    assert_eq!(m1.purged_expired_count, 1); // anon_2 was expired at `now` (>30d ago)

    let after_62_days = now + Duration::days(62);
    let m2 = cart_svc
        .expire_and_purge_inactive_carts(after_62_days)
        .await
        .unwrap();
    assert_eq!(m2.purged_expired_count, 2);

    // Version conflict check on update
    let cust_v = seed_customer(&pool).await;
    let c_owner = CartOwner::Customer(cust_v);
    let v1 = cart_svc
        .add_item(AddCartItemCommand {
            owner: c_owner.clone(),
            product_id: std_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    let v2 = cart_svc
        .update_item_quantity(UpdateCartItemCommand {
            owner: c_owner.clone(),
            product_id: std_id,
            quantity: 3,
            expected_version: Some(v1.version),
            now,
        })
        .await
        .unwrap();
    assert_eq!(v2.status, CartStatus::Active);
    assert!(v2.version > v1.version);

    let conflict = cart_svc
        .update_item_quantity(UpdateCartItemCommand {
            owner: c_owner,
            product_id: std_id,
            quantity: 4,
            expected_version: Some(v1.version), // stale!
            now,
        })
        .await;
    assert!(matches!(conflict, Err(CheckoutError::Conflict(_))));
}
