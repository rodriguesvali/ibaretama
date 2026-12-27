use chrono::{Duration, Utc};
use rust_decimal::Decimal;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn migration_0005_enforces_box_profiles_fail_closed_eligibility_and_quote_constraints(
    pool: PgPool,
) {
    // 1. Seeded conservative box profiles exist
    let box_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM box_profiles WHERE is_active = TRUE")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(box_count, 3);

    // 2. Fail-closed: zero eligibility rules active by default (LOG-01)
    let active_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM shipping_eligibility_rules WHERE is_active = TRUE",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_rules, 0);

    // Cannot activate a rule with bare_root_confirmed = FALSE!
    let unconfirmed_active = sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active
         ) VALUES ($1, 'MELHOR_ENVIO', '2', 'SEDEX', 'MG', ARRAY['MG','SP'], FALSE, 5, TRUE)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;
    assert!(unconfirmed_active.is_err());

    // Valid active rule with bare_root_confirmed = TRUE succeeds
    sqlx::query(
        "INSERT INTO shipping_eligibility_rules (
            id, provider_code, service_code, service_name, allowed_origin_state,
            allowed_destination_states, bare_root_confirmed, max_transit_days, is_active, evidence_note
         ) VALUES ($1, 'MELHOR_ENVIO', '2', 'SEDEX', 'MG', ARRAY['MG','SP'], TRUE, 5, TRUE, 'Sandbox test')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    // 3. Invalid box dimensions (outer < inner) rejected
    let invalid_box = sqlx::query(
        "INSERT INTO box_profiles (
            id, code, name, rule_version,
            inner_length_cm, inner_width_cm, inner_height_cm,
            outer_length_cm, outer_width_cm, outer_height_cm,
            tare_grams, max_gross_weight_grams
         ) VALUES ($1, 'BAD-BOX', 'Bad', 1, 20, 20, 20, 15, 20, 20, 100, 1000)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;
    assert!(invalid_box.is_err());

    // 4. Shipping quote rejects invalid postal code format
    let box_id: Uuid = sqlx::query_scalar("SELECT id FROM box_profiles WHERE code = 'BOX-P-V1'")
        .fetch_one(&pool)
        .await
        .unwrap();

    let bad_cep = sqlx::query(
        "INSERT INTO shipping_quotes (
            id, origin_postal_code, destination_postal_code, box_profile_id,
            packaging_rule_version, package_snapshot, options, provider_code, expires_at
         ) VALUES ($1, '30140071', 'ABC', $2, 1, $3, $4, 'MELHOR_ENVIO', $5)",
    )
    .bind(Uuid::new_v4())
    .bind(box_id)
    .bind(json!({}))
    .bind(json!([]))
    .bind(Utc::now() + Duration::minutes(10))
    .execute(&pool)
    .await;
    assert!(bad_cep.is_err());

    // 5. Checkout quote enforces total_amount = items_subtotal + shipping_amount
    let user_id = Uuid::new_v4();
    let profile_id = Uuid::new_v4();
    let address_id = Uuid::new_v4();
    let cart_id = Uuid::new_v4();
    let sq_id = Uuid::new_v4();

    sqlx::query("INSERT INTO users (id, role, is_active) VALUES ($1, 'CUSTOMER'::user_role, TRUE)")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_profiles (id, user_id, full_name) VALUES ($1, $2, 'Cliente')",
    )
    .bind(profile_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO addresses (id, customer_profile_id, recipient_name, postal_code, street, number, neighborhood, city, state)
         VALUES ($1, $2, 'Cliente', '30140071', 'Av Brasil', '100', 'Centro', 'Belo Horizonte', 'MG')",
    )
    .bind(address_id)
    .bind(profile_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO carts (id, customer_id, status, expires_at)
         VALUES ($1, $2, 'ACTIVE'::cart_status, $3)",
    )
    .bind(cart_id)
    .bind(user_id)
    .bind(Utc::now() + Duration::days(30))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO shipping_quotes (
            id, cart_id, customer_id, origin_postal_code, destination_postal_code,
            destination_state, box_profile_id, packaging_rule_version,
            package_snapshot, options, provider_code, expires_at
         ) VALUES ($1, $2, $3, '30140071', '30140071', 'MG', $4, 1, $5, $6, 'MELHOR_ENVIO', $7)",
    )
    .bind(sq_id)
    .bind(cart_id)
    .bind(user_id)
    .bind(box_id)
    .bind(json!({"gross_weight_grams": 450}))
    .bind(json!([]))
    .bind(Utc::now() + Duration::minutes(10))
    .execute(&pool)
    .await
    .unwrap();

    let bad_total = sqlx::query(
        "INSERT INTO checkout_quotes (
            id, cart_id, cart_version, customer_id, address_id, shipping_quote_id,
            selected_service_code, selected_service_name, selected_carrier, estimated_delivery_days,
            items_subtotal, shipping_amount, total_amount, quote_hash, commercial_snapshot, expires_at
         ) VALUES ($1, $2, 1, $3, $4, $5, '2', 'SEDEX', 'Correios', 2, $6, $7, $8, $9, $10, $11)",
    )
    .bind(Uuid::new_v4())
    .bind(cart_id)
    .bind(user_id)
    .bind(address_id)
    .bind(sq_id)
    .bind(Decimal::new(10000, 2))
    .bind(Decimal::new(2500, 2))
    .bind(Decimal::new(12000, 2)) // wrong total! 100 + 25 != 120
    .bind("a".repeat(64))
    .bind(json!({}))
    .bind(Utc::now() + Duration::minutes(10))
    .execute(&pool)
    .await;
    assert!(bad_total.is_err());
}
