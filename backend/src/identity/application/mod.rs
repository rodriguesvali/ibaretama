pub mod ports;

use crate::identity::application::ports::{
    IdentityRepository, IdentityTokenVerifier, ListUsersFilter,
};
use crate::identity::domain::{
    Address, AddressId, AddressInput, CustomerProfile, IdentityError, Role, User, UserId,
    UserSummary,
};

#[derive(Debug, Clone)]
pub struct AuthenticatedAccount {
    pub user: User,
    pub profile: CustomerProfile,
    pub is_new_user: bool,
}

#[derive(Debug, Clone)]
pub struct IdentityService<R, V> {
    repository: R,
    token_verifier: V,
}

impl<R, V> IdentityService<R, V>
where
    R: IdentityRepository,
    V: IdentityTokenVerifier,
{
    pub fn new(repository: R, token_verifier: V) -> Self {
        Self {
            repository,
            token_verifier,
        }
    }

    pub async fn authenticate_google(
        &self,
        raw_id_token: &str,
        expected_nonce: Option<&str>,
    ) -> Result<AuthenticatedAccount, IdentityError> {
        if raw_id_token.trim().is_empty() {
            return Err(IdentityError::InvalidCredentials(
                "missing Google ID token".into(),
            ));
        }

        // External verification happens strictly outside any PostgreSQL transaction.
        let claims = self
            .token_verifier
            .verify_id_token(raw_id_token, expected_nonce)
            .await?;

        let (user, profile, is_new_user) = self
            .repository
            .find_or_register_by_external_identity(&claims)
            .await?;

        if !user.is_active {
            return Err(IdentityError::UserInactive);
        }

        Ok(AuthenticatedAccount {
            user,
            profile,
            is_new_user,
        })
    }

    pub async fn get_me(&self, user_id: UserId) -> Result<(User, CustomerProfile), IdentityError> {
        self.repository
            .find_me(user_id)
            .await?
            .ok_or_else(|| IdentityError::NotFound("user profile not found".into()))
    }

    pub async fn list_users(
        &self,
        actor_role: Role,
        mut filter: ListUsersFilter,
    ) -> Result<Vec<UserSummary>, IdentityError> {
        if !actor_role.can_manage_users() {
            return Err(IdentityError::Forbidden("only ADMIN can list users".into()));
        }
        filter.limit = if filter.limit <= 0 {
            50
        } else {
            filter.limit.min(100)
        };
        filter.offset = filter.offset.max(0);
        filter.query = filter
            .query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(ToString::to_string);
        self.repository.list_users(&filter).await
    }

    pub async fn update_user_role(
        &self,
        actor_id: UserId,
        actor_role: Role,
        target_id: UserId,
        new_role: Role,
        request_id: Option<String>,
    ) -> Result<User, IdentityError> {
        if !actor_role.can_manage_users() {
            return Err(IdentityError::Forbidden(
                "only ADMIN can modify user roles".into(),
            ));
        }

        self.repository
            .update_user_role(actor_id, target_id, new_role, request_id)
            .await
    }

    pub async fn list_addresses(&self, user_id: UserId) -> Result<Vec<Address>, IdentityError> {
        self.repository.list_addresses(user_id).await
    }

    pub async fn create_address(
        &self,
        user_id: UserId,
        input: &AddressInput,
    ) -> Result<Address, IdentityError> {
        self.repository.create_address(user_id, input).await
    }

    pub async fn update_address(
        &self,
        user_id: UserId,
        address_id: AddressId,
        input: &AddressInput,
    ) -> Result<Address, IdentityError> {
        self.repository
            .update_address(user_id, address_id, input)
            .await
    }

    pub async fn delete_address(
        &self,
        user_id: UserId,
        address_id: AddressId,
    ) -> Result<(), IdentityError> {
        self.repository.delete_address(user_id, address_id).await
    }
}
