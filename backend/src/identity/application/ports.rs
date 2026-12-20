use std::future::Future;

use crate::identity::domain::{
    Address, AddressId, AddressInput, CustomerProfile, IdentityError, Role, User, UserId,
    UserSummary, VerifiedGoogleClaims,
};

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

    fn list_users(&self) -> impl Future<Output = Result<Vec<UserSummary>, IdentityError>> + Send;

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
