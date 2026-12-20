use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn identity_and_audit_migration_enforces_core_constraints(pool: PgPool) {
    let user_a = Uuid::new_v4();
    let user_b = Uuid::new_v4();
    let profile_a = Uuid::new_v4();

    // 1. Default role is CUSTOMER and fixed enum rejects arbitrary values
    sqlx::query("INSERT INTO users (id) VALUES ($1)")
        .bind(user_a)
        .execute(&pool)
        .await
        .expect("default user insert should succeed");

    let role: String = sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
        .bind(user_a)
        .fetch_one(&pool)
        .await
        .expect("role lookup should succeed");
    assert_eq!(role, "CUSTOMER");

    let invalid_role_err =
        sqlx::query("INSERT INTO users (id, role) VALUES ($1, 'SUPERADMIN'::user_role)")
            .bind(user_b)
            .execute(&pool)
            .await
            .expect_err("invalid enum role must be rejected by PostgreSQL");
    assert_eq!(
        invalid_role_err
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("22P02")
    );

    // 2. UNIQUE(issuer, subject) prevents duplicate external identity binding
    sqlx::query(
        "INSERT INTO user_identities (id, user_id, issuer, subject, email, email_verified)
         VALUES ($1, $2, 'https://accounts.google.com', 'sub-123', 'a@example.com', TRUE)",
    )
    .bind(Uuid::new_v4())
    .bind(user_a)
    .execute(&pool)
    .await
    .expect("first identity insert should succeed");

    let dup_identity_err = sqlx::query(
        "INSERT INTO user_identities (id, user_id, issuer, subject)
         VALUES ($1, $2, 'https://accounts.google.com', 'sub-123')",
    )
    .bind(Uuid::new_v4())
    .bind(user_a)
    .execute(&pool)
    .await
    .expect_err("duplicate (issuer, subject) must fail with 23505");
    assert_eq!(
        dup_identity_err
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23505")
    );

    // 3. Single default address per customer profile (partial unique index)
    sqlx::query(
        "INSERT INTO customer_profiles (id, user_id, full_name, contact_email)
         VALUES ($1, $2, 'Maria Silva', 'a@example.com')",
    )
    .bind(profile_a)
    .bind(user_a)
    .execute(&pool)
    .await
    .expect("customer profile insert should succeed");

    sqlx::query(
        "INSERT INTO addresses (id, customer_profile_id, recipient_name, postal_code, street, number, neighborhood, city, state, is_default)
         VALUES ($1, $2, 'Maria Silva', '30140071', 'Rua das Flores', '100', 'Centro', 'Belo Horizonte', 'MG', TRUE)",
    )
    .bind(Uuid::new_v4())
    .bind(profile_a)
    .execute(&pool)
    .await
    .expect("first default address should succeed");

    let dup_default_err = sqlx::query(
        "INSERT INTO addresses (id, customer_profile_id, recipient_name, postal_code, street, number, neighborhood, city, state, is_default)
         VALUES ($1, $2, 'Maria Silva', '30140072', 'Av Brasil', '200', 'Funcionarios', 'Belo Horizonte', 'MG', TRUE)",
    )
    .bind(Uuid::new_v4())
    .bind(profile_a)
    .execute(&pool)
    .await
    .expect_err("second default address for same profile must fail with 23505");
    assert_eq!(
        dup_default_err
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23505")
    );

    // 4. business_audit requires actor_id when actor_type = 'USER'
    let missing_actor_err = sqlx::query(
        "INSERT INTO business_audit (id, actor_type, actor_id, operation, resource_type, resource_id)
         VALUES ($1, 'USER', NULL, 'USER_ROLE_CHANGED', 'user', $2)",
    )
    .bind(Uuid::new_v4())
    .bind(user_a.to_string())
    .execute(&pool)
    .await
    .expect_err("USER audit row without actor_id must violate CHECK constraint");
    assert_eq!(
        missing_actor_err
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23514")
    );
}
