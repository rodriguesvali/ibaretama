use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::identity::application::ports::{IdentityRepository, ListUsersFilter, UserRoleFilter};
use crate::identity::domain::{
    Address, AddressId, AddressInput, CustomerProfile, IdentityError, PostalCode, ProfileId, Role,
    StateCode, User, UserId, UserSummary, VerifiedGoogleClaims,
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct PgIdentityRepository {
    pool: PgPool,
}

impl PgIdentityRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// One-shot bootstrap of the first active ADMIN outside the public HTTP flow (LOG-07 / ADR-006).
    pub async fn bootstrap_first_admin(
        &self,
        identity: &crate::identity::domain::ExternalIdentity,
        full_name: &str,
        email: Option<&str>,
    ) -> Result<User, IdentityError> {
        let trimmed_name = full_name.trim();
        if trimmed_name.is_empty() {
            return Err(IdentityError::InvalidInput(
                "full_name cannot be empty".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;

        // Serialize concurrent bootstrap invocations across the database.
        sqlx::query("SELECT pg_advisory_xact_lock(719283746501)")
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        let existing_admins: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users WHERE role = 'ADMIN'::user_role AND is_active = TRUE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        if existing_admins > 0 {
            return Err(IdentityError::Conflict(
                "an active ADMIN already exists; bootstrap is one-shot".into(),
            ));
        }

        let existing_user_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT user_id
             FROM user_identities
             WHERE issuer = $1 AND subject = $2
             FOR UPDATE",
        )
        .bind(identity.issuer())
        .bind(identity.subject())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        let admin_user = if let Some(uid) = existing_user_id {
            let row = sqlx::query(
                "UPDATE users
                 SET role = 'ADMIN'::user_role,
                     is_active = TRUE,
                     session_version = session_version + 1,
                     updated_at = NOW()
                 WHERE id = $1
                 RETURNING id, role::text AS role, is_active, session_version, created_at, updated_at",
            )
            .bind(uid)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;

            map_user_row(row)?
        } else {
            let user_id = UserId::new();
            let row = sqlx::query(
                "INSERT INTO users (id, role)
                 VALUES ($1, 'ADMIN'::user_role)
                 RETURNING id, role::text AS role, is_active, session_version, created_at, updated_at",
            )
            .bind(user_id.into_inner())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;

            sqlx::query(
                "INSERT INTO user_identities (id, user_id, issuer, subject, email, email_verified)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(Uuid::new_v4())
            .bind(user_id.into_inner())
            .bind(identity.issuer())
            .bind(identity.subject())
            .bind(email)
            .bind(email.is_some())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            sqlx::query(
                "INSERT INTO customer_profiles (id, user_id, full_name, contact_email)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(ProfileId::new().into_inner())
            .bind(user_id.into_inner())
            .bind(trimmed_name)
            .bind(email)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            map_user_row(row)?
        };

        let audit_entry = AuditEntry::new(
            AuditActor::System,
            "BOOTSTRAP_FIRST_ADMIN",
            "user",
            admin_user.id.into_inner().to_string(),
        )
        .map_err(|e| IdentityError::Internal(e.to_string()))?
        .with_metadata(json!({
            "issuer": identity.issuer(),
            "role": "ADMIN",
            "session_version": admin_user.session_version,
        }))
        .map_err(|e| IdentityError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| IdentityError::Internal(e.to_string()))?;

        tx.commit().await.map_err(db_err)?;
        Ok(admin_user)
    }

    async fn find_profile_id_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        user_id: UserId,
    ) -> Result<ProfileId, IdentityError> {
        let profile_id: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM customer_profiles WHERE user_id = $1")
                .bind(user_id.into_inner())
                .fetch_optional(&mut **tx)
                .await
                .map_err(db_err)?;

        profile_id
            .map(ProfileId)
            .ok_or_else(|| IdentityError::NotFound("customer profile not found".into()))
    }
}

impl IdentityRepository for PgIdentityRepository {
    async fn find_or_register_by_external_identity(
        &self,
        claims: &VerifiedGoogleClaims,
    ) -> Result<(User, CustomerProfile, bool), IdentityError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        // Lookup strictly by (issuer, subject) — never link accounts by email coincidence (ADR-026).
        let existing_user_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT user_id
             FROM user_identities
             WHERE issuer = $1 AND subject = $2
             FOR UPDATE",
        )
        .bind(claims.identity.issuer())
        .bind(claims.identity.subject())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        let (user_id, is_new_user) = if let Some(uid) = existing_user_id {
            sqlx::query(
                "UPDATE user_identities
                 SET email = $1, email_verified = $2, updated_at = NOW()
                 WHERE issuer = $3 AND subject = $4",
            )
            .bind(&claims.email)
            .bind(claims.email_verified)
            .bind(claims.identity.issuer())
            .bind(claims.identity.subject())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            (UserId(uid), false)
        } else {
            let new_user_id = UserId::new();
            let new_identity_id = Uuid::new_v4();
            let new_profile_id = ProfileId::new();

            // Auto-registered users always start exclusively as CUSTOMER (ADR-006 / ADR-026).
            sqlx::query("INSERT INTO users (id, role) VALUES ($1, 'CUSTOMER'::user_role)")
                .bind(new_user_id.into_inner())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;

            sqlx::query(
                "INSERT INTO user_identities (id, user_id, issuer, subject, email, email_verified)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(new_identity_id)
            .bind(new_user_id.into_inner())
            .bind(claims.identity.issuer())
            .bind(claims.identity.subject())
            .bind(&claims.email)
            .bind(claims.email_verified)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            let display_name = if claims.full_name.trim().is_empty() {
                "Cliente Ibaretama".to_string()
            } else {
                claims.full_name.trim().to_string()
            };

            let verified_email = claims
                .email
                .as_ref()
                .filter(|_| claims.email_verified)
                .cloned();

            sqlx::query(
                "INSERT INTO customer_profiles (id, user_id, full_name, contact_email)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(new_profile_id.into_inner())
            .bind(new_user_id.into_inner())
            .bind(display_name)
            .bind(verified_email)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

            (new_user_id, true)
        };

        let (user, profile) = fetch_user_and_profile_in_tx(&mut tx, user_id).await?;
        tx.commit().await.map_err(db_err)?;

        Ok((user, profile, is_new_user))
    }

    async fn find_user_by_id(&self, user_id: UserId) -> Result<Option<User>, IdentityError> {
        let row = sqlx::query(
            "SELECT id, role::text AS role, is_active, session_version, created_at, updated_at
             FROM users
             WHERE id = $1",
        )
        .bind(user_id.into_inner())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;

        row.map(map_user_row).transpose()
    }

    async fn find_me(
        &self,
        user_id: UserId,
    ) -> Result<Option<(User, CustomerProfile)>, IdentityError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let result = match fetch_user_and_profile_in_tx(&mut tx, user_id).await {
            Ok(pair) => Ok(Some(pair)),
            Err(IdentityError::NotFound(_)) => Ok(None),
            Err(err) => Err(err),
        };
        tx.commit().await.map_err(db_err)?;
        result
    }

    async fn list_users(
        &self,
        filter: &ListUsersFilter,
    ) -> Result<Vec<UserSummary>, IdentityError> {
        let role_filter = filter.role.map(|r| match r {
            UserRoleFilter::Staff => "STAFF",
            UserRoleFilter::Admin => "ADMIN",
            UserRoleFilter::Manager => "MANAGER",
            UserRoleFilter::Customer => "CUSTOMER",
        });
        let search_pattern = filter.query.as_deref().map(|q| format!("%{q}%"));

        let rows = sqlx::query(
            "SELECT u.id, u.role::text AS role, u.is_active, u.created_at,
                    p.full_name, p.contact_email
             FROM users u
             INNER JOIN customer_profiles p ON p.user_id = u.id
             WHERE (
                 $1::text IS NULL
                 OR ($1 = 'STAFF' AND u.role IN ('ADMIN'::user_role, 'MANAGER'::user_role))
                 OR ($1 <> 'STAFF' AND u.role::text = $1)
             )
               AND (
                 $2::text IS NULL
                 OR p.full_name ILIKE $2
                 OR COALESCE(p.contact_email, '') ILIKE $2
             )
             ORDER BY
                 CASE u.role
                     WHEN 'ADMIN'::user_role THEN 0
                     WHEN 'MANAGER'::user_role THEN 1
                     ELSE 2
                 END ASC,
                 u.created_at DESC,
                 u.id ASC
             LIMIT $3 OFFSET $4",
        )
        .bind(role_filter)
        .bind(search_pattern)
        .bind(filter.limit)
        .bind(filter.offset)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        rows.into_iter()
            .map(|row| {
                let role_raw: String = row.try_get("role").map_err(db_err)?;
                Ok(UserSummary {
                    id: UserId(row.try_get("id").map_err(db_err)?),
                    role: Role::parse(&role_raw)?,
                    is_active: row.try_get("is_active").map_err(db_err)?,
                    full_name: row.try_get("full_name").map_err(db_err)?,
                    contact_email: row.try_get("contact_email").map_err(db_err)?,
                    created_at: row.try_get("created_at").map_err(db_err)?,
                })
            })
            .collect()
    }

    async fn update_user_role(
        &self,
        actor_id: UserId,
        target_id: UserId,
        new_role: Role,
        request_id: Option<String>,
    ) -> Result<User, IdentityError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let current_row = sqlx::query(
            "SELECT id, role::text AS role, is_active, session_version, created_at, updated_at
             FROM users
             WHERE id = $1
             FOR UPDATE",
        )
        .bind(target_id.into_inner())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| IdentityError::NotFound("user not found".into()))?;

        let current_user = map_user_row(current_row)?;
        if current_user.role == new_role {
            tx.commit().await.map_err(db_err)?;
            return Ok(current_user);
        }

        // Prevent write-skew when two active ADMINs are demoted concurrently (same advisory lock as bootstrap_first_admin).
        if current_user.role == Role::Admin && new_role != Role::Admin {
            sqlx::query("SELECT pg_advisory_xact_lock(719283746501)")
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;

            let other_active_admins: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)
                 FROM users
                 WHERE role = 'ADMIN'::user_role
                   AND is_active = TRUE
                   AND id <> $1",
            )
            .bind(target_id.into_inner())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;

            if other_active_admins == 0 {
                return Err(IdentityError::Conflict(
                    "cannot demote the last active ADMIN".into(),
                ));
            }
        }

        let updated_row = sqlx::query(
            "UPDATE users
             SET role = $1::user_role,
                 session_version = session_version + 1,
                 updated_at = NOW()
             WHERE id = $2
             RETURNING id, role::text AS role, is_active, session_version, created_at, updated_at",
        )
        .bind(new_role.as_str())
        .bind(target_id.into_inner())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let updated_user = map_user_row(updated_row)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id.into_inner()),
            "USER_ROLE_CHANGED",
            "user",
            target_id.into_inner().to_string(),
        )
        .map_err(|e| IdentityError::Internal(e.to_string()))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "previous_role": current_user.role.as_str(),
            "new_role": new_role.as_str(),
            "new_session_version": updated_user.session_version,
        }))
        .map_err(|e| IdentityError::Internal(e.to_string()))?;

        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| IdentityError::Internal(e.to_string()))?;

        tx.commit().await.map_err(db_err)?;
        Ok(updated_user)
    }

    async fn list_addresses(&self, user_id: UserId) -> Result<Vec<Address>, IdentityError> {
        let rows = sqlx::query(
            "SELECT a.id, a.customer_profile_id, a.recipient_name, a.postal_code,
                    a.street, a.number, a.complement, a.neighborhood, a.city,
                    a.state, a.is_default
             FROM addresses a
             INNER JOIN customer_profiles p ON p.id = a.customer_profile_id
             WHERE p.user_id = $1
             ORDER BY a.is_default DESC, a.created_at ASC, a.id ASC",
        )
        .bind(user_id.into_inner())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        rows.into_iter().map(map_address_row).collect()
    }

    async fn create_address(
        &self,
        user_id: UserId,
        input: &AddressInput,
    ) -> Result<Address, IdentityError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let profile_id = Self::find_profile_id_in_tx(&mut tx, user_id).await?;

        if input.is_default {
            sqlx::query(
                "UPDATE addresses
                 SET is_default = FALSE, updated_at = NOW()
                 WHERE customer_profile_id = $1 AND is_default = TRUE",
            )
            .bind(profile_id.into_inner())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        let address_id = AddressId::new();
        let row = sqlx::query(
            "INSERT INTO addresses (
                id, customer_profile_id, recipient_name, postal_code, street, number,
                complement, neighborhood, city, state, is_default
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             RETURNING id, customer_profile_id, recipient_name, postal_code,
                       street, number, complement, neighborhood, city, state, is_default",
        )
        .bind(address_id.into_inner())
        .bind(profile_id.into_inner())
        .bind(&input.recipient_name)
        .bind(input.postal_code.as_str())
        .bind(&input.street)
        .bind(&input.number)
        .bind(&input.complement)
        .bind(&input.neighborhood)
        .bind(&input.city)
        .bind(input.state.as_str())
        .bind(input.is_default)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let address = map_address_row(row)?;
        tx.commit().await.map_err(db_err)?;
        Ok(address)
    }

    async fn update_address(
        &self,
        user_id: UserId,
        address_id: AddressId,
        input: &AddressInput,
    ) -> Result<Address, IdentityError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let profile_id = Self::find_profile_id_in_tx(&mut tx, user_id).await?;

        let owns_address: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM addresses WHERE id = $1 AND customer_profile_id = $2 FOR UPDATE",
        )
        .bind(address_id.into_inner())
        .bind(profile_id.into_inner())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;

        if owns_address.is_none() {
            return Err(IdentityError::NotFound("address not found".into()));
        }

        if input.is_default {
            sqlx::query(
                "UPDATE addresses
                 SET is_default = FALSE, updated_at = NOW()
                 WHERE customer_profile_id = $1 AND is_default = TRUE AND id <> $2",
            )
            .bind(profile_id.into_inner())
            .bind(address_id.into_inner())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }

        let row = sqlx::query(
            "UPDATE addresses
             SET recipient_name = $1,
                 postal_code = $2,
                 street = $3,
                 number = $4,
                 complement = $5,
                 neighborhood = $6,
                 city = $7,
                 state = $8,
                 is_default = $9,
                 updated_at = NOW()
             WHERE id = $10 AND customer_profile_id = $11
             RETURNING id, customer_profile_id, recipient_name, postal_code,
                       street, number, complement, neighborhood, city, state, is_default",
        )
        .bind(&input.recipient_name)
        .bind(input.postal_code.as_str())
        .bind(&input.street)
        .bind(&input.number)
        .bind(&input.complement)
        .bind(&input.neighborhood)
        .bind(&input.city)
        .bind(input.state.as_str())
        .bind(input.is_default)
        .bind(address_id.into_inner())
        .bind(profile_id.into_inner())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let address = map_address_row(row)?;
        tx.commit().await.map_err(db_err)?;
        Ok(address)
    }

    async fn delete_address(
        &self,
        user_id: UserId,
        address_id: AddressId,
    ) -> Result<(), IdentityError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let profile_id = Self::find_profile_id_in_tx(&mut tx, user_id).await?;

        let result =
            sqlx::query("DELETE FROM addresses WHERE id = $1 AND customer_profile_id = $2")
                .bind(address_id.into_inner())
                .bind(profile_id.into_inner())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;

        if result.rows_affected() == 0 {
            return Err(IdentityError::NotFound("address not found".into()));
        }

        tx.commit().await.map_err(db_err)?;
        Ok(())
    }
}

async fn fetch_user_and_profile_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<(User, CustomerProfile), IdentityError> {
    let row = sqlx::query(
        "SELECT u.id AS user_id, u.role::text AS role, u.is_active, u.session_version,
                u.created_at, u.updated_at,
                p.id AS profile_id, p.full_name, p.contact_email, p.phone, p.tax_id
         FROM users u
         INNER JOIN customer_profiles p ON p.user_id = u.id
         WHERE u.id = $1",
    )
    .bind(user_id.into_inner())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?
    .ok_or_else(|| IdentityError::NotFound("user profile not found".into()))?;

    let role_raw: String = row.try_get("role").map_err(db_err)?;
    let user = User {
        id: UserId(row.try_get("user_id").map_err(db_err)?),
        role: Role::parse(&role_raw)?,
        is_active: row.try_get("is_active").map_err(db_err)?,
        session_version: row.try_get("session_version").map_err(db_err)?,
        created_at: row
            .try_get::<DateTime<Utc>, _>("created_at")
            .map_err(db_err)?,
        updated_at: row
            .try_get::<DateTime<Utc>, _>("updated_at")
            .map_err(db_err)?,
    };

    let profile = CustomerProfile {
        id: ProfileId(row.try_get("profile_id").map_err(db_err)?),
        user_id: user.id,
        full_name: row.try_get("full_name").map_err(db_err)?,
        contact_email: row.try_get("contact_email").map_err(db_err)?,
        phone: row.try_get("phone").map_err(db_err)?,
        tax_id: row.try_get("tax_id").map_err(db_err)?,
    };

    Ok((user, profile))
}

fn map_user_row(row: sqlx::postgres::PgRow) -> Result<User, IdentityError> {
    let role_raw: String = row.try_get("role").map_err(db_err)?;
    Ok(User {
        id: UserId(row.try_get("id").map_err(db_err)?),
        role: Role::parse(&role_raw)?,
        is_active: row.try_get("is_active").map_err(db_err)?,
        session_version: row.try_get("session_version").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
        updated_at: row.try_get("updated_at").map_err(db_err)?,
    })
}

fn map_address_row(row: sqlx::postgres::PgRow) -> Result<Address, IdentityError> {
    let postal_raw: String = row.try_get("postal_code").map_err(db_err)?;
    let state_raw: String = row.try_get("state").map_err(db_err)?;

    Ok(Address {
        id: AddressId(row.try_get("id").map_err(db_err)?),
        customer_profile_id: ProfileId(row.try_get("customer_profile_id").map_err(db_err)?),
        recipient_name: row.try_get("recipient_name").map_err(db_err)?,
        postal_code: PostalCode::parse(&postal_raw)?,
        street: row.try_get("street").map_err(db_err)?,
        number: row.try_get("number").map_err(db_err)?,
        complement: row.try_get("complement").map_err(db_err)?,
        neighborhood: row.try_get("neighborhood").map_err(db_err)?,
        city: row.try_get("city").map_err(db_err)?,
        state: StateCode::parse(&state_raw)?,
        is_default: row.try_get("is_default").map_err(db_err)?,
    })
}

fn db_err(err: sqlx::Error) -> IdentityError {
    IdentityError::Internal(err.to_string())
}
