use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Duration, Utc};
use ibaretama::{
    bootstrap::MIGRATOR,
    checkout::{
        adapters::outbound::{
            pg_cart_repository::PgCartRepository, pg_confirm_checkout::PgConfirmCheckoutRepository,
        },
        application::{
            CartService,
            confirm_checkout::{
                CheckoutPaymentSessionInfo, CheckoutPaymentStarter, ConfirmCheckoutCommand,
                ConfirmCheckoutResult, ConfirmCheckoutService, SharedCheckoutPaymentStarter,
            },
            ports::{AddCartItemCommand, CartOwner},
        },
        domain::CheckoutError,
    },
    inventory::{
        adapters::outbound::pg_repository::PgInventoryRepository, application::InventoryService,
    },
    shipping::{
        adapters::outbound::pg_shipping_repository::PgShippingRepository,
        application::{
            ShippingQuoteService,
            ports::{SharedShippingProvider, ShippingProvider, ShippingQuoteProviderRequest},
        },
        domain::{ShippingError, eligibility::RawShippingOption},
    },
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use tokio::sync::Barrier;
use uuid::Uuid;

struct StubShippingProvider;

impl ShippingProvider for StubShippingProvider {
    fn provider_code(&self) -> &'static str {
        "MELHOR_ENVIO"
    }

    async fn quote(
        &self,
        _req: &ShippingQuoteProviderRequest,
    ) -> Result<Vec<RawShippingOption>, ShippingError> {
        Ok(vec![RawShippingOption {
            service_code: "2".into(),
            service_name: "SEDEX".into(),
            carrier: "Correios".into(),
            price: Decimal::new(2490, 2),
            delivery_days: 3,
            provider_expires_at: None,
        }])
    }
}

#[derive(Clone)]
struct ControllablePaymentStarter {
    fail_provider: Arc<AtomicBool>,
}

impl CheckoutPaymentStarter for ControllablePaymentStarter {
    fn provider_mode(&self) -> &'static str {
        "orders"
    }

    async fn ensure_checkout_session(
        &self,
        order_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<CheckoutPaymentSessionInfo, CheckoutError> {
        if self.fail_provider.load(Ordering::SeqCst) {
            return Err(CheckoutError::Internal(
                "simulated Mercado Pago 504 timeout".into(),
            ));
        }
        Ok(CheckoutPaymentSessionInfo {
            intent_status: "READY".into(),
            provider_code: "MERCADO_PAGO".into(),
            provider_mode: "orders".into(),
            checkout_url: Some(format!(
                "https://sandbox.mercadopago.com.br/checkout/{order_id}"
            )),
            expires_at: Some(now + Duration::minutes(30)),
            retry_available: true,
            message: None,
        })
    }
}

async fn seed_customer_with_address(pool: &PgPool) -> (Uuid, Uuid) {
    let customer_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(customer_id)
        .execute(pool)
        .await
        .unwrap();

    let profile_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO customer_profiles (id, user_id, full_name, contact_email)
         VALUES ($1, $2, 'Cliente Concorrencia', $3)",
    )
    .bind(profile_id)
    .bind(customer_id)
    .bind(format!("{customer_id}@example.com"))
    .execute(pool)
    .await
    .unwrap();

    let address_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO addresses (
            id, customer_profile_id, recipient_name, postal_code, street, number,
            neighborhood, city, state, is_default
         ) VALUES (
            $1, $2, 'Cliente Concorrencia', '30140071', 'Rua das Plantas', '42',
            'Funcionarios', 'Belo Horizonte', 'MG', TRUE
         )",
    )
    .bind(address_id)
    .bind(profile_id)
    .execute(pool)
    .await
    .unwrap();

    (customer_id, address_id)
}

async fn seed_eligibility_mg(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name,
            allowed_origin_state, allowed_destination_states,
            bare_root_confirmed, max_transit_days, is_active, evidence_note
         ) VALUES (
            $1, 'MELHOR_ENVIO', '2', 'SEDEX',
            'MG', ARRAY['MG', 'SP'], TRUE, 5, TRUE, 'Teste Onda 4C'
         ) ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_active_product(pool: &PgPool, sku: &str, modality: &str, price: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, sku, slug, commercial_name, modality, status, has_ever_been_activated,
            price_regular, weight_grams, length_cm, width_cm, height_cm
         ) VALUES (
            $1, $2, $3, $4, $5::product_modality, 'ACTIVE'::product_status, TRUE,
            $6::numeric, 150, 10, 10, 8
         )",
    )
    .bind(id)
    .bind(sku)
    .bind(sku.to_ascii_lowercase())
    .bind(format!("Suculenta {sku}"))
    .bind(modality)
    .bind(price)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn concurrent_confirm_checkout_standalone_vs_kit_on_unique_has_single_winner_and_zero_partial_effect(
    pool: PgPool,
) {
    seed_eligibility_mg(&pool).await;
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let ship_svc = ShippingQuoteService::new(
        PgShippingRepository::new(pool.clone()),
        SharedShippingProvider::new(StubShippingProvider),
        "30140071",
        "MG",
    );
    let starter = ControllablePaymentStarter {
        fail_provider: Arc::new(AtomicBool::new(false)),
    };
    let confirm_svc = Arc::new(ConfirmCheckoutService::new(
        PgConfirmCheckoutRepository::new(pool.clone()),
        SharedCheckoutPaymentStarter::new(starter),
    ));

    let staff_id = Uuid::new_v4();
    let unique_id = seed_active_product(&pool, "CC-UNQ-1", "UNIQUE", "120.00").await;
    let std_id = seed_active_product(&pool, "CC-STD-1", "STANDARD", "30.00").await;
    let kit_id = seed_active_product(&pool, "CC-KIT-1", "KIT", "140.00").await;

    sqlx::query(
        "INSERT INTO kit_components (kit_id, component_id, quantity) VALUES ($1, $2, 1), ($1, $3, 1)",
    )
    .bind(kit_id)
    .bind(unique_id)
    .bind(std_id)
    .execute(&pool)
    .await
    .unwrap();

    inv_svc
        .register_initial_entry(unique_id, 1, staff_id, "Inicial unique", None)
        .await
        .unwrap();
    inv_svc
        .register_initial_entry(std_id, 5, staff_id, "Inicial standard", None)
        .await
        .unwrap();

    let (cust_a, addr_a) = seed_customer_with_address(&pool).await;
    let (cust_b, addr_b) = seed_customer_with_address(&pool).await;
    let now = Utc::now();

    // Customer A adds standalone UNIQUE; Customer B adds KIT containing the SAME UNIQUE
    cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::Customer(cust_a),
            product_id: unique_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();
    cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::Customer(cust_b),
            product_id: kit_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();

    let quote_a = ship_svc
        .create_checkout_quote(cust_a, addr_a, "2", None, now)
        .await
        .unwrap();
    let quote_b = ship_svc
        .create_checkout_quote(cust_b, addr_b, "2", None, now)
        .await
        .unwrap();

    let barrier = Arc::new(Barrier::new(2));

    let svc_a = Arc::clone(&confirm_svc);
    let bar_a = Arc::clone(&barrier);
    let qa_id = quote_a.id;
    let qa_hash = quote_a.quote_hash.clone();
    let task_a = tokio::spawn(async move {
        bar_a.wait().await;
        svc_a
            .confirm(ConfirmCheckoutCommand {
                customer_id: cust_a,
                checkout_quote_id: qa_id,
                quote_hash: qa_hash,
                terms_version: "2026-v1".into(),
                terms_accepted: true,
                bare_root_acknowledged: true,
                idempotency_key: "confirm-race-standalone-001".into(),
                request_id: Some("req-a".into()),
                now,
            })
            .await
    });

    let svc_b = Arc::clone(&confirm_svc);
    let bar_b = Arc::clone(&barrier);
    let qb_id = quote_b.id;
    let qb_hash = quote_b.quote_hash.clone();
    let task_b = tokio::spawn(async move {
        bar_b.wait().await;
        svc_b
            .confirm(ConfirmCheckoutCommand {
                customer_id: cust_b,
                checkout_quote_id: qb_id,
                quote_hash: qb_hash,
                terms_version: "2026-v1".into(),
                terms_accepted: true,
                bare_root_acknowledged: true,
                idempotency_key: "confirm-race-kit-001".into(),
                request_id: Some("req-b".into()),
                now,
            })
            .await
    });

    let (res_a, res_b) = tokio::join!(task_a, task_b);
    let res_a = res_a.unwrap();
    let res_b = res_b.unwrap();

    let (winner_cust, loser_cust) = match (res_a, res_b) {
        (Ok(ConfirmCheckoutResult::Confirmed { order, .. }), Err(CheckoutError::Conflict(_))) => {
            assert!(order.public_number.starts_with("IBA-"));
            (cust_a, cust_b)
        }
        (Err(CheckoutError::Conflict(_)), Ok(ConfirmCheckoutResult::Confirmed { order, .. })) => {
            assert!(order.public_number.starts_with("IBA-"));
            (cust_b, cust_a)
        }
        (other_a, other_b) => {
            panic!(
                "expected exactly one winner and one Conflict loser; got a={other_a:?}, b={other_b:?}"
            )
        }
    };

    // Exactly 1 order, 1 reservation, 1 payment_intent created!
    let orders_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orders")
        .fetch_one(&pool)
        .await
        .unwrap();
    let res_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_reservations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let intent_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payment_intents")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((orders_count, res_count, intent_count), (1, 1, 1));

    // Winner cart is CONVERTED; loser cart stayed ACTIVE untouched (DAT-02)!
    let winner_cart_status: String =
        sqlx::query_scalar("SELECT status::text FROM carts WHERE customer_id = $1")
            .bind(winner_cust)
            .fetch_one(&pool)
            .await
            .unwrap();
    let loser_cart_status: String =
        sqlx::query_scalar("SELECT status::text FROM carts WHERE customer_id = $1")
            .bind(loser_cust)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(winner_cart_status, "CONVERTED");
    assert_eq!(loser_cart_status, "ACTIVE");

    // UNIQUE stock reserved exactly 1, available 0
    let unq_bal = inv_svc
        .get_single_balance(unique_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (unq_bal.physical, unq_bal.reserved, unq_bal.available()),
        (1, 1, 0)
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn confirm_checkout_enforces_idempotency_expired_quote_price_change_and_post_commit_provider_failure(
    pool: PgPool,
) {
    seed_eligibility_mg(&pool).await;
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    let ship_svc = ShippingQuoteService::new(
        PgShippingRepository::new(pool.clone()),
        SharedShippingProvider::new(StubShippingProvider),
        "30140071",
        "MG",
    );
    let fail_provider = Arc::new(AtomicBool::new(true));
    let confirm_svc = ConfirmCheckoutService::new(
        PgConfirmCheckoutRepository::new(pool.clone()),
        SharedCheckoutPaymentStarter::new(ControllablePaymentStarter {
            fail_provider: Arc::clone(&fail_provider),
        }),
    );

    let staff_id = Uuid::new_v4();
    let prod_id = seed_active_product(&pool, "CC-IDEM-1", "STANDARD", "50.00").await;
    inv_svc
        .register_initial_entry(prod_id, 10, staff_id, "Inicial", None)
        .await
        .unwrap();

    let (cust_id, addr_id) = seed_customer_with_address(&pool).await;
    let now = Utc::now();

    cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::Customer(cust_id),
            product_id: prod_id,
            quantity: 2,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();

    let quote = ship_svc
        .create_checkout_quote(cust_id, addr_id, "2", None, now)
        .await
        .unwrap();

    sqlx::query("UPDATE addresses SET state = 'RJ', postal_code = '20040002' WHERE id = $1")
        .bind(addr_id)
        .execute(&pool)
        .await
        .unwrap();
    let changed_address = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: quote.id,
            quote_hash: quote.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "changed-address".into(),
            request_id: None,
            now,
        })
        .await;
    assert!(matches!(changed_address, Err(CheckoutError::Conflict(_))));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orders")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    sqlx::query("UPDATE addresses SET state = 'MG', postal_code = '30140071' WHERE id = $1")
        .bind(addr_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE products SET cost_price = 10 WHERE id = $1")
        .bind(prod_id)
        .execute(&pool)
        .await
        .unwrap();

    // 1. Expired quote must be rejected with Conflict!
    let expired_err = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: quote.id,
            quote_hash: quote.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-expired-test-1".into(),
            request_id: None,
            now: now + Duration::minutes(15),
        })
        .await;
    assert!(matches!(expired_err, Err(CheckoutError::Conflict(_))));

    // 2. Concurrent price change AFTER quote invalidates confirmation with Conflict!
    sqlx::query("UPDATE products SET price_regular = 65.00 WHERE id = $1")
        .bind(prod_id)
        .execute(&pool)
        .await
        .unwrap();
    let price_changed_err = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: quote.id,
            quote_hash: quote.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-price-changed-1".into(),
            request_id: None,
            now,
        })
        .await;
    assert!(matches!(price_changed_err, Err(CheckoutError::Conflict(_))));

    // Accept new price, re-quote, and confirm while payment provider times out!
    cart_svc
        .accept_divergences(&CartOwner::Customer(cust_id), None, now)
        .await
        .unwrap();
    let fresh_quote = ship_svc
        .create_checkout_quote(cust_id, addr_id, "2", None, now)
        .await
        .unwrap();

    // 3. Post-commit payment provider timeout preserves PENDING_PAYMENT order + StockReservation with retry_available = true!
    let confirmed = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: fresh_quote.id,
            quote_hash: fresh_quote.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-confirm-main-1".into(),
            request_id: Some("req-1".into()),
            now,
        })
        .await
        .unwrap();

    sqlx::query("UPDATE products SET cost_price = 15 WHERE id = $1")
        .bind(prod_id)
        .execute(&pool)
        .await
        .unwrap();
    let unit_cost: rust_decimal::Decimal =
        sqlx::query_scalar("SELECT unit_cost_snapshot FROM order_items WHERE product_id = $1")
            .bind(prod_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unit_cost, rust_decimal::Decimal::from(10));

    let first_order_id = match confirmed {
        ConfirmCheckoutResult::Confirmed {
            order,
            payment,
            replayed,
        } => {
            assert!(!replayed);
            assert_eq!(order.total_amount, "154.90"); // 2 * 65.00 + 24.90
            assert_eq!(payment.intent_status, "FAILED_INIT");
            assert!(payment.retry_available);
            assert!(payment.checkout_url.is_none());
            order.order_id
        }
        other => panic!("expected Confirmed, got {other:?}"),
    };

    let payments =
        ibaretama::payments::adapters::outbound::pg_payment_repository::PgPaymentRepository::new(
            pool.clone(),
        );
    let payment_context = payments
        .load_order_payment_context(first_order_id)
        .await
        .unwrap()
        .unwrap();
    let (first_claim, second_claim) = tokio::join!(
        payments.claim_initial_attempt(&payment_context, "claim-a", now),
        payments.claim_initial_attempt(&payment_context, "claim-b", now)
    );
    assert_ne!(first_claim.unwrap(), second_claim.unwrap());

    // 4. Double-click with SAME Idempotency-Key is strictly idempotent (and now provider is healthy!)
    fail_provider.store(false, Ordering::SeqCst);
    let replayed = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: fresh_quote.id,
            quote_hash: fresh_quote.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-confirm-main-1".into(),
            request_id: Some("req-2".into()),
            now,
        })
        .await
        .unwrap();
    match replayed {
        ConfirmCheckoutResult::Confirmed {
            order,
            payment,
            replayed,
        } => {
            assert!(replayed);
            assert_eq!(order.order_id, first_order_id);
            assert_eq!(payment.intent_status, "READY");
            assert!(payment.checkout_url.is_some());
        }
        other => panic!("expected replayed Confirmed, got {other:?}"),
    }

    // 5. Same Idempotency-Key with different payload (different terms_version) returns Conflict!
    let divergent = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: fresh_quote.id,
            quote_hash: fresh_quote.quote_hash.clone(),
            terms_version: "2026-v2-different".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-confirm-main-1".into(),
            request_id: None,
            now,
        })
        .await;
    assert!(matches!(divergent, Err(CheckoutError::Conflict(_))));

    // 6. Different Idempotency-Key while customer has open reservation redirects cleanly without duplicating!
    let existing = confirm_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: fresh_quote.id,
            quote_hash: fresh_quote.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-confirm-brand-new-2".into(),
            request_id: None,
            now,
        })
        .await
        .unwrap();
    match existing {
        ConfirmCheckoutResult::ExistingOpenReservation { order, .. } => {
            assert_eq!(order.order_id, first_order_id);
        }
        other => panic!("expected ExistingOpenReservation, got {other:?}"),
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn confirm_checkout_succeeds_in_nationwide_open_mode_and_respects_policy_guardrails(
    pool: PgPool,
) {
    // Deliberately keep shipping_eligibility_rules empty (nationwide open mode)
    let prod_id = seed_active_product(&pool, "OPEN-BR-CONF-1", "STANDARD", "40.00").await;
    let inv_svc = InventoryService::new(PgInventoryRepository::new(pool.clone()));
    inv_svc
        .register_initial_entry(prod_id, 5, Uuid::new_v4(), "Entrada inicial", None)
        .await
        .unwrap();

    let (cust_id, addr_id) = seed_customer_with_address(&pool).await;
    let now = Utc::now();
    let cart_svc = CartService::new(PgCartRepository::new(pool.clone()));
    cart_svc
        .add_item(AddCartItemCommand {
            owner: CartOwner::Customer(cust_id),
            product_id: prod_id,
            quantity: 1,
            origin_stand_id: None,
            expected_version: None,
            now,
        })
        .await
        .unwrap();

    let ship_svc = ShippingQuoteService::new(
        PgShippingRepository::new(pool.clone()),
        SharedShippingProvider::new(StubShippingProvider),
        "30140071",
        "MG",
    );
    let cq = ship_svc
        .create_checkout_quote(cust_id, addr_id, "2", None, now)
        .await
        .expect("checkout quote must succeed with empty shipping_eligibility_rules");

    // 1. Guardrail violation (max_transit_days = 2 vs quote delivery_days = 3) rejects confirmation
    let strict_repo = PgConfirmCheckoutRepository::new(pool.clone()).with_shipping_policy(
        ibaretama::shipping::domain::eligibility::ShippingPolicy {
            allowed_service_codes: vec![],
            blocked_service_codes: vec![],
            max_transit_days: Some(2),
        },
    );
    let strict_svc = ConfirmCheckoutService::new(
        strict_repo,
        SharedCheckoutPaymentStarter::new(ControllablePaymentStarter {
            fail_provider: Arc::new(AtomicBool::new(false)),
        }),
    );
    let blocked = strict_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: cq.id,
            quote_hash: cq.quote_hash.clone(),
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-open-br-blocked-1".into(),
            request_id: None,
            now,
        })
        .await;
    assert!(matches!(blocked, Err(CheckoutError::Conflict(_))));

    // 2. Default open policy confirms checkout without requiring rows in shipping_eligibility_rules
    let open_svc = ConfirmCheckoutService::new(
        PgConfirmCheckoutRepository::new(pool),
        SharedCheckoutPaymentStarter::new(ControllablePaymentStarter {
            fail_provider: Arc::new(AtomicBool::new(false)),
        }),
    );
    let confirmed = open_svc
        .confirm(ConfirmCheckoutCommand {
            customer_id: cust_id,
            checkout_quote_id: cq.id,
            quote_hash: cq.quote_hash,
            terms_version: "2026-v1".into(),
            terms_accepted: true,
            bare_root_acknowledged: true,
            idempotency_key: "idem-open-br-ok-1".into(),
            request_id: None,
            now,
        })
        .await
        .expect("confirm_checkout must succeed in nationwide open mode");
    assert!(matches!(
        confirmed,
        ConfirmCheckoutResult::Confirmed {
            replayed: false,
            ..
        }
    ));
}
