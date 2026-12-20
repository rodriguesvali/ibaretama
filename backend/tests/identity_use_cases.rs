use ibaretama::identity::{
    adapters::outbound::pg_repository::PgIdentityRepository,
    application::{IdentityService, ports::IdentityTokenVerifier},
    domain::{AddressInput, ExternalIdentity, IdentityError, Role, VerifiedGoogleClaims},
};
use sqlx::PgPool;

#[derive(Clone)]
struct StubTokenVerifier {
    claims: VerifiedGoogleClaims,
}

impl IdentityTokenVerifier for StubTokenVerifier {
    async fn verify_id_token(
        &self,
        _raw_token: &str,
        _expected_nonce: Option<&str>,
    ) -> Result<VerifiedGoogleClaims, IdentityError> {
        Ok(self.claims.clone())
    }
}

fn claims_for(subject: &str, email: &str, name: &str) -> VerifiedGoogleClaims {
    VerifiedGoogleClaims {
        identity: ExternalIdentity::new("https://accounts.google.com", subject)
            .expect("valid external identity"),
        email: Some(email.to_string()),
        email_verified: true,
        full_name: name.to_string(),
    }
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn first_login_auto_registers_customer_and_never_links_by_email_coincidence(pool: PgPool) {
    let repo = PgIdentityRepository::new(pool);

    let service_a = IdentityService::new(
        repo.clone(),
        StubTokenVerifier {
            claims: claims_for("google-sub-1", "shared@example.com", "Ana Silva"),
        },
    );

    let first = service_a
        .authenticate_google("token-1", None)
        .await
        .expect("first login should auto-register");
    assert!(first.is_new_user);
    assert_eq!(first.user.role, Role::Customer);
    assert_eq!(first.profile.full_name, "Ana Silva");

    // Second login with same (issuer, subject) reuses the exact same user
    let second = service_a
        .authenticate_google("token-2", None)
        .await
        .expect("repeat login should reuse user");
    assert!(!second.is_new_user);
    assert_eq!(second.user.id, first.user.id);

    // Different subject with the SAME email must NOT merge accounts (ADR-026)
    let service_b = IdentityService::new(
        repo,
        StubTokenVerifier {
            claims: claims_for("google-sub-2", "shared@example.com", "Outro Usuario"),
        },
    );
    let other = service_b
        .authenticate_google("token-3", None)
        .await
        .expect("distinct subject must create distinct user");
    assert!(other.is_new_user);
    assert_ne!(other.user.id, first.user.id);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn role_update_enforces_admin_increments_session_version_and_records_audit(pool: PgPool) {
    let repo = PgIdentityRepository::new(pool.clone());

    let admin_service = IdentityService::new(
        repo.clone(),
        StubTokenVerifier {
            claims: claims_for("admin-sub", "admin@example.com", "Admin"),
        },
    );
    let admin = admin_service
        .authenticate_google("tok", None)
        .await
        .expect("admin user created");

    // Promote initial admin directly in test setup
    sqlx::query("UPDATE users SET role = 'ADMIN'::user_role WHERE id = $1")
        .bind(admin.user.id.into_inner())
        .execute(&pool)
        .await
        .expect("promote admin");

    let target_service = IdentityService::new(
        repo,
        StubTokenVerifier {
            claims: claims_for("manager-sub", "mgr@example.com", "Gestora"),
        },
    );
    let target = target_service
        .authenticate_google("tok", None)
        .await
        .expect("target user created");

    // Non-admin must be denied
    let denied = admin_service
        .update_user_role(
            target.user.id,
            Role::Manager,
            target.user.id,
            Role::Admin,
            None,
        )
        .await;
    assert!(matches!(denied, Err(IdentityError::Forbidden(_))));

    // Sole active ADMIN cannot demote themselves
    let demote_sole_admin = admin_service
        .update_user_role(
            admin.user.id,
            Role::Admin,
            admin.user.id,
            Role::Customer,
            None,
        )
        .await;
    assert!(matches!(demote_sole_admin, Err(IdentityError::Conflict(_))));

    // ADMIN promotes target to MANAGER: session_version increments and business_audit records it
    let updated = admin_service
        .update_user_role(
            admin.user.id,
            Role::Admin,
            target.user.id,
            Role::Manager,
            Some("req-role-1".to_string()),
        )
        .await
        .expect("admin role update should succeed");

    assert_eq!(updated.role, Role::Manager);
    assert_eq!(updated.session_version, target.user.session_version + 1);

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM business_audit
         WHERE operation = 'USER_ROLE_CHANGED' AND resource_id = $1 AND request_id = 'req-role-1'",
    )
    .bind(target.user.id.into_inner().to_string())
    .fetch_one(&pool)
    .await
    .expect("audit count query should succeed");
    assert_eq!(audit_count, 1);
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn addresses_enforce_ownership_and_single_default_per_customer(pool: PgPool) {
    let repo = PgIdentityRepository::new(pool);

    let svc_a = IdentityService::new(
        repo.clone(),
        StubTokenVerifier {
            claims: claims_for("cust-a", "a@example.com", "Cliente A"),
        },
    );
    let svc_b = IdentityService::new(
        repo,
        StubTokenVerifier {
            claims: claims_for("cust-b", "b@example.com", "Cliente B"),
        },
    );

    let a = svc_a.authenticate_google("t", None).await.expect("cust A");
    let b = svc_b.authenticate_google("t", None).await.expect("cust B");

    let addr_1 = svc_a
        .create_address(
            a.user.id,
            &AddressInput::new(
                "Cliente A",
                "30140-071",
                "Rua A",
                "10",
                None,
                "Centro",
                "Belo Horizonte",
                "MG",
                true,
            )
            .expect("valid input"),
        )
        .await
        .expect("first default address");
    assert!(addr_1.is_default);

    // Creating a second default switches default cleanly to addr_2
    let addr_2 = svc_a
        .create_address(
            a.user.id,
            &AddressInput::new(
                "Cliente A",
                "30140-072",
                "Rua B",
                "20",
                Some("Apto 2".into()),
                "Centro",
                "Belo Horizonte",
                "MG",
                true,
            )
            .expect("valid input"),
        )
        .await
        .expect("second default address");
    assert!(addr_2.is_default);

    let list_a = svc_a.list_addresses(a.user.id).await.expect("list A");
    assert_eq!(list_a.len(), 2);
    assert_eq!(list_a.iter().filter(|x| x.is_default).count(), 1);
    assert_eq!(list_a[0].id, addr_2.id);

    // Customer B cannot update or delete Customer A's address
    let update_other = svc_b
        .update_address(
            b.user.id,
            addr_1.id,
            &AddressInput::new(
                "Invasor", "30140071", "Rua X", "1", None, "Centro", "BH", "MG", false,
            )
            .expect("valid input"),
        )
        .await;
    assert!(matches!(update_other, Err(IdentityError::NotFound(_))));

    let delete_other = svc_b.delete_address(b.user.id, addr_1.id).await;
    assert!(matches!(delete_other, Err(IdentityError::NotFound(_))));
}
