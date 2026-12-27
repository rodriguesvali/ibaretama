use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use ibaretama::{
    bootstrap::build_router_with_verifier,
    catalog::{
        adapters::outbound::{
            pg_repository::PgCatalogRepository, pg_stand_repository::PgStandRepository,
        },
        application::{
            CatalogService,
            ports::{AddProductImageCommand, CreateProductCommand},
            stand_service::{CreateStandCommand, StandService},
        },
        domain::{
            money::{Money, ProductPrice},
            product::{
                ImageRepresentationKind, ProductModality, ProductStatus, Sku, Slug, TriStateFlag,
            },
        },
    },
    config::{AppConfig, AppEnv},
    identity::{
        adapters::inbound::http::SharedTokenVerifier,
        application::ports::IdentityTokenVerifier,
        domain::{ExternalIdentity, IdentityError, Role, VerifiedGoogleClaims},
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;

#[derive(Clone)]
struct DummyVerifier;

impl IdentityTokenVerifier for DummyVerifier {
    async fn verify_id_token(
        &self,
        raw_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(VerifiedGoogleClaims {
            identity: ExternalIdentity::new("https://accounts.google.com", raw_token)?,
            email: None,
            email_verified: true,
            full_name: "Dummy".into(),
        })
    }
}

async fn setup_app(pool: &PgPool) -> Router {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.unwrap();

    let config = AppConfig {
        app_env: AppEnv::Test,
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        database_url: "postgres://unused@localhost:5432/unused".to_string(),
        cookie_secure: true,
        google_client_id: None,
        allowed_origins: vec!["https://ibaretama.example".to_string()],
        image_storage_path: std::env::temp_dir().join("ibaretama-og-test"),
        public_base_url: "https://ibaretama.example".to_string(),
    };

    build_router_with_verifier(
        pool.clone(),
        &config,
        SharedTokenVerifier::new(DummyVerifier),
    )
}

async fn get_html(app: &Router, uri: &str) -> (StatusCode, String, String) {
    let res = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let ct = res
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let body =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    (status, ct, body)
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn renders_escaped_open_graph_for_public_entities_and_hides_drafts(pool: PgPool) {
    let app = setup_app(&pool).await;
    let actor_id = Uuid::new_v4();
    let catalog = CatalogService::new(PgCatalogRepository::new(pool.clone()));
    let inventory = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let stands = StandService::new(
        PgStandRepository::new(pool.clone()),
        PgInventoryRepository::new(pool.clone()),
    );

    let fam = catalog.upsert_family("Crassulaceae").await.unwrap();
    let genus = catalog.upsert_genus(fam.id, "Echeveria").await.unwrap();

    // Active product containing XSS attempt in name/description AND private cost_price
    let active_prod = catalog
        .create_product(
            actor_id,
            Role::Admin,
            &CreateProductCommand {
                sku: Sku::parse("OG-UNQ-1").unwrap(),
                slug: Slug::parse("echeveria-og-xss").unwrap(),
                commercial_name: r#"Echeveria "Lola" <script>alert(1)</script>"#.into(),
                description: r#"Rara & linda 'destaque'"#.into(),
                modality: ProductModality::Unique,
                family_id: Some(fam.id),
                genus_id: Some(genus.id),
                species_id: None,
                cultivar: Some("Lola".into()),
                hybrid: None,
                variegation: TriStateFlag::Yes,
                cristation: TriStateFlag::No,
                light_care: None,
                watering_care: None,
                price: ProductPrice {
                    regular: Some(Money::parse_positive("149.90").unwrap()),
                    promo: None,
                    promo_starts_at: None,
                    promo_ends_at: None,
                },
                cost_price: Some(Money::parse_non_negative("37.77").unwrap()),
                weight_grams: Some(150),
                length_cm: Some(Decimal::new(12, 0)),
                width_cm: Some(Decimal::new(12, 0)),
                height_cm: Some(Decimal::new(10, 0)),
            },
            None,
        )
        .await
        .unwrap();

    let img_key = Uuid::new_v4();
    catalog
        .add_product_image(
            Role::Admin,
            active_prod.id,
            &AddProductImageCommand {
                storage_key: img_key,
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
            Role::Admin,
            active_prod.id,
            ProductStatus::Active,
            None,
        )
        .await
        .unwrap();
    inventory
        .register_initial_entry(active_prod.id, 1, actor_id, "Entrada inicial", None)
        .await
        .unwrap();

    // Draft product (must NOT leak title/description/image)
    catalog
        .create_product(
            actor_id,
            Role::Admin,
            &CreateProductCommand {
                sku: Sku::parse("OG-DRAFT-1").unwrap(),
                slug: Slug::parse("segredo-rascunho").unwrap(),
                commercial_name: "TITULO_PRIVADO_PRODUTO".into(),
                description: "DESC_PRIVADA".into(),
                modality: ProductModality::Standard,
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
                    regular: None,
                    promo: None,
                    promo_starts_at: None,
                    promo_ends_at: None,
                },
                cost_price: None,
                weight_grams: None,
                length_cm: None,
                width_cm: None,
                height_cm: None,
            },
            None,
        )
        .await
        .unwrap();

    // Published stand with XSS chars in title + Draft stand
    let stand = stands
        .create_stand(
            Role::Admin,
            CreateStandCommand {
                title: r#"Stand <img src=x onerror=alert(1)> & Verao"#.into(),
                description: "Edicao especial do canal".into(),
                slug: Slug::parse("stand-og-teste").unwrap(),
                youtube_url: None,
            },
        )
        .await
        .unwrap();
    let cover_key = Uuid::new_v4();
    stands
        .set_stand_cover(Role::Admin, stand.id, cover_key)
        .await
        .unwrap();
    stands
        .set_stand_items(Role::Admin, stand.id, &[active_prod.id])
        .await
        .unwrap();
    stands
        .publish_stand(actor_id, Role::Admin, stand.id, None)
        .await
        .unwrap();

    stands
        .create_stand(
            Role::Admin,
            CreateStandCommand {
                title: "STAND_RASCUNHO_SECRETO".into(),
                description: "Nao publicar".into(),
                slug: Slug::parse("stand-rascunho-privado").unwrap(),
                youtube_url: None,
            },
        )
        .await
        .unwrap();

    // 1. Product OG page -> 200 OK, escaped XSS, canonical, og:image, BRL price, ZERO cost_price
    let (st, ct, html) = get_html(&app, "/produtos/echeveria-og-xss").await;
    assert_eq!(st, StatusCode::OK);
    assert!(ct.starts_with("text/html"));
    if option_env!("IBAR_ANGULAR_INDEX").is_some() {
        assert!(html.contains("<script src=\"main-"));
        assert!(html.contains("href=\"styles-"));
    }
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(html.contains(
        r#"<link rel="canonical" href="https://ibaretama.example/produtos/echeveria-og-xss">"#
    ));
    assert!(html.contains(&format!(
        r#"<meta property="og:image" content="https://ibaretama.example/media/images/{img_key}/800.webp">"#
    )));
    assert!(html.contains("R$ 149,90"));
    assert!(html.contains("raiz nua"));
    assert!(!html.contains("37.77") && !html.contains("37,77"));

    // 2. Stand OG page -> 200 OK, escaped XSS, canonical, cover og:image
    let (st, ct, html) = get_html(&app, "/stands/stand-og-teste").await;
    assert_eq!(st, StatusCode::OK);
    assert!(ct.starts_with("text/html"));
    assert!(!html.contains("<img src=x"));
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(html.contains(
        r#"<link rel="canonical" href="https://ibaretama.example/stands/stand-og-teste">"#
    ));
    assert!(html.contains(&format!(
        r#"<meta property="og:image" content="https://ibaretama.example/media/images/{cover_key}/800.webp">"#
    )));

    // 3. Suspended stand preserves OG URL with status notice
    stands
        .suspend_stand(actor_id, Role::Admin, stand.id, None)
        .await
        .unwrap();
    let (st, _, susp_html) = get_html(&app, "/stands/stand-og-teste").await;
    assert_eq!(st, StatusCode::OK);
    assert!(susp_html.contains("[Stand suspenso]"));

    // 4. Draft product & Draft stand return 404 without leaking private titles
    let (st, _, draft_prod_html) = get_html(&app, "/produtos/segredo-rascunho").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert!(!draft_prod_html.contains("TITULO_PRIVADO_PRODUTO"));

    let (st, _, draft_stand_html) = get_html(&app, "/stands/stand-rascunho-privado").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert!(!draft_stand_html.contains("STAND_RASCUNHO_SECRETO"));
}
