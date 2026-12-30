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
            melhor_envio::{MelhorEnvioOAuthCredentials, MelhorEnvioShippingAdapter},
            pg_shipping_repository::PgShippingRepository,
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
    matchers::{body_partial_json, header, method, path},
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
async fn melhor_envio_wiremock_enforces_headers_volumes_positive_eligibility_decimal_and_checkout_quote(
    pool: PgPool,
) {
    let mock_server = MockServer::start().await;

    // Activate ONLY Correios SEDEX ('2') from MG -> MG/SP with max 4 transit days and bare_root_confirmed=TRUE!
    // Unapproved carriers (e.g., J&T Express which forbids live plants, or PAC) remain strictly blocked (LOG-01).
    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active, evidence_note
         ) VALUES ($1, 'MELHOR_ENVIO', '2', 'SEDEX', 'MG', ARRAY['MG','SP'], TRUE, 4, TRUE, 'Homologado raiz nua')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    // Melhor Envio API v2 mock verifies Bearer token, User-Agent, Accept, and `volumes[]` payload!
    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/calculate"))
        .and(header("authorization", "Bearer me-sandbox-token-test"))
        .and(header("user-agent", "Ibaretama (dev@ibaretama.example)"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "from": { "postal_code": "30140071" },
            "to": { "postal_code": "01153000" },
            "services": "2",
            "volumes": [
                {
                    "height": 12,
                    "width": 16,
                    "length": 20,
                    "weight": 0.575
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 1,
                "name": "PAC",
                "price": "18.40",
                "custom_price": "18.40",
                "delivery_time": 8,
                "company": { "id": 1, "name": "Correios" }
            },
            {
                "id": 2,
                "name": "SEDEX",
                "price": "31.00",
                "custom_price": "29.75",
                "delivery_time": 2,
                "delivery_range": { "min": 1, "max": 3 },
                "company": { "id": 1, "name": "Correios" }
            },
            {
                "id": 31,
                "name": "Standard",
                "price": "19.90",
                "delivery_time": 3,
                "company": { "id": 9, "name": "J&T Express" }
            },
            {
                "id": 17,
                "name": "Mini Envios",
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

    // 1x standalone (120g) + 1x kit (2x 120g) = 3 plants (360g) + 3*25g protection (75g) + 140g box P tare = 575g (0.575 kg)
    let comp_a = seed_product_with_dims(
        &pool,
        "ME-COMP-A",
        "STANDARD",
        Decimal::new(3500, 2),
        Some(120),
    )
    .await;
    let kit_id =
        seed_product_with_dims(&pool, "ME-KIT-1", "KIT", Decimal::new(6500, 2), None).await;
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

    let adapter = MelhorEnvioShippingAdapter::new(
        mock_server.uri(),
        "me-sandbox-token-test",
        "Ibaretama (dev@ibaretama.example)",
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

    // 2. Eligible destination SP calls Melhor Envio once, filters out PAC, J&T Express & errored Mini Envios,
    // keeps ONLY SEDEX with exact Decimal custom_price 29.75 and conservative delivery_days=3!
    let quote = ship_svc
        .quote_cart_by_postal_code(&owner, "01153-000", None, now)
        .await
        .unwrap();
    assert_eq!(quote.provider_code, "MELHOR_ENVIO");
    assert_eq!(quote.package.box_code, "BOX-P-V1");
    assert_eq!(quote.package.plant_count, 3);
    assert_eq!(quote.package.gross_weight_grams, 575);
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
async fn melhor_envio_provider_5xx_returns_provider_unavailable(pool: PgPool) {
    let mock_server = MockServer::start().await;

    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active
         ) VALUES ($1, 'MELHOR_ENVIO', '2', 'SEDEX', 'MG', ARRAY['SP'], TRUE, 4, TRUE)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/calculate"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&mock_server)
        .await;

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let staff = Uuid::new_v4();
    let (customer_id, _) = seed_customer_with_address(&pool, "01153000", "SP").await;
    let prod = seed_product_with_dims(
        &pool,
        "ME-5XX-1",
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

    let adapter = MelhorEnvioShippingAdapter::new(
        mock_server.uri(),
        "me-token",
        "Ibaretama (dev@ibaretama.example)",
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

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn melhor_envio_oauth2_exchanges_code_and_auto_refreshes_on_401_unauthenticated(
    pool: PgPool,
) {
    let mock_server = MockServer::start().await;

    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active
         ) VALUES ($1, 'MELHOR_ENVIO', '2', 'SEDEX', 'MG', ARRAY['SP'], TRUE, 4, TRUE)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    // 1. Authorization code exchange -> returns initial access_token + refresh_token
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_partial_json(json!({
            "grant_type": "authorization_code",
            "client_id": "client-123",
            "client_secret": "secret-xyz",
            "code": "auth-code-001"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "token_type": "Bearer",
            "expires_in": 2592000,
            "access_token": "expired-access-token-v1",
            "refresh_token": "refresh-token-v1"
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    // 2. First calculate attempt with v1 access token gets 401 Unauthenticated
    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/calculate"))
        .and(header("authorization", "Bearer expired-access-token-v1"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "message": "Unauthenticated."
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    // 3. Adapter automatically exchanges refresh_token for v2 access_token + refresh_token!
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_partial_json(json!({
            "grant_type": "refresh_token",
            "client_id": "client-123",
            "client_secret": "secret-xyz",
            "refresh_token": "refresh-token-v1"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "token_type": "Bearer",
            "expires_in": 2592000,
            "access_token": "fresh-access-token-v2",
            "refresh_token": "refresh-token-v2"
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    // 4. Retry calculate with refreshed v2 access_token succeeds 200 OK!
    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/calculate"))
        .and(header("authorization", "Bearer fresh-access-token-v2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 2,
                "name": "SEDEX",
                "price": "27.90",
                "delivery_time": 2,
                "company": { "id": 1, "name": "Correios" }
            }
        ])))
        .expect(1)
        .mount(&mock_server)
        .await;

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let (customer_id, _) = seed_customer_with_address(&pool, "01153000", "SP").await;
    let prod = seed_product_with_dims(
        &pool,
        "ME-OAUTH-1",
        "STANDARD",
        Decimal::new(4500, 2),
        Some(140),
    )
    .await;
    inv_svc
        .register_initial_entry(prod, 5, Uuid::new_v4(), "Inicial", None)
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

    let ship_repo = PgShippingRepository::new(pool.clone());
    let adapter = MelhorEnvioShippingAdapter::with_oauth(
        mock_server.uri(),
        MelhorEnvioOAuthCredentials {
            client_id: "client-123".into(),
            client_secret: "secret-xyz".into(),
            redirect_uri: "http://localhost:8080/api/v1/admin/shipping/melhor-envio/callback"
                .into(),
        },
        "Ibaretama (dev@ibaretama.example)",
        ship_repo.clone(),
    )
    .unwrap();

    let status = adapter
        .exchange_authorization_code("auth-code-001", None, Some("req-oauth".into()), now)
        .await
        .unwrap();
    assert!(status.connected);

    let ship_svc = ShippingQuoteService::new(
        ship_repo,
        SharedShippingProvider::new(adapter),
        "30140071",
        "MG",
    );

    let quote = ship_svc
        .quote_cart_by_postal_code(&owner, "01153000", None, now)
        .await
        .unwrap();
    assert_eq!(quote.options.len(), 1);
    assert_eq!(quote.options[0].price, "27.90");

    // Verify refreshed token v2 was persisted in PostgreSQL
    let stored_access: String = sqlx::query_scalar(
        "SELECT access_token FROM shipping_provider_oauth_tokens WHERE provider_code = 'MELHOR_ENVIO'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored_access, "fresh-access-token-v2");
}

#[tokio::test]
#[ignore = "requires live MELHOR_ENVIO OAuth token in DB or MELHOR_ENVIO_API_TOKEN in environment"]
async fn live_melhor_envio_sandbox_calculate_smoke_test() {
    let _ = dotenvy::dotenv();
    let cfg = ibaretama::config::ShippingConfig::from_env().expect("valid shipping config");
    let me = cfg
        .melhor_envio
        .expect("MELHOR_ENVIO credentials must be set to run live sandbox smoke test");

    let provider = if let Some(static_token) = me.static_api_token {
        let adapter =
            MelhorEnvioShippingAdapter::new(me.base_url, static_token, me.user_agent).unwrap();
        SharedShippingProvider::new(adapter)
    } else {
        let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL required for OAuth mode");
        let pool = PgPool::connect(&db_url).await.expect("connect PostgreSQL");
        let repo = PgShippingRepository::new(pool);
        let adapter = MelhorEnvioShippingAdapter::with_oauth(
            me.base_url,
            MelhorEnvioOAuthCredentials {
                client_id: me.client_id.expect("MELHOR_ENVIO_CLIENT_ID"),
                client_secret: me.client_secret.expect("MELHOR_ENVIO_CLIENT_SECRET"),
                redirect_uri: me.redirect_uri.expect("MELHOR_ENVIO_REDIRECT_URI"),
            },
            me.user_agent,
            repo,
        )
        .unwrap();
        SharedShippingProvider::new(adapter)
    };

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
        .expect("live Melhor Envio sandbox calculate should succeed");

    assert!(
        !options.is_empty(),
        "expected at least one shipping option from Melhor Envio sandbox"
    );
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn nationwide_open_mode_quotes_brazil_without_eligibility_rules_and_omits_services(
    pool: PgPool,
) {
    let mock_server = MockServer::start().await;

    // Zero rows in shipping_eligibility_rules (default clean DB): must quote nationwide!
    let active_rules: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shipping_eligibility_rules")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(active_rules, 0);

    Mock::given(method("POST"))
        .and(path("/api/v2/me/shipment/calculate"))
        .and(body_partial_json(json!({
            "from": { "postal_code": "30140071" },
            "to": { "postal_code": "38950000" }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 1,
                "name": "PAC",
                "price": "22.50",
                "custom_price": "22.50",
                "delivery_time": 6,
                "company": { "id": 1, "name": "Correios" }
            },
            {
                "id": 2,
                "name": "SEDEX",
                "price": "34.90",
                "custom_price": "34.90",
                "delivery_time": 2,
                "company": { "id": 1, "name": "Correios" }
            },
            {
                "id": 31,
                "name": "Standard",
                "price": "19.90",
                "delivery_time": 12,
                "company": { "id": 9, "name": "J&T Express" }
            }
        ])))
        .mount(&mock_server)
        .await;

    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let staff = Uuid::new_v4();
    let (customer_id, address_id) = seed_customer_with_address(&pool, "38950000", "MG").await;
    let prod = seed_product_with_dims(
        &pool,
        "ME-OPEN-BR-1",
        "STANDARD",
        Decimal::new(3500, 2),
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

    let adapter = MelhorEnvioShippingAdapter::new(
        mock_server.uri(),
        "me-token-open-br",
        "Ibaretama (dev@ibaretama.example)",
    )
    .unwrap();
    let ship_svc = ShippingQuoteService::new(
        PgShippingRepository::new(pool),
        SharedShippingProvider::new(adapter),
        "30140071",
        "MG",
    );

    // 1. Quotes 38950-000 (Ibia - MG) even with empty shipping_eligibility_rules
    let quote = ship_svc
        .quote_cart_by_postal_code(&owner, "38950-000", None, now)
        .await
        .expect("nationwide open mode must quote valid Brazilian CEP without DB rules");

    assert_eq!(quote.options.len(), 3);
    assert_eq!(quote.options[0].service_code, "31");
    assert_eq!(quote.options[1].service_code, "1");
    assert_eq!(quote.options[2].service_code, "2");
    assert!(quote.options[0].bare_root_notice.contains("raiz nua"));

    // Verify outbound request omitted the optional `services` key so Melhor Envio quotes all active services
    let received = mock_server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let sent_body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    assert!(
        sent_body.get("services").is_none(),
        "expected `services` field to be omitted when no service allowlist is configured, got: {sent_body}"
    );

    // 2. Definitive checkout quote also succeeds without eligibility rows
    let cq = ship_svc
        .create_checkout_quote(customer_id, address_id, "2", Some(quote.id), now)
        .await
        .expect("checkout quote must succeed in nationwide open mode");
    assert_eq!(cq.shipping_amount, Decimal::new(3490, 2));

    // 3. With lightweight guardrails (block service 31 + max 5 transit days), only SEDEX (2 days) remains
    let guarded_svc =
        ship_svc.with_policy(ibaretama::shipping::domain::eligibility::ShippingPolicy {
            allowed_service_codes: vec![],
            blocked_service_codes: vec!["31".into()],
            max_transit_days: Some(5),
        });
    let guarded_quote = guarded_svc
        .quote_cart_by_postal_code(&owner, "38950-000", None, now)
        .await
        .expect("guarded nationwide quote must succeed");
    assert_eq!(guarded_quote.options.len(), 1);
    assert_eq!(guarded_quote.options[0].service_code, "2");
}
