use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct UserId(pub Uuid);

impl UserId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn into_inner(self) -> Uuid {
        self.0
    }
}

impl Default for UserId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct ProfileId(pub Uuid);

impl ProfileId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn into_inner(self) -> Uuid {
        self.0
    }
}

impl Default for ProfileId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct AddressId(pub Uuid);

impl AddressId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn into_inner(self) -> Uuid {
        self.0
    }
}

impl Default for AddressId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Role {
    Admin,
    Manager,
    Customer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "ADMIN",
            Self::Manager => "MANAGER",
            Self::Customer => "CUSTOMER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, IdentityError> {
        match raw {
            "ADMIN" => Ok(Self::Admin),
            "MANAGER" => Ok(Self::Manager),
            "CUSTOMER" => Ok(Self::Customer),
            _ => Err(IdentityError::InvalidInput(format!("invalid role: {raw}"))),
        }
    }

    /// Operational staff roles allowed to access /admin (ADR-006).
    pub fn is_staff(self) -> bool {
        matches!(self, Self::Admin | Self::Manager)
    }

    /// Only ADMIN manages users, assigns roles, accesses costs/financial reports, and approves refunds (ADR-006).
    pub fn can_manage_users(self) -> bool {
        matches!(self, Self::Admin)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalIdentity {
    issuer: String,
    subject: String,
}

impl ExternalIdentity {
    pub fn new(
        issuer: impl Into<String>,
        subject: impl Into<String>,
    ) -> Result<Self, IdentityError> {
        let issuer = issuer.into().trim().to_string();
        let subject = subject.into().trim().to_string();

        if issuer.is_empty() {
            return Err(IdentityError::InvalidInput("issuer cannot be empty".into()));
        }
        if subject.is_empty() {
            return Err(IdentityError::InvalidInput(
                "subject cannot be empty".into(),
            ));
        }

        Ok(Self { issuer, subject })
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct PostalCode(String);

impl PostalCode {
    pub fn parse(raw: &str) -> Result<Self, IdentityError> {
        let digits: String = raw
            .chars()
            .filter(|c| !matches!(c, '-' | ' ' | '.'))
            .collect();

        if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(IdentityError::InvalidInput(
                "postal_code must contain exactly 8 numeric digits".into(),
            ));
        }

        Ok(Self(digits))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct StateCode(String);

impl StateCode {
    pub fn parse(raw: &str) -> Result<Self, IdentityError> {
        let normalized = raw.trim().to_ascii_uppercase();
        if normalized.len() != 2 || !normalized.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(IdentityError::InvalidInput(
                "state must be a 2-letter Brazilian UF code".into(),
            ));
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedGoogleClaims {
    pub identity: ExternalIdentity,
    pub email: Option<String>,
    pub email_verified: bool,
    pub full_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub role: Role,
    pub is_active: bool,
    pub session_version: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomerProfile {
    pub id: ProfileId,
    pub user_id: UserId,
    pub full_name: String,
    pub contact_email: Option<String>,
    pub phone: Option<String>,
    pub tax_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub id: AddressId,
    pub customer_profile_id: ProfileId,
    pub recipient_name: String,
    pub postal_code: PostalCode,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: StateCode,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressInput {
    pub recipient_name: String,
    pub postal_code: PostalCode,
    pub street: String,
    pub number: String,
    pub complement: Option<String>,
    pub neighborhood: String,
    pub city: String,
    pub state: StateCode,
    pub is_default: bool,
}

impl AddressInput {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        recipient_name: impl Into<String>,
        postal_code: &str,
        street: impl Into<String>,
        number: impl Into<String>,
        complement: Option<String>,
        neighborhood: impl Into<String>,
        city: impl Into<String>,
        state: &str,
        is_default: bool,
    ) -> Result<Self, IdentityError> {
        let recipient_name = require_field(recipient_name.into(), "recipient_name")?;
        let postal_code = PostalCode::parse(postal_code)?;
        let street = require_field(street.into(), "street")?;
        let number = require_field(number.into(), "number")?;
        let complement = complement
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty());
        let neighborhood = require_field(neighborhood.into(), "neighborhood")?;
        let city = require_field(city.into(), "city")?;
        let state = StateCode::parse(state)?;

        Ok(Self {
            recipient_name,
            postal_code,
            street,
            number,
            complement,
            neighborhood,
            city,
            state,
            is_default,
        })
    }
}

fn require_field(value: String, field: &str) -> Result<String, IdentityError> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        return Err(IdentityError::InvalidInput(format!(
            "{field} cannot be empty"
        )));
    }
    Ok(trimmed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSummary {
    pub id: UserId,
    pub role: Role,
    pub is_active: bool,
    pub full_name: String,
    pub contact_email: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Error)]
pub enum IdentityError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("authentication failed: {0}")]
    InvalidCredentials(String),
    #[error("user account is inactive")]
    UserInactive,
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("resource not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("internal identity error: {0}")]
    Internal(String),
}

#[cfg(test)]
mod tests {
    use super::{ExternalIdentity, PostalCode, Role, StateCode};

    #[test]
    fn normalizes_postal_code_and_state() {
        let cep = PostalCode::parse("30140-071").expect("valid Brazilian CEP");
        assert_eq!(cep.as_str(), "30140071");
        assert!(PostalCode::parse("1234").is_err());

        let uf = StateCode::parse(" mg ").expect("valid UF");
        assert_eq!(uf.as_str(), "MG");
        assert!(StateCode::parse("MG1").is_err());
    }

    #[test]
    fn enforces_rbac_capabilities_per_adr_006() {
        assert!(Role::Admin.is_staff());
        assert!(Role::Admin.can_manage_users());

        assert!(Role::Manager.is_staff());
        assert!(!Role::Manager.can_manage_users());

        assert!(!Role::Customer.is_staff());
        assert!(!Role::Customer.can_manage_users());
    }

    #[test]
    fn rejects_blank_external_identity() {
        assert!(ExternalIdentity::new("", "sub-1").is_err());
        assert!(ExternalIdentity::new("https://accounts.google.com", "  ").is_err());
    }
}
