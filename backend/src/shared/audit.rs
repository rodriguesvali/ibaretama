use std::future::Future;

use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use thiserror::Error;
use uuid::Uuid;

const FORBIDDEN_METADATA_KEYS: &[&str] = &[
    "password",
    "secret",
    "client_secret",
    "webhook_secret",
    "api_key",
    "token",
    "id_token",
    "access_token",
    "refresh_token",
    "cookie",
    "session_id",
    "authorization",
    "csrf_token",
    "cpf",
    "tax_id",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditActor {
    User(Uuid),
    System,
}

impl AuditActor {
    pub fn actor_type(self) -> &'static str {
        match self {
            Self::User(_) => "USER",
            Self::System => "SYSTEM",
        }
    }

    pub fn actor_id(self) -> Option<Uuid> {
        match self {
            Self::User(id) => Some(id),
            Self::System => None,
        }
    }
}

#[derive(Debug, Error)]
pub enum AuditError {
    #[error("invalid audit entry: {0}")]
    InvalidEntry(&'static str),
    #[error("audit metadata contains forbidden sensitive key: {0}")]
    ForbiddenMetadataKey(String),
    #[error("database error while recording audit entry: {0}")]
    Database(#[from] sqlx::Error),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditEntry {
    actor: AuditActor,
    operation: String,
    resource_type: String,
    resource_id: String,
    request_id: Option<String>,
    metadata: Value,
}

impl AuditEntry {
    pub fn new(
        actor: AuditActor,
        operation: impl Into<String>,
        resource_type: impl Into<String>,
        resource_id: impl Into<String>,
    ) -> Result<Self, AuditError> {
        let operation = operation.into();
        let resource_type = resource_type.into();
        let resource_id = resource_id.into();

        if operation.trim().is_empty() {
            return Err(AuditError::InvalidEntry("operation cannot be empty"));
        }
        if resource_type.trim().is_empty() {
            return Err(AuditError::InvalidEntry("resource_type cannot be empty"));
        }
        if resource_id.trim().is_empty() {
            return Err(AuditError::InvalidEntry("resource_id cannot be empty"));
        }

        Ok(Self {
            actor,
            operation,
            resource_type,
            resource_id,
            request_id: None,
            metadata: json!({}),
        })
    }

    pub fn with_request_id(mut self, request_id: Option<String>) -> Self {
        self.request_id = request_id;
        self
    }

    pub fn with_metadata(mut self, metadata: Value) -> Result<Self, AuditError> {
        if !metadata.is_object() {
            return Err(AuditError::InvalidEntry("metadata must be a JSON object"));
        }
        validate_metadata_keys(&metadata)?;
        self.metadata = metadata;
        Ok(self)
    }
}

fn validate_metadata_keys(value: &Value) -> Result<(), AuditError> {
    match value {
        Value::Object(map) => {
            for (key, nested) in map {
                let lowered = key.to_ascii_lowercase();
                if FORBIDDEN_METADATA_KEYS.contains(&lowered.as_str()) {
                    return Err(AuditError::ForbiddenMetadataKey(key.clone()));
                }
                validate_metadata_keys(nested)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                validate_metadata_keys(item)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub trait BusinessAuditWriter: Send + Sync {
    fn record(&self, entry: &AuditEntry) -> impl Future<Output = Result<Uuid, AuditError>> + Send;
}

#[derive(Debug, Clone)]
pub struct PgBusinessAuditWriter {
    pool: PgPool,
}

impl PgBusinessAuditWriter {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn record_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        entry: &AuditEntry,
    ) -> Result<Uuid, AuditError> {
        let audit_id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO business_audit (
                id, actor_type, actor_id, operation, resource_type, resource_id, request_id, metadata
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(audit_id)
        .bind(entry.actor.actor_type())
        .bind(entry.actor.actor_id())
        .bind(&entry.operation)
        .bind(&entry.resource_type)
        .bind(&entry.resource_id)
        .bind(&entry.request_id)
        .bind(&entry.metadata)
        .execute(&mut **tx)
        .await?;

        Ok(audit_id)
    }
}

impl BusinessAuditWriter for PgBusinessAuditWriter {
    async fn record(&self, entry: &AuditEntry) -> Result<Uuid, AuditError> {
        let mut tx = self.pool.begin().await?;
        let audit_id = Self::record_in_tx(&mut tx, entry).await?;
        tx.commit().await?;
        Ok(audit_id)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::{AuditActor, AuditEntry, AuditError};

    #[test]
    fn rejects_empty_operation_and_sensitive_metadata_keys() {
        let empty = AuditEntry::new(AuditActor::System, "   ", "user", "123");
        assert!(matches!(empty, Err(AuditError::InvalidEntry(_))));

        let entry = AuditEntry::new(
            AuditActor::User(Uuid::new_v4()),
            "USER_ROLE_CHANGED",
            "user",
            "usr-1",
        )
        .expect("valid entry");

        let sensitive = entry.with_metadata(json!({ "nested": { "id_token": "raw-jwt" } }));
        assert!(matches!(
            sensitive,
            Err(AuditError::ForbiddenMetadataKey(key)) if key == "id_token"
        ));

        for forbidden in [
            "cpf",
            "tax_id",
            "client_secret",
            "api_key",
            "webhook_secret",
            "session_id",
        ] {
            let e = AuditEntry::new(AuditActor::System, "OP", "res", "1").expect("valid entry");
            let res = e.with_metadata(json!({ forbidden: "x" }));
            assert!(matches!(
                res,
                Err(AuditError::ForbiddenMetadataKey(ref key)) if key == forbidden
            ));
        }
    }
}
