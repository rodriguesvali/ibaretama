use ibaretama::inventory::{
    adapters::outbound::pg_repository::PgInventoryRepository,
    application::InventoryService,
    domain::{InventoryError, PublicAvailability},
};
use sqlx::PgPool;
use uuid::Uuid;

async fn seed_product(pool: &PgPool, sku: &str, modality: &str, status: &str) -> Uuid {
    let id = Uuid::new_v4();
    let activated = status != "DRAFT";
    sqlx::query(
        "INSERT INTO products (id, sku, slug, commercial_name, modality, status, has_ever_been_activated, price_regular)
         VALUES ($1, $2, $3, $4, $5::product_modality, $6::product_status, $7, 35.00)",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_lowercase())
    .bind(format!("Planta {sku}"))
    .bind(modality)
    .bind(status)
    .bind(activated)
    .execute(pool)
    .await
    .expect("seed product");
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn initial_entry_records_balance_movement_and_audit_and_enforces_rules(pool: PgPool) {
    let service = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let actor_id = Uuid::new_v4();

    let std_id = seed_product(&pool, "STD-01", "STANDARD", "ACTIVE").await;
    let uniq_id = seed_product(&pool, "UNQ-01", "UNIQUE", "ACTIVE").await;
    let kit_id = seed_product(&pool, "KIT-01", "KIT", "ACTIVE").await;

    // 0. Before INITIAL_ENTRY, single-SKU products have stock_balance = None (no inventory row yet)
    let before_map = service
        .list_availabilities(&[std_id, uniq_id, kit_id])
        .await
        .expect("availability batch query before initial entry");
    assert_eq!(before_map[&std_id].stock_balance, None);
    assert_eq!(before_map[&std_id].available_qty, 0);
    assert_eq!(
        before_map[&std_id].public_availability,
        PublicAvailability::OutOfStock
    );
    assert_eq!(before_map[&uniq_id].stock_balance, None);
    assert_eq!(before_map[&kit_id].stock_balance, None);

    // 1. KIT cannot hold own inventory
    let kit_err = service
        .register_initial_entry(kit_id, 2, actor_id, "Entrada kit", None)
        .await
        .expect_err("KIT must reject own inventory");
    assert!(matches!(kit_err, InventoryError::KitHasNoOwnStock));

    // 2. UNIQUE cannot receive > 1 unit
    let uniq_over = service
        .register_initial_entry(uniq_id, 2, actor_id, "Entrada unica", None)
        .await
        .expect_err("UNIQUE > 1 must fail");
    assert!(matches!(uniq_over, InventoryError::InvalidInput(_)));

    // 3. Valid UNIQUE initial entry of 1 unit succeeds and writes movement + audit
    let uniq_res = service
        .register_initial_entry(
            uniq_id,
            1,
            actor_id,
            "Entrada inicial exemplar unico",
            Some("req-inv-1".into()),
        )
        .await
        .expect("UNIQUE initial entry should succeed");
    assert_eq!(uniq_res.balance.physical, 1);
    assert_eq!(uniq_res.balance.available(), 1);

    // 4. Second initial entry on same SKU fails with Conflict
    let dup = service
        .register_initial_entry(uniq_id, 1, actor_id, "Duplicada", None)
        .await
        .expect_err("duplicate initial entry must conflict");
    assert!(matches!(dup, InventoryError::Conflict(_)));

    let audit_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM business_audit
         WHERE operation = 'INVENTORY_INITIAL_ENTRY' AND resource_id = $1",
    )
    .bind(uniq_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_rows, 1);

    // 5. STANDARD entry of 5 units -> Available
    service
        .register_initial_entry(std_id, 5, actor_id, "Lote inicial", None)
        .await
        .expect("STANDARD initial entry should succeed");

    let avail_map = service
        .list_availabilities(&[std_id, uniq_id])
        .await
        .expect("availability batch query");
    assert_eq!(avail_map[&std_id].available_qty, 5);
    assert_eq!(
        avail_map[&std_id].public_availability,
        PublicAvailability::Available
    );
    assert_eq!(avail_map[&uniq_id].available_qty, 1);
    assert_eq!(
        avail_map[&uniq_id].public_availability,
        PublicAvailability::UniqueAvailable
    );
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn derives_kit_availability_from_active_components_without_duplicating_stock(pool: PgPool) {
    let service = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let actor_id = Uuid::new_v4();

    let comp_a = seed_product(&pool, "COMP-A", "STANDARD", "ACTIVE").await;
    let comp_b = seed_product(&pool, "COMP-B", "STANDARD", "ACTIVE").await;
    let kit_id = seed_product(&pool, "KIT-MIX", "KIT", "ACTIVE").await;

    service
        .register_initial_entry(comp_a, 7, actor_id, "Entrada A", None)
        .await
        .unwrap();
    service
        .register_initial_entry(comp_b, 2, actor_id, "Entrada B", None)
        .await
        .unwrap();

    // Kit requires 2x COMP-A and 1x COMP-B -> min(floor(7/2)=3, floor(2/1)=2) = 2 (LowStock)
    sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 2), ($1, $3, 1)",
    )
    .bind(kit_id)
    .bind(comp_a)
    .bind(comp_b)
    .execute(&pool)
    .await
    .unwrap();

    let snap = service
        .get_product_availability(kit_id)
        .await
        .unwrap()
        .expect("kit availability snapshot");
    assert_eq!(snap.available_qty, 2);
    assert_eq!(snap.public_availability, PublicAvailability::LowStock);

    // Deactivating COMP-B immediately drops derived kit availability to 0 (DOM-04)
    sqlx::query("UPDATE products SET status = 'INACTIVE'::product_status WHERE id = $1")
        .bind(comp_b)
        .execute(&pool)
        .await
        .unwrap();

    let snap_inactive = service
        .get_product_availability(kit_id)
        .await
        .unwrap()
        .expect("kit availability after component deactivation");
    assert_eq!(snap_inactive.available_qty, 0);
    assert_eq!(
        snap_inactive.public_availability,
        PublicAvailability::OutOfStock
    );
}
