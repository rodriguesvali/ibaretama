use ibaretama::{
    catalog::{
        adapters::outbound::pg_repository::PgCatalogRepository,
        application::{
            CatalogService,
            ports::{CreateProductCommand, KitComponentInput, UpdateProductCommand},
        },
        domain::{
            CatalogError,
            money::{Money, ProductPrice},
            product::{ProductModality, ProductStatus, Sku, Slug, TriStateFlag},
        },
    },
    identity::domain::Role,
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

async fn seed_real_photo(pool: &PgPool, product_id: Uuid) {
    sqlx::query(
        "INSERT INTO product_images (id, product_id, storage_key, position, is_primary, representation_kind, width_px, height_px)
         VALUES ($1, $2, $3, 0, TRUE, 'REAL'::image_representation_kind, 800, 800)",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(Uuid::new_v4())
    .execute(pool)
    .await
    .expect("seed photo");
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn taxonomy_product_lifecycle_immutability_and_price_audit(pool: PgPool) {
    let svc = CatalogService::new(PgCatalogRepository::new(pool.clone()));
    let admin_id = Uuid::new_v4();
    let manager_id = Uuid::new_v4();

    // 1. Progressive manual taxonomy deduplicates normalized names (DOM-02)
    let fam1 = svc.upsert_family("Crassulaceae").await.unwrap();
    let fam2 = svc.upsert_family("  crassulaceae ").await.unwrap();
    assert_eq!(fam1.id, fam2.id);

    let genus = svc.upsert_genus(fam1.id, "Echeveria").await.unwrap();
    let species = svc.upsert_species(genus.id, "elegans").await.unwrap();
    assert_eq!(svc.list_families(Some("crass")).await.unwrap().len(), 1);

    // 2. MANAGER cannot set cost_price (ADR-006 / LOG-09)
    let cmd_with_cost = CreateProductCommand {
        sku: Sku::parse("UNQ-ELEG-01").unwrap(),
        slug: Slug::parse("echeveria-elegans-matriz").unwrap(),
        commercial_name: "Echeveria elegans Matriz".into(),
        description: "Exemplar unico em raiz nua".into(),
        modality: ProductModality::Unique,
        family_id: Some(fam1.id),
        genus_id: Some(genus.id),
        species_id: Some(species.id),
        cultivar: None,
        hybrid: None,
        variegation: TriStateFlag::No,
        cristation: TriStateFlag::No,
        light_care: Some("Sol pleno".into()),
        watering_care: Some("Rega moderada".into()),
        price: ProductPrice {
            regular: Some(Money::parse_positive("79.90").unwrap()),
            promo: None,
            promo_starts_at: None,
            promo_ends_at: None,
        },
        cost_price: Some(Money::parse_non_negative("25.00").unwrap()),
        weight_grams: Some(180),
        length_cm: Some(Decimal::new(14, 0)),
        width_cm: Some(Decimal::new(14, 0)),
        height_cm: Some(Decimal::new(10, 0)),
    };

    let mgr_cost_err = svc
        .create_product(manager_id, Role::Manager, &cmd_with_cost, None)
        .await
        .expect_err("MANAGER setting cost_price must fail");
    assert!(matches!(mgr_cost_err, CatalogError::Forbidden(_)));

    // 3. ADMIN creates product with cost_price -> starts DRAFT
    let created = svc
        .create_product(admin_id, Role::Admin, &cmd_with_cost, Some("req-p1".into()))
        .await
        .expect("ADMIN product creation should succeed");
    assert_eq!(created.status, ProductStatus::Draft);
    assert_eq!(created.cost_price.unwrap().to_brl_string(), "25.00");

    // 4. Activation without photo is rejected (DOM-03)
    let no_photo_err = svc
        .transition_product_status(
            manager_id,
            Role::Manager,
            created.id,
            ProductStatus::Active,
            None,
        )
        .await
        .expect_err("activation without photo must fail");
    assert!(matches!(no_photo_err, CatalogError::InvalidInput(_)));

    // 5. After photo exists, activation succeeds (even with zero stock, DOM-01.5)
    seed_real_photo(&pool, created.id).await;
    let active = svc
        .transition_product_status(
            manager_id,
            Role::Manager,
            created.id,
            ProductStatus::Active,
            Some("req-act".into()),
        )
        .await
        .expect("activation with photo should succeed");
    assert_eq!(active.status, ProductStatus::Active);
    assert!(active.has_ever_been_activated);

    // 6. SKU is now immutable (DOM-01.7) and physical deletion is rejected (DOM-01.8)
    let sku_change = UpdateProductCommand {
        sku: Sku::parse("CHANGED-SKU").unwrap(),
        slug: active.slug.clone(),
        commercial_name: active.commercial_name.clone(),
        description: active.description.clone(),
        modality: active.modality,
        family_id: active.family_id,
        genus_id: active.genus_id,
        species_id: active.species_id,
        cultivar: active.cultivar.clone(),
        hybrid: active.hybrid.clone(),
        variegation: active.variegation,
        cristation: active.cristation,
        light_care: active.light_care.clone(),
        watering_care: active.watering_care.clone(),
        price: active.price,
        cost_price_update: None,
        weight_grams: active.weight_grams,
        length_cm: active.length_cm,
        width_cm: active.width_cm,
        height_cm: active.height_cm,
    };
    let immutable_err = svc
        .update_product(manager_id, Role::Manager, active.id, &sku_change, None)
        .await
        .expect_err("changing SKU after activation must fail");
    assert!(matches!(immutable_err, CatalogError::Conflict(_)));

    let del_err = svc
        .delete_draft_product(Role::Admin, active.id)
        .await
        .expect_err("activated product cannot be physically deleted");
    assert!(matches!(del_err, CatalogError::Conflict(_)));

    // 7. Changing price writes PRODUCT_PRICE_CHANGED to business_audit (DOM-09)
    let mut price_update = sku_change;
    price_update.sku = active.sku.clone();
    price_update.price.promo = Some(Money::parse_positive("69.90").unwrap());
    svc.update_product(
        manager_id,
        Role::Manager,
        active.id,
        &price_update,
        Some("req-price".into()),
    )
    .await
    .expect("MANAGER updating promo price without touching cost_price succeeds");

    let price_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM business_audit
         WHERE operation = 'PRODUCT_PRICE_CHANGED' AND resource_id = $1",
    )
    .bind(active.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    // 1 on initial create with price + 1 on promo update
    assert_eq!(price_audits, 2);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn kit_composition_rejects_nested_kits_and_allows_draft_delete(pool: PgPool) {
    let svc = CatalogService::new(PgCatalogRepository::new(pool));
    let manager_id = Uuid::new_v4();

    let make_cmd = |sku: &str, slug: &str, modality: ProductModality| CreateProductCommand {
        sku: Sku::parse(sku).unwrap(),
        slug: Slug::parse(slug).unwrap(),
        commercial_name: format!("Item {sku}"),
        description: "Desc".into(),
        modality,
        family_id: None,
        genus_id: None,
        species_id: None,
        cultivar: None,
        hybrid: None,
        variegation: TriStateFlag::Unknown,
        cristation: TriStateFlag::Unknown,
        light_care: None,
        watering_care: None,
        price: ProductPrice {
            regular: Some(Money::parse_positive("40.00").unwrap()),
            promo: None,
            promo_starts_at: None,
            promo_ends_at: None,
        },
        cost_price: None,
        weight_grams: Some(200),
        length_cm: Some(Decimal::new(15, 0)),
        width_cm: Some(Decimal::new(15, 0)),
        height_cm: Some(Decimal::new(10, 0)),
    };

    let std_prod = svc
        .create_product(
            manager_id,
            Role::Manager,
            &make_cmd("STD-10", "std-10", ProductModality::Standard),
            None,
        )
        .await
        .unwrap();
    let kit_a = svc
        .create_product(
            manager_id,
            Role::Manager,
            &make_cmd("KIT-A", "kit-a", ProductModality::Kit),
            None,
        )
        .await
        .unwrap();
    let kit_b = svc
        .create_product(
            manager_id,
            Role::Manager,
            &make_cmd("KIT-B", "kit-b", ProductModality::Kit),
            None,
        )
        .await
        .unwrap();

    // Nested kit rejected
    let nested_err = svc
        .set_kit_components(
            Role::Manager,
            kit_a.id,
            &[KitComponentInput {
                component_id: kit_b.id,
                quantity: 2,
            }],
        )
        .await
        .expect_err("nested kit must fail");
    assert!(matches!(nested_err, CatalogError::InvalidInput(_)));

    // Valid kit with 2 units of STD-10 succeeds
    let updated_kit = svc
        .set_kit_components(
            Role::Manager,
            kit_a.id,
            &[KitComponentInput {
                component_id: std_prod.id,
                quantity: 2,
            }],
        )
        .await
        .expect("valid kit composition should succeed");
    assert_eq!(updated_kit.kit_components.len(), 1);
    assert_eq!(updated_kit.kit_components[0].quantity, 2);

    // Unused never-activated DRAFT (kit_b) can be physically deleted
    svc.delete_draft_product(Role::Manager, kit_b.id)
        .await
        .expect("unreferenced DRAFT product can be deleted");
    assert!(svc.find_product_by_id(kit_b.id).await.unwrap().is_none());
}
