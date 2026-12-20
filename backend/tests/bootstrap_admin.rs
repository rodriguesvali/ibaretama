use ibaretama::identity::{
    adapters::outbound::{google_oidc::GOOGLE_ISSUER_URL, pg_repository::PgIdentityRepository},
    application::ports::IdentityRepository,
    domain::{ExternalIdentity, IdentityError, Role, VerifiedGoogleClaims},
};
use sqlx::PgPool;

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn bootstraps_first_admin_once_and_rejects_second_attempt(pool: PgPool) {
    let repo = PgIdentityRepository::new(pool.clone());
    let admin_identity = ExternalIdentity::new(GOOGLE_ISSUER_URL, "admin-google-sub-1").unwrap();

    let created = repo
        .bootstrap_first_admin(&admin_identity, "Cida do Vale", Some("cida@example.com"))
        .await
        .expect("first admin bootstrap should succeed");

    assert_eq!(created.role, Role::Admin);
    assert!(created.is_active);

    let audit_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM business_audit
         WHERE actor_type = 'SYSTEM'
           AND operation = 'BOOTSTRAP_FIRST_ADMIN'
           AND resource_id = $1",
    )
    .bind(created.id.into_inner().to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_rows, 1);

    // Second invocation must fail with Conflict even for another identity
    let second_identity = ExternalIdentity::new(GOOGLE_ISSUER_URL, "attacker-sub-2").unwrap();
    let err = repo
        .bootstrap_first_admin(&second_identity, "Second Admin", None)
        .await
        .expect_err("second bootstrap must be refused");
    assert!(matches!(err, IdentityError::Conflict(_)));
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn bootstrap_promotes_existing_customer_and_increments_session_version(pool: PgPool) {
    let repo = PgIdentityRepository::new(pool);
    let identity = ExternalIdentity::new(GOOGLE_ISSUER_URL, "existing-cust-sub").unwrap();

    let (customer, _, _) = repo
        .find_or_register_by_external_identity(&VerifiedGoogleClaims {
            identity: identity.clone(),
            email: Some("owner@example.com".into()),
            email_verified: true,
            full_name: "Owner".into(),
        })
        .await
        .expect("register customer");
    assert_eq!(customer.role, Role::Customer);

    let promoted = repo
        .bootstrap_first_admin(&identity, "Owner", Some("owner@example.com"))
        .await
        .expect("bootstrap promotion should succeed");

    assert_eq!(promoted.id, customer.id);
    assert_eq!(promoted.role, Role::Admin);
    assert_eq!(promoted.session_version, customer.session_version + 1);
}
