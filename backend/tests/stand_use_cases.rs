use std::sync::Arc;

use ibaretama::{
    catalog::{
        adapters::outbound::{
            pg_repository::PgCatalogRepository, pg_stand_repository::PgStandRepository,
        },
        application::{
            CatalogService,
            ports::{AddProductImageCommand, CreateProductCommand},
            stand_service::{
                CreateStandCommand, DuplicateStandCommand, StandService, UpdateStandCommand,
            },
        },
        domain::{
            CatalogError,
            money::{Money, ProductPrice},
            product::{
                ImageRepresentationKind, ProductModality, ProductStatus, Sku, Slug, TriStateFlag,
            },
            stand::StandStatus,
        },
    },
    identity::domain::Role,
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

async fn seed_active_unique_product(
    catalog: &CatalogService<PgCatalogRepository>,
    actor_id: Uuid,
    sku: &str,
    slug: &str,
) -> Uuid {
    let fam = catalog.upsert_family("Crassulaceae").await.unwrap();
    let genus = catalog.upsert_genus(fam.id, "Echeveria").await.unwrap();
    let product = catalog
        .create_product(
            actor_id,
            Role::Manager,
            &CreateProductCommand {
                sku: Sku::parse(sku).unwrap(),
                slug: Slug::parse(slug).unwrap(),
                commercial_name: format!("Planta {sku}"),
                description: "Exemplar unico em raiz nua".into(),
                modality: ProductModality::Unique,
                family_id: Some(fam.id),
                genus_id: Some(genus.id),
                species_id: None,
                cultivar: Some("Lola".into()),
                hybrid: None,
                variegation: TriStateFlag::No,
                cristation: TriStateFlag::No,
                light_care: None,
                watering_care: None,
                price: ProductPrice {
                    regular: Some(Money::parse_positive("89.90").unwrap()),
                    promo: None,
                    promo_starts_at: None,
                    promo_ends_at: None,
                },
                cost_price: None,
                weight_grams: Some(150),
                length_cm: Some(Decimal::new(12, 0)),
                width_cm: Some(Decimal::new(12, 0)),
                height_cm: Some(Decimal::new(10, 0)),
            },
            None,
        )
        .await
        .unwrap();

    catalog
        .add_product_image(
            Role::Manager,
            product.id,
            &AddProductImageCommand {
                storage_key: Uuid::new_v4(),
                representation_kind: ImageRepresentationKind::Real,
                alt_text: "Foto real".into(),
                width_px: 800,
                height_px: 800,
                make_primary: true,
            },
        )
        .await
        .unwrap();

    catalog
        .transition_product_status(
            actor_id,
            Role::Manager,
            product.id,
            ProductStatus::Active,
            None,
        )
        .await
        .unwrap();

    product.id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn stand_lifecycle_enforces_stock_rule_slug_immutability_duplication_and_terminal_closed(
    pool: PgPool,
) {
    let actor_id = Uuid::new_v4();
    let catalog = CatalogService::new(PgCatalogRepository::new(pool.clone()));
    let inventory = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let stands = StandService::new(
        PgStandRepository::new(pool.clone()),
        PgInventoryRepository::new(pool.clone()),
    );

    let prod_id = seed_active_unique_product(&catalog, actor_id, "ST-UNQ-1", "st-unq-1").await;

    // 1. Create DRAFT stand
    let stand = stands
        .create_stand(
            Role::Manager,
            CreateStandCommand {
                title: "Stand Verao".into(),
                description: "Plantas raras do video de domingo".into(),
                slug: Slug::parse("stand-verao").unwrap(),
                youtube_url: Some("https://youtu.be/abc123".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(stand.status, StandStatus::Draft);
    assert!(!stand.has_ever_been_published);

    // 2. Publish blocked without cover/items
    assert!(matches!(
        stands
            .publish_stand(actor_id, Role::Manager, stand.id, None)
            .await,
        Err(CatalogError::Conflict(_))
    ));

    // 3. Add cover + associate ACTIVE UNIQUE product with ZERO stock -> publish STILL BLOCKED!
    let cover_key = Uuid::new_v4();
    let (stand, old) = stands
        .set_stand_cover(Role::Manager, stand.id, cover_key)
        .await
        .unwrap();
    assert!(old.is_none());
    let stand = stands
        .set_stand_items(Role::Manager, stand.id, &[prod_id])
        .await
        .unwrap();
    assert_eq!(stand.items.len(), 1);

    let err = stands
        .publish_stand(actor_id, Role::Manager, stand.id, None)
        .await
        .expect_err("stand with zero stock must be blocked from publishing");
    assert!(matches!(err, CatalogError::Conflict(_)));

    // 4. Register INITIAL_ENTRY of 1 unit -> publish SUCCEEDS!
    inventory
        .register_initial_entry(prod_id, 1, actor_id, "Entrada inicial", None)
        .await
        .unwrap();

    let published = stands
        .publish_stand(actor_id, Role::Manager, stand.id, Some("req-pub".into()))
        .await
        .expect("stand should publish once product has available stock");
    assert_eq!(published.status, StandStatus::Published);
    assert!(published.has_ever_been_published);
    assert!(published.published_at.is_some());

    // Audit recorded
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM business_audit WHERE resource_id = $1 AND operation = 'STAND_PUBLISHED'",
    )
    .bind(stand.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    // 5. Slug is immutable after first publication, physical delete is forbidden
    let slug_err = stands
        .update_stand(
            Role::Manager,
            stand.id,
            UpdateStandCommand {
                title: "Stand Verao Editado".into(),
                description: "Descricao atualizada".into(),
                slug: Slug::parse("outro-slug").unwrap(),
                youtube_url: None,
            },
        )
        .await
        .expect_err("slug change after publication must fail");
    assert!(matches!(slug_err, CatalogError::Conflict(_)));

    assert!(matches!(
        stands.delete_draft_stand(Role::Manager, stand.id).await,
        Err(CatalogError::Conflict(_))
    ));

    // Editing title/description keeping the same slug succeeds
    let edited = stands
        .update_stand(
            Role::Manager,
            stand.id,
            UpdateStandCommand {
                title: "Stand Verao Editado".into(),
                description: "Descricao atualizada".into(),
                slug: Slug::parse("stand-verao").unwrap(),
                youtube_url: Some("https://www.youtube.com/watch?v=xyz".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(edited.title, "Stand Verao Editado");

    // 6. Duplicate as new DRAFT with preserved items (no product/stock duplication)
    let dup = stands
        .duplicate_stand(
            Role::Manager,
            stand.id,
            DuplicateStandCommand {
                slug: Slug::parse("stand-verao-copia").unwrap(),
                title: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(dup.status, StandStatus::Draft);
    assert!(!dup.has_ever_been_published);
    assert_eq!(dup.items.len(), 1);
    assert_eq!(dup.items[0].product_id, prod_id);
    assert_eq!(dup.cover_storage_key, Some(cover_key));

    // Deleting duplicated DRAFT succeeds and DOES NOT report cover_key as unreferenced (original still uses it!)
    let unref = stands
        .delete_draft_stand(Role::Manager, dup.id)
        .await
        .unwrap();
    assert!(unref.is_none());

    // 7. Suspend -> Reactivate -> Close -> Terminal CLOSED cannot reactivate or edit
    let suspended = stands
        .suspend_stand(actor_id, Role::Manager, stand.id, None)
        .await
        .unwrap();
    assert_eq!(suspended.status, StandStatus::Suspended);

    let reactivated = stands
        .publish_stand(actor_id, Role::Manager, stand.id, None)
        .await
        .unwrap();
    assert_eq!(reactivated.status, StandStatus::Published);

    let closed = stands
        .close_stand(actor_id, Role::Manager, stand.id, None)
        .await
        .unwrap();
    assert_eq!(closed.status, StandStatus::Closed);

    assert!(matches!(
        stands
            .publish_stand(actor_id, Role::Manager, stand.id, None)
            .await,
        Err(CatalogError::Conflict(_))
    ));
    assert!(matches!(
        stands
            .set_stand_items(Role::Manager, stand.id, &[prod_id])
            .await,
        Err(CatalogError::Conflict(_))
    ));
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn concurrent_stand_transitions_preserve_fsm_consistency(pool: PgPool) {
    let actor_id = Uuid::new_v4();
    let catalog = CatalogService::new(PgCatalogRepository::new(pool.clone()));
    let inventory = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let stands = Arc::new(StandService::new(
        PgStandRepository::new(pool.clone()),
        PgInventoryRepository::new(pool.clone()),
    ));

    let prod_id = seed_active_unique_product(&catalog, actor_id, "ST-CONC-1", "st-conc-1").await;
    inventory
        .register_initial_entry(prod_id, 1, actor_id, "Entrada inicial", None)
        .await
        .unwrap();

    let stand = stands
        .create_stand(
            Role::Manager,
            CreateStandCommand {
                title: "Stand Concorrente".into(),
                description: "Teste de transicao concorrente".into(),
                slug: Slug::parse("stand-concorrente").unwrap(),
                youtube_url: None,
            },
        )
        .await
        .unwrap();
    stands
        .set_stand_cover(Role::Manager, stand.id, Uuid::new_v4())
        .await
        .unwrap();
    stands
        .set_stand_items(Role::Manager, stand.id, &[prod_id])
        .await
        .unwrap();
    stands
        .publish_stand(actor_id, Role::Manager, stand.id, None)
        .await
        .unwrap();

    // Race SUSPEND vs CLOSE concurrently on PUBLISHED stand
    let s1 = Arc::clone(&stands);
    let s2 = Arc::clone(&stands);
    let sid = stand.id;
    let (res_suspend, res_close) = tokio::join!(
        s1.suspend_stand(actor_id, Role::Manager, sid, None),
        s2.close_stand(actor_id, Role::Manager, sid, None),
    );

    // Close always succeeds (valid from both PUBLISHED and SUSPENDED); final state MUST be CLOSED
    assert!(res_close.is_ok());
    let final_stand = stands.find_stand_by_id(sid).await.unwrap().unwrap();
    assert_eq!(final_stand.status, StandStatus::Closed);
    // If close ran first, suspend must have been rejected cleanly
    if res_suspend.is_err() {
        assert!(matches!(res_suspend, Err(CatalogError::Conflict(_))));
    }
}
