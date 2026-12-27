use std::future::Future;

use crate::identity::domain::{
    Address, AddressId, AddressInput, CustomerProfile, IdentityError, Role, User, UserId,
    UserSummary, VerifiedGoogleClaims,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserRoleFilter {
    Staff,
    Admin,
    Manager,
    Customer,
}

impl UserRoleFilter {
    pub fn parse(raw: &str) -> Result<Self, IdentityError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "STAFF" => Ok(Self::Staff),
            "ADMIN" => Ok(Self::Admin),
            "MANAGER" => Ok(Self::Manager),
            "CUSTOMER" => Ok(Self::Customer),
            other => Err(IdentityError::InvalidInput(format!(
                "invalid role filter '{other}'; expected STAFF, ADMIN, MANAGER, or CUSTOMER"
            ))),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListUsersFilter {
    pub role: Option<UserRoleFilter>,
    pub query: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

pub trait IdentityTokenVerifier: Send + Sync {
    fn verify_id_token(
        &self,
        raw_token: &str,
        expected_nonce: Option<&str>,
    ) -> impl Future<Output = Result<VerifiedGoogleClaims, IdentityError>> + Send;
}

pub trait IdentityRepository: Send + Sync {
    fn find_or_register_by_external_identity(
        &self,
        claims: &VerifiedGoogleClaims,
    ) -> impl Future<Output = Result<(User, CustomerProfile, bool), IdentityError>> + Send;

    fn find_user_by_id(
        &self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Option<User>, IdentityError>> + Send;

    fn find_me(
        &self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Option<(User, CustomerProfile)>, IdentityError>> + Send;

    fn list_users(
        &self,
        filter: &ListUsersFilter,
    ) -> impl Future<Output = Result<Vec<UserSummary>, IdentityError>> + Send;

    fn update_user_role(
        &self,
        actor_id: UserId,
        target_id: UserId,
        new_role: Role,
        request_id: Option<String>,
    ) -> impl Future<Output = Result<User, IdentityError>> + Send;

    fn list_addresses(
        &self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Vec<Address>, IdentityError>> + Send;

    fn create_address(
        &self,
        user_id: UserId,
        input: &AddressInput,
    ) -> impl Future<Output = Result<Address, IdentityError>> + Send;

    fn update_address(
        &self,
        user_id: UserId,
        address_id: AddressId,
        input: &AddressInput,
    ) -> impl Future<Output = Result<Address, IdentityError>> + Send;

    fn delete_address(
        &self,
        user_id: UserId,
        address_id: AddressId,
    ) -> impl Future<Output = Result<(), IdentityError>> + Send;
}
