use ibaretama::shared::audit::{
    AuditActor, AuditEntry, BusinessAuditWriter, PgBusinessAuditWriter,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn audit_entry_respects_transaction_rollback_and_commit(pool: PgPool) {
    let actor_id = Uuid::new_v4();
    let target_id = Uuid::new_v4();
    let entry = AuditEntry::new(
        AuditActor::User(actor_id),
        "USER_ROLE_CHANGED",
        "user",
        target_id.to_string(),
    )
    .expect("valid audit entry")
    .with_request_id(Some("req-audit-1".to_string()))
    .with_metadata(json!({ "from": "CUSTOMER", "to": "MANAGER" }))
    .expect("metadata without secrets should be accepted");

    // Rolled-back transaction must not leave an audit trail
    let mut rolled_back_tx = pool.begin().await.expect("tx begin should succeed");
    PgBusinessAuditWriter::record_in_tx(&mut rolled_back_tx, &entry)
        .await
        .expect("insert in tx should succeed");
    rolled_back_tx
        .rollback()
        .await
        .expect("rollback should succeed");

    let count_after_rollback: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM business_audit")
        .fetch_one(&pool)
        .await
        .expect("count query should succeed");
    assert_eq!(count_after_rollback, 0);

    // Committed transaction persists all audit fields accurately
    let mut committed_tx = pool.begin().await.expect("tx begin should succeed");
    let audit_id = PgBusinessAuditWriter::record_in_tx(&mut committed_tx, &entry)
        .await
        .expect("insert in tx should succeed");
    committed_tx.commit().await.expect("commit should succeed");

    let row: (
        String,
        Option<Uuid>,
        String,
        String,
        String,
        Option<String>,
        Value,
    ) = sqlx::query_as(
        "SELECT actor_type, actor_id, operation, resource_type, resource_id, request_id, metadata
             FROM business_audit
             WHERE id = $1",
    )
    .bind(audit_id)
    .fetch_one(&pool)
    .await
    .expect("persisted audit row should exist");

    assert_eq!(row.0, "USER");
    assert_eq!(row.1, Some(actor_id));
    assert_eq!(row.2, "USER_ROLE_CHANGED");
    assert_eq!(row.3, "user");
    assert_eq!(row.4, target_id.to_string());
    assert_eq!(row.5.as_deref(), Some("req-audit-1"));
    assert_eq!(row.6, json!({ "from": "CUSTOMER", "to": "MANAGER" }));
}

#[sqlx::test(migrator = "ibaretama::bootstrap::MIGRATOR")]
async fn audit_writer_port_persists_system_actor_entries(pool: PgPool) {
    let writer = PgBusinessAuditWriter::new(pool.clone());
    let entry = AuditEntry::new(
        AuditActor::System,
        "BOOTSTRAP_FIRST_ADMIN",
        "user",
        Uuid::new_v4().to_string(),
    )
    .expect("valid system audit entry");

    let audit_id = writer
        .record(&entry)
        .await
        .expect("system audit record should succeed");

    let (actor_type, actor_id): (String, Option<Uuid>) =
        sqlx::query_as("SELECT actor_type, actor_id FROM business_audit WHERE id = $1")
            .bind(audit_id)
            .fetch_one(&pool)
            .await
            .expect("audit row should exist");

    assert_eq!(actor_type, "SYSTEM");
    assert_eq!(actor_id, None);
}
