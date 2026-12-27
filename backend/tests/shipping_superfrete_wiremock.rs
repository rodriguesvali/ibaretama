use chrono::{Duration, Utc};
use ibaretama::{
    checkout::{
        adapters::outbound::pg_cart_repository::PgCartRepository,
        application::{
            CartService,
            ports::{AddCartItemCommand, CartOwner},
        },
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
    shipping::{
        adapters::outbound::{
            pg_shipping_repository::PgShippingRepository, superfrete::SuperFreteShippingAdapter,
        },
        application::{ShippingQuoteService, ports::SharedShippingProvider},
        domain::ShippingError,
    },
};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

async fn seed_customer_with_address(pool: &PgPool, postal_code: &str, state: &str) -> (Uuid, Uuid) {
    let user_id = Uuid::new_v4();
    let profile_id = Uuid::new_v4();
    let address_id = Uuid::new_v4();

    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(user_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_profiles (id, user_id, full_name) VALUES ($1, $2, 'Cliente Teste')",
    )
    .bind(profile_id)
    .bind(user_id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO addresses (id, customer_profile_id, recipient_name, postal_code, street, number, neighborhood, city, state, is_default)
         VALUES ($1, $2, 'Cliente Teste', $3, 'Rua das Flores', '42', 'Centro', 'Sao Paulo', $4, TRUE)",
    )
    .bind(address_id)
    .bind(profile_id)
    .bind(postal_code)
    .bind(state)
    .execute(pool)
    .await
    .unwrap();

    (user_id, address_id)
}

async fn seed_product_with_dims(
    pool: &PgPool,
    sku: &str,
    modality: &str,
    price: Decimal,
    weight_grams: Option<i32>,
) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, $5::product_modality, 'ACTIVE'::product_status, TRUE,
            $6, $7, 8.00, 8.00, 7.00
         )",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Planta {sku}"))
    .bind(modality)
    .bind(price)
    .bind(weight_grams)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn superfrete_wiremock_enforces_headers_positive_eligibility_decimal_parsing_and_checkout_quote(
    pool: PgPool,
) {
    let mock_server = MockServer::start().await;

    // Activate ONLY SEDEX ('2') from MG -> MG/SP with max 4 transit days and bare_root_confirmed=TRUE!
    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active, evidence_note
         ) VALUES ($1, 'SUPERFRETE', '2', 'SEDEX', 'MG', ARRAY['MG','SP'], TRUE, 4, TRUE, 'Homologado raiz nua')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    // SuperFrete mock verifies Bearer token + mandatory User-Agent header!
    // Also returns an unapproved service ('1' PAC) and an errored service ('17') to prove strict filtering.
    Mock::given(method("POST"))
        .and(path("/api/v0/calculator"))
        .and(header("authorization", "Bearer sf-sandbox-token-test"))
        .and(header(
            "user-agent",
            "Ibaretama/0.1 (dev@ibaretama.example)",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 1,
                "name": "PAC",
                "price": 18.40,
                "delivery_time": 8,
                "company": { "id": 1, "name": "Correios" },
                "has_error": false,
                "error": null
            },
            {
                "id": 2,
                "name": "SEDEX",
                "price": "29.75",
                "delivery_time": 2,
                "delivery_range": { "min": 1, "max": 3 },
                "company": { "id": 1, "name": "Correios" },
                "has_error": false,
                "error": null
            },
            {
                "id": 17,
                "name": "Mini Envios",
                "price": 15.00,
                "delivery_time": 3,
                "has_error": true,
                "error": "Dimensoes excedidas"
            }
        ])))
        .expect(1)
        .mount(&mock_server)
        .await;

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let staff = Uuid::new_v4();
    let (customer_id, address_id) = seed_customer_with_address(&pool, "01153000", "SP").await;

    let comp_a = seed_product_with_dims(
        &pool,
        "SF-COMP-A",
        "STANDARD",
        Decimal::new(3500, 2),
        Some(120),
    )
    .await;
    let kit_id =
        seed_product_with_dims(&pool, "SF-KIT-1", "KIT", Decimal::new(6500, 2), None).await;
    inv_svc
        .register_initial_entry(comp_a, 10, staff, "Inicial", None)
        .await
        .unwrap();
    sqlx::query("INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 2)")
        .bind(kit_id)
        .bind(comp_a)
        .execute(&pool)
        .await
        .unwrap();

    let now = Utc::now();
    let owner = CartOwner::Customer(customer_id);
    // 1x standalone + 1x kit (2x comp_a) = 3 plants consolidated in 1 single box P (no double packaging!)
    cart_svc
        .add_item(AddCartItemCommand {
            owner: owner.clone(),
            product_id: comp_a,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    cart_svc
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

    let adapter = SuperFreteShippingAdapter::new(
        mock_server.uri(),
        "sf-sandbox-token-test",
        "Ibaretama/0.1 (dev@ibaretama.example)",
    )
    .unwrap();
    let ship_svc = ShippingQuoteService::new(
        PgShippingRepository::new(pool.clone()),
        SharedShippingProvider::new(adapter),
        "30140071",
        "MG",
    );

    // 1. Unlisted destination state (AM -> 69000000) is rejected fail-closed BEFORE calling provider!
    let blocked_am = ship_svc
        .quote_cart_by_postal_code(&owner, "69000-000", None, now)
        .await;
    assert!(matches!(blocked_am, Err(ShippingError::Unprocessable(_))));

    // 2. Eligible destination SP (01153-000) calls SuperFrete once, filters out PAC & Mini Envios,
    // keeps ONLY SEDEX with exact Decimal price 29.75 and conservative delivery_days=3!
    let quote = ship_svc
        .quote_cart_by_postal_code(&owner, "01153-000", None, now)
        .await
        .unwrap();
    assert_eq!(quote.package.box_code, "BOX-P-V1");
    assert_eq!(quote.package.plant_count, 3);
    assert_eq!(quote.options.len(), 1);
    assert_eq!(quote.options[0].service_code, "2");
    assert_eq!(quote.options[0].price, "29.75");
    assert_eq!(quote.options[0].delivery_days, 3);
    assert!(quote.expires_at <= now + Duration::minutes(10));

    // 3. Definitive CheckoutQuote reuses matching non-expired ShippingQuote (zero extra HTTP call!)
    let checkout_quote = ship_svc
        .create_checkout_quote(customer_id, address_id, "2", Some(quote.id), now)
        .await
        .unwrap();
    assert_eq!(checkout_quote.items_subtotal, Decimal::new(10000, 2)); // 35.00 + 65.00
    assert_eq!(checkout_quote.shipping_amount, Decimal::new(2975, 2));
    assert_eq!(checkout_quote.total_amount, Decimal::new(12975, 2));
    assert_eq!(checkout_quote.quote_hash.len(), 64);

    // 4. Price change in catalog creates unaccepted divergence -> blocks CheckoutQuote with 409 Conflict!
    sqlx::query("UPDATE products SET price_regular = 40.00 WHERE id = $1")
        .bind(comp_a)
        .execute(&pool)
        .await
        .unwrap();

    let blocked_div = ship_svc
        .create_checkout_quote(customer_id, address_id, "2", Some(quote.id), now)
        .await;
    assert!(matches!(blocked_div, Err(ShippingError::Conflict(_))));
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn superfrete_provider_5xx_returns_provider_unavailable(pool: PgPool) {
    let mock_server = MockServer::start().await;

    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active
         ) VALUES ($1, 'SUPERFRETE', '2', 'SEDEX', 'MG', ARRAY['SP'], TRUE, 4, TRUE)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    Mock::given(method("POST"))
        .and(path("/api/v0/calculator"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&mock_server)
        .await;

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let staff = Uuid::new_v4();
    let (customer_id, _) = seed_customer_with_address(&pool, "01153000", "SP").await;
    let prod = seed_product_with_dims(
        &pool,
        "SF-5XX-1",
        "STANDARD",
        Decimal::new(3000, 2),
        Some(150),
    )
    .await;
    inv_svc
        .register_initial_entry(prod, 5, staff, "Inicial", None)
        .await
        .unwrap();

    let now = Utc::now();
    let owner = CartOwner::Customer(customer_id);
    cart_svc
        .add_item(AddCartItemCommand {
            owner: owner.clone(),
            product_id: prod,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();

    let adapter = SuperFreteShippingAdapter::new(
        mock_server.uri(),
        "sf-token",
        "Ibaretama/0.1 (dev@ibaretama.example)",
    )
    .unwrap();
    let ship_svc = ShippingQuoteService::new(
        PgShippingRepository::new(pool),
        SharedShippingProvider::new(adapter),
        "30140071",
        "MG",
    );

    let err = ship_svc
        .quote_cart_by_postal_code(&owner, "01153000", None, now)
        .await
        .unwrap_err();
    assert!(matches!(err, ShippingError::ProviderUnavailable(_)));
}

#[tokio::test]
#[ignore = "requires live SUPERFRETE_API_TOKEN in environment for sandbox homologation"]
async fn live_superfrete_sandbox_calculator_smoke_test() {
    let _ = dotenvy::dotenv();
    let cfg = ibaretama::config::ShippingConfig::from_env().expect("valid shipping config");
    let sf = cfg
        .superfrete
        .expect("SUPERFRETE_API_TOKEN must be set to run live sandbox smoke test");

    let adapter = SuperFreteShippingAdapter::new(sf.base_url, sf.api_token, sf.user_agent).unwrap();
    let provider = SharedShippingProvider::new(adapter);

    let pkg = ibaretama::shipping::domain::packaging::PackagePlan {
        box_profile_id: Uuid::new_v4(),
        box_code: "BOX-P-V1".into(),
        box_name: "Caixa Pequena Raiz Nua (P)".into(),
        rule_version: 1,
        plant_count: 2,
        net_plants_weight_grams: 260,
        protection_weight_grams: 50,
        tare_grams: 140,
        gross_weight_grams: 450,
        outer_length_cm: "20.00".into(),
        outer_width_cm: "16.00".into(),
        outer_height_cm: "12.00".into(),
        used_volume_cm3: "896.00".into(),
        usable_volume_cm3: "1890.00".into(),
    };

    let options = provider
        .quote(
            &ibaretama::shipping::application::ports::ShippingQuoteProviderRequest {
                origin_postal_code: cfg.origin_postal_code,
                destination_postal_code: "01153000".into(),
                service_codes: vec!["1".into(), "2".into()],
                package: pkg,
                declared_value: Decimal::new(9990, 2),
            },
        )
        .await
        .expect("live SuperFrete sandbox quote should succeed");

    assert!(
        !options.is_empty(),
        "expected at least one shipping option from SuperFrete sandbox"
    );
}
