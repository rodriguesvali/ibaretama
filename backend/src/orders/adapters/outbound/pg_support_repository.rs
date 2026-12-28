use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::orders::domain::{
    OrderError,
    support::{
        EmailNotificationTrigger, EmailOutboxRecord, EmailOutboxStatus, SupportCategory,
        SupportTicketMessageRecord, SupportTicketRecord, SupportTicketStatus,
        compute_outbox_next_retry,
    },
};
use crate::shared::audit::{AuditActor, AuditEntry, PgBusinessAuditWriter};

#[derive(Debug, Clone)]
pub struct DueOutboxItem {
    pub id: Uuid,
    pub recipient_email: String,
    pub subject: String,
    pub body_text: String,
    pub attempts: i32,
}

#[derive(Debug, Clone)]
pub struct EnqueueSelectiveEmailInput {
    pub dedup_key: String,
    pub order_id: Option<Uuid>,
    pub ticket_id: Option<Uuid>,
    pub trigger_type: EmailNotificationTrigger,
    pub recipient_email: String,
    pub subject: String,
    pub body_text: String,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PgSupportRepository {
    pool: PgPool,
}

impl PgSupportRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_customer_order_ticket(
        &self,
        order_id: Uuid,
        customer_id: Uuid,
        category: SupportCategory,
        subject: &str,
        message_body: &str,
        evidence_reference: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<SupportTicketRecord, OrderError> {
        let clean_subject = subject.trim();
        let clean_body = message_body.trim();
        if clean_subject.is_empty() || clean_body.is_empty() {
            return Err(OrderError::InvalidInput(
                "Assunto e mensagem inicial sao obrigatorios.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let order_row = sqlx::query(
            "SELECT customer_id, public_number
             FROM orders
             WHERE id = $1",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| OrderError::NotFound(format!("order {order_id} not found")))?;

        let owner_id: Uuid = order_row.get("customer_id");
        if owner_id != customer_id {
            return Err(OrderError::NotFound(format!("order {order_id} not found")));
        }

        let seq: i64 = sqlx::query_scalar("SELECT nextval('support_ticket_protocol_seq')")
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let protocol = format!("SUP-{seq:08}");
        let ticket_id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO support_tickets (
                id, public_protocol, order_id, customer_id, category, subject, status, created_at, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, 'OPEN', $7, $7)",
        )
        .bind(ticket_id)
        .bind(&protocol)
        .bind(order_id)
        .bind(customer_id)
        .bind(category.as_db_str())
        .bind(clean_subject)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO support_ticket_messages (id, ticket_id, actor_type, actor_id, body, evidence_reference, created_at)
             VALUES ($1, $2, 'CUSTOMER', $3, $4, $5, $6)",
        )
        .bind(Uuid::new_v4())
        .bind(ticket_id)
        .bind(customer_id)
        .bind(clean_body)
        .bind(evidence_reference.map(str::trim).filter(|s| !s.is_empty()))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO order_events (id, order_id, event_type, actor_type, actor_id, note, metadata, created_at)
             VALUES ($1, $2, 'SUPPORT_TICKET_OPENED', 'CUSTOMER', $3, $4, $5, $6)",
        )
        .bind(Uuid::new_v4())
        .bind(order_id)
        .bind(customer_id)
        .bind(format!("Ticket {protocol}: {clean_subject}"))
        .bind(json!({ "ticket_id": ticket_id, "protocol": protocol, "category": category.as_db_str() }))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        self.load_ticket_by_id(ticket_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))
    }

    pub async fn create_public_access_help_ticket(
        &self,
        requester_email: &str,
        subject: &str,
        message_body: &str,
        now: DateTime<Utc>,
    ) -> Result<SupportTicketRecord, OrderError> {
        let email = requester_email.trim().to_ascii_lowercase();
        let clean_subject = subject.trim();
        let clean_body = message_body.trim();
        if !email.contains('@') || email.len() < 5 {
            return Err(OrderError::InvalidInput(
                "E-mail de contato valido e obrigatorio.".into(),
            ));
        }
        if clean_subject.is_empty() || clean_body.is_empty() {
            return Err(OrderError::InvalidInput(
                "Assunto e descricao do problema de acesso sao obrigatorios.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let seq: i64 = sqlx::query_scalar("SELECT nextval('support_ticket_protocol_seq')")
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let protocol = format!("SUP-{seq:08}");
        let ticket_id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO support_tickets (
                id, public_protocol, requester_email, category, subject, status, created_at, updated_at
             ) VALUES ($1, $2, $3, 'ACCESS_ISSUE', $4, 'OPEN', $5, $5)",
        )
        .bind(ticket_id)
        .bind(&protocol)
        .bind(&email)
        .bind(clean_subject)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            "INSERT INTO support_ticket_messages (id, ticket_id, actor_type, actor_id, body, created_at)
             VALUES ($1, $2, 'CUSTOMER', NULL, $3, $4)",
        )
        .bind(Uuid::new_v4())
        .bind(ticket_id)
        .bind(clean_body)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        self.load_ticket_by_id(ticket_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))
    }

    pub async fn list_customer_order_tickets(
        &self,
        order_id: Uuid,
        customer_id: Uuid,
    ) -> Result<Vec<SupportTicketRecord>, OrderError> {
        let owner: Option<Uuid> =
            sqlx::query_scalar("SELECT customer_id FROM orders WHERE id = $1")
                .bind(order_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(db_err)?;
        if owner != Some(customer_id) {
            return Err(OrderError::NotFound(format!("order {order_id} not found")));
        }

        let rows = sqlx::query(
            "SELECT st.id, st.public_protocol, st.order_id, o.public_number AS order_public_number,
                    st.customer_id, st.requester_email, st.category, st.subject,
                    st.status::text AS status, st.assigned_to, st.resolution_summary,
                    st.resolved_at, st.created_at, st.updated_at
             FROM support_tickets st
             LEFT JOIN orders o ON o.id = st.order_id
             WHERE st.order_id = $1 AND st.customer_id = $2
             ORDER BY st.created_at DESC, st.id DESC
             LIMIT 100",
        )
        .bind(order_id)
        .bind(customer_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        self.hydrate_tickets_batch(rows).await
    }

    pub async fn list_admin_tickets(
        &self,
        status_filter: Option<SupportTicketStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<SupportTicketRecord>, OrderError> {
        let limit = limit.clamp(1, 100);
        let offset = offset.max(0);
        let rows = match status_filter {
            Some(st) => sqlx::query(
                "SELECT st.id, st.public_protocol, st.order_id, o.public_number AS order_public_number,
                        st.customer_id, st.requester_email, st.category, st.subject,
                        st.status::text AS status, st.assigned_to, st.resolution_summary,
                        st.resolved_at, st.created_at, st.updated_at
                 FROM support_tickets st
                 LEFT JOIN orders o ON o.id = st.order_id
                 WHERE st.status = $1::support_ticket_status
                 ORDER BY st.created_at DESC, st.id DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(st.as_db_str())
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?,
            None => sqlx::query(
                "SELECT st.id, st.public_protocol, st.order_id, o.public_number AS order_public_number,
                        st.customer_id, st.requester_email, st.category, st.subject,
                        st.status::text AS status, st.assigned_to, st.resolution_summary,
                        st.resolved_at, st.created_at, st.updated_at
                 FROM support_tickets st
                 LEFT JOIN orders o ON o.id = st.order_id
                 ORDER BY st.created_at DESC, st.id DESC
                 LIMIT $1 OFFSET $2",
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?,
        };

        self.hydrate_tickets_batch(rows).await
    }

    async fn hydrate_tickets_batch(
        &self,
        rows: Vec<sqlx::postgres::PgRow>,
    ) -> Result<Vec<SupportTicketRecord>, OrderError> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Uuid> = rows
            .iter()
            .map(|r| r.try_get("id"))
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;

        let msg_rows = sqlx::query(
            "SELECT id, ticket_id, actor_type, actor_id, body, evidence_reference, created_at
             FROM support_ticket_messages
             WHERE ticket_id = ANY($1)
             ORDER BY created_at ASC, id ASC",
        )
        .bind(&ids)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let mut msgs_by_ticket: std::collections::HashMap<Uuid, Vec<SupportTicketMessageRecord>> =
            std::collections::HashMap::with_capacity(ids.len());
        for r in msg_rows {
            let tid: Uuid = r.try_get("ticket_id").map_err(db_err)?;
            msgs_by_ticket
                .entry(tid)
                .or_default()
                .push(SupportTicketMessageRecord {
                    id: r.try_get("id").map_err(db_err)?,
                    ticket_id: tid,
                    actor_type: r.try_get("actor_type").map_err(db_err)?,
                    actor_id: r.try_get("actor_id").map_err(db_err)?,
                    body: r.try_get("body").map_err(db_err)?,
                    evidence_reference: r.try_get("evidence_reference").map_err(db_err)?,
                    created_at: r.try_get("created_at").map_err(db_err)?,
                });
        }

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id: Uuid = row.try_get("id").map_err(db_err)?;
            let cat: String = row.try_get("category").map_err(db_err)?;
            let st: String = row.try_get("status").map_err(db_err)?;
            out.push(SupportTicketRecord {
                id,
                public_protocol: row.try_get("public_protocol").map_err(db_err)?,
                order_id: row.try_get("order_id").map_err(db_err)?,
                order_public_number: row.try_get("order_public_number").map_err(db_err)?,
                customer_id: row.try_get("customer_id").map_err(db_err)?,
                requester_email: row.try_get("requester_email").map_err(db_err)?,
                category: SupportCategory::from_db_str(&cat)?,
                subject: row.try_get("subject").map_err(db_err)?,
                status: SupportTicketStatus::from_db_str(&st)?,
                assigned_to: row.try_get("assigned_to").map_err(db_err)?,
                resolution_summary: row.try_get("resolution_summary").map_err(db_err)?,
                resolved_at: row.try_get("resolved_at").map_err(db_err)?,
                created_at: row.try_get("created_at").map_err(db_err)?,
                updated_at: row.try_get("updated_at").map_err(db_err)?,
                messages: msgs_by_ticket.remove(&id).unwrap_or_default(),
            });
        }
        Ok(out)
    }

    pub async fn load_ticket_by_id(
        &self,
        ticket_id: Uuid,
    ) -> Result<Option<SupportTicketRecord>, OrderError> {
        let Some(row) = sqlx::query(
            "SELECT st.id, st.public_protocol, st.order_id, o.public_number AS order_public_number,
                    st.customer_id, st.requester_email, st.category, st.subject,
                    st.status::text AS status, st.assigned_to, st.resolution_summary,
                    st.resolved_at, st.created_at, st.updated_at
             FROM support_tickets st
             LEFT JOIN orders o ON o.id = st.order_id
             WHERE st.id = $1",
        )
        .bind(ticket_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?
        else {
            return Ok(None);
        };

        let msg_rows = sqlx::query(
            "SELECT id, ticket_id, actor_type, actor_id, body, evidence_reference, created_at
             FROM support_ticket_messages
             WHERE ticket_id = $1
             ORDER BY created_at ASC, id ASC",
        )
        .bind(ticket_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        let messages = msg_rows
            .into_iter()
            .map(|r| SupportTicketMessageRecord {
                id: r.get("id"),
                ticket_id: r.get("ticket_id"),
                actor_type: r.get("actor_type"),
                actor_id: r.get("actor_id"),
                body: r.get("body"),
                evidence_reference: r.get("evidence_reference"),
                created_at: r.get("created_at"),
            })
            .collect();

        Ok(Some(SupportTicketRecord {
            id: row.get("id"),
            public_protocol: row.get("public_protocol"),
            order_id: row.get("order_id"),
            order_public_number: row.get("order_public_number"),
            customer_id: row.get("customer_id"),
            requester_email: row.get("requester_email"),
            category: SupportCategory::from_db_str(row.get("category"))?,
            subject: row.get("subject"),
            status: SupportTicketStatus::from_db_str(row.get("status"))?,
            assigned_to: row.get("assigned_to"),
            resolution_summary: row.get("resolution_summary"),
            resolved_at: row.get("resolved_at"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
            messages,
        }))
    }

    pub async fn append_customer_message(
        &self,
        ticket_id: Uuid,
        customer_id: Uuid,
        body: &str,
        evidence_reference: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<SupportTicketRecord, OrderError> {
        let clean_body = body.trim();
        if clean_body.is_empty() {
            return Err(OrderError::InvalidInput(
                "Mensagem nao pode estar vazia.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let owner: Option<Uuid> =
            sqlx::query_scalar("SELECT customer_id FROM support_tickets WHERE id = $1 FOR UPDATE")
                .bind(ticket_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?
                .flatten();
        if owner != Some(customer_id) {
            return Err(OrderError::NotFound(format!(
                "ticket {ticket_id} not found"
            )));
        }

        sqlx::query(
            "INSERT INTO support_ticket_messages (id, ticket_id, actor_type, actor_id, body, evidence_reference, created_at)
             VALUES ($1, $2, 'CUSTOMER', $3, $4, $5, $6)",
        )
        .bind(Uuid::new_v4())
        .bind(ticket_id)
        .bind(customer_id)
        .bind(clean_body)
        .bind(evidence_reference.map(str::trim).filter(|s| !s.is_empty()))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query("UPDATE support_tickets SET updated_at = $2 WHERE id = $1")
            .bind(ticket_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        self.load_ticket_by_id(ticket_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))
    }

    /// Staff replies to a ticket, moving OPEN -> IN_PROGRESS and optionally enqueuing
    /// a selective actionable email notification in `email_outbox` inside the same ACID transaction!
    #[allow(clippy::too_many_arguments)]
    pub async fn append_staff_message(
        &self,
        ticket_id: Uuid,
        staff_id: Uuid,
        body: &str,
        evidence_reference: Option<&str>,
        notify_trigger: Option<EmailNotificationTrigger>,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<(SupportTicketRecord, Option<EmailOutboxRecord>), OrderError> {
        let clean_body = body.trim();
        if clean_body.is_empty() {
            return Err(OrderError::InvalidInput(
                "Mensagem da equipe nao pode estar vazia.".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let row = sqlx::query(
            "SELECT st.id, st.public_protocol, st.order_id, st.customer_id, st.requester_email,
                    st.subject, st.status::text AS status, cp.contact_email
             FROM support_tickets st
             LEFT JOIN customer_profiles cp ON cp.user_id = st.customer_id
             WHERE st.id = $1
             FOR UPDATE OF st",
        )
        .bind(ticket_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))?;

        let msg_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO support_ticket_messages (id, ticket_id, actor_type, actor_id, body, evidence_reference, created_at)
             VALUES ($1, $2, 'STAFF', $3, $4, $5, $6)",
        )
        .bind(msg_id)
        .bind(ticket_id)
        .bind(staff_id)
        .bind(clean_body)
        .bind(evidence_reference.map(str::trim).filter(|s| !s.is_empty()))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let current_status = SupportTicketStatus::from_db_str(row.get("status"))?;
        if current_status == SupportTicketStatus::Open {
            sqlx::query(
                "UPDATE support_tickets
                 SET status = 'IN_PROGRESS', assigned_to = COALESCE(assigned_to, $2), updated_at = $3
                 WHERE id = $1",
            )
            .bind(ticket_id)
            .bind(staff_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query("UPDATE support_tickets SET updated_at = $2 WHERE id = $1")
                .bind(ticket_id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }

        let mut outbox_rec = None;
        if let Some(trigger) = notify_trigger {
            let recipient = row
                .get::<Option<String>, _>("contact_email")
                .or_else(|| row.get::<Option<String>, _>("requester_email"))
                .ok_or_else(|| {
                    OrderError::Conflict(
                        "Cliente nao possui e-mail verificado/contato cadastrado para aviso seletivo."
                            .into(),
                    )
                })?;
            let protocol: String = row.get("public_protocol");
            let subject: String = row.get("subject");
            let order_id: Option<Uuid> = row.get("order_id");

            let email_subject = format!("[Ibaretama {protocol}] Acao necessaria: {subject}");
            let email_body = format!(
                "Ola,\n\nHa uma pendencia que exige sua acao no atendimento {protocol}.\n\nMensagem da equipe:\n{clean_body}\n\nAcesse 'Meus Pedidos' na loja Ibaretama para acompanhar e responder."
            );

            let rec = insert_outbox_in_tx(
                &mut tx,
                &EnqueueSelectiveEmailInput {
                    dedup_key: format!("ticket:{ticket_id}:msg:{msg_id}"),
                    order_id,
                    ticket_id: Some(ticket_id),
                    trigger_type: trigger,
                    recipient_email: recipient,
                    subject: email_subject,
                    body_text: email_body,
                    now,
                },
            )
            .await?;
            outbox_rec = Some(rec);
        }

        let audit_entry = AuditEntry::new(
            AuditActor::User(staff_id),
            "SUPPORT_TICKET_STAFF_REPLIED",
            "SUPPORT_TICKET",
            ticket_id.to_string(),
        )
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "message_id": msg_id,
            "enqueued_outbox_id": outbox_rec.as_ref().map(|o| o.id),
        }))
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;

        let ticket = self
            .load_ticket_by_id(ticket_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))?;
        Ok((ticket, outbox_rec))
    }

    pub async fn update_ticket_status(
        &self,
        ticket_id: Uuid,
        new_status: SupportTicketStatus,
        resolution_summary: Option<&str>,
        staff_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<SupportTicketRecord, OrderError> {
        let clean_res = resolution_summary
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        if new_status == SupportTicketStatus::Resolved && clean_res.is_none() {
            return Err(OrderError::InvalidInput(
                "Resumo da resolucao e obrigatorio ao encerrar um ticket (LOG-08).".into(),
            ));
        }

        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let exists: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM support_tickets WHERE id = $1 FOR UPDATE")
                .bind(ticket_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?;
        if exists.is_none() {
            return Err(OrderError::NotFound(format!(
                "ticket {ticket_id} not found"
            )));
        }

        let resolved_at = (new_status == SupportTicketStatus::Resolved).then_some(now);
        sqlx::query(
            "UPDATE support_tickets
             SET status = $2::support_ticket_status,
                 assigned_to = COALESCE(assigned_to, $3),
                 resolution_summary = COALESCE($4, resolution_summary),
                 resolved_at = $5,
                 updated_at = $6
             WHERE id = $1",
        )
        .bind(ticket_id)
        .bind(new_status.as_db_str())
        .bind(staff_id)
        .bind(&clean_res)
        .bind(resolved_at)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(staff_id),
            "SUPPORT_TICKET_STATUS_UPDATED",
            "SUPPORT_TICKET",
            ticket_id.to_string(),
        )
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "new_status": new_status.as_db_str(),
            "resolution_summary": clean_res,
        }))
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        self.load_ticket_by_id(ticket_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))
    }

    pub async fn enqueue_selective_email(
        &self,
        input: EnqueueSelectiveEmailInput,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<EmailOutboxRecord, OrderError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let rec = insert_outbox_in_tx(&mut tx, &input).await?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(actor_id),
            "SELECTIVE_EMAIL_ENQUEUED",
            "EMAIL_OUTBOX",
            rec.id.to_string(),
        )
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "dedup_key": rec.dedup_key,
            "trigger_type": rec.trigger_type.as_db_str(),
            "order_id": rec.order_id,
        }))
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        Ok(rec)
    }

    pub async fn list_email_outbox(
        &self,
        status_filter: Option<EmailOutboxStatus>,
        limit: i64,
    ) -> Result<Vec<EmailOutboxRecord>, OrderError> {
        let limit = limit.clamp(1, 100);
        let rows = match status_filter {
            Some(st) => sqlx::query(
                "SELECT id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                        recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                        provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                        created_at, updated_at
                 FROM email_outbox
                 WHERE status = $1::email_outbox_status
                 ORDER BY created_at DESC
                 LIMIT $2",
            )
            .bind(st.as_db_str())
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?,
            None => sqlx::query(
                "SELECT id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                        recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                        provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                        created_at, updated_at
                 FROM email_outbox
                 ORDER BY created_at DESC
                 LIMIT $1",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?,
        };

        rows.iter().map(map_outbox_row).collect()
    }

    pub async fn list_due_outbox_items(
        &self,
        now: DateTime<Utc>,
        batch_size: i64,
    ) -> Result<Vec<DueOutboxItem>, OrderError> {
        // Atomic lease claim prevents duplicate SMTP sends across overlapping ticks/restarts.
        let rows = sqlx::query(
            "WITH claimed AS (
                SELECT id
                FROM email_outbox
                WHERE status = 'PENDING'::email_outbox_status
                  AND next_attempt_at <= $1
                ORDER BY next_attempt_at ASC
                LIMIT $2
                FOR UPDATE SKIP LOCKED
             )
             UPDATE email_outbox eo
             SET next_attempt_at = $1 + INTERVAL '2 minutes',
                 updated_at = $1
             FROM claimed
             WHERE eo.id = claimed.id
             RETURNING eo.id, eo.recipient_email, eo.subject, eo.body_text, eo.attempts",
        )
        .bind(now)
        .bind(batch_size.clamp(1, 50))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| DueOutboxItem {
                id: r.get("id"),
                recipient_email: r.get("recipient_email"),
                subject: r.get("subject"),
                body_text: r.get("body_text"),
                attempts: r.get("attempts"),
            })
            .collect())
    }

    pub async fn mark_outbox_sent(
        &self,
        outbox_id: Uuid,
        provider_message_id: &str,
        now: DateTime<Utc>,
    ) -> Result<EmailOutboxRecord, OrderError> {
        let row = sqlx::query(
            "UPDATE email_outbox
             SET status = 'SENT',
                 attempts = attempts + 1,
                 provider_message_id = $2,
                 last_error = NULL,
                 sent_at = $3,
                 updated_at = $3
             WHERE id = $1
             RETURNING id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                       recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                       provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                       created_at, updated_at",
        )
        .bind(outbox_id)
        .bind(provider_message_id)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        map_outbox_row(&row)
    }

    /// Applies LOG-08 retry schedule (5m -> 30m -> 2h -> FAILED_FINAL after 3 retries).
    pub async fn mark_outbox_attempt_failed(
        &self,
        outbox_id: Uuid,
        current_attempts: i32,
        error_msg: &str,
        now: DateTime<Utc>,
    ) -> Result<EmailOutboxRecord, OrderError> {
        let next_attempts = current_attempts + 1;
        let next_retry = compute_outbox_next_retry(next_attempts, now);
        let (next_status, next_attempt_at) = match next_retry {
            Some(ts) => ("PENDING", ts),
            None => ("FAILED_FINAL", now),
        };

        let row = sqlx::query(
            "UPDATE email_outbox
             SET status = $2::email_outbox_status,
                 attempts = $3,
                 next_attempt_at = $4,
                 last_error = $5,
                 updated_at = $6
             WHERE id = $1
             RETURNING id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                       recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                       provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                       created_at, updated_at",
        )
        .bind(outbox_id)
        .bind(next_status)
        .bind(next_attempts)
        .bind(next_attempt_at)
        .bind(error_msg)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        map_outbox_row(&row)
    }

    /// LOG-08: Audited manual resend of a FAILED_FINAL (or PENDING) outbox notification.
    pub async fn schedule_audited_manual_resend(
        &self,
        outbox_id: Uuid,
        staff_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<EmailOutboxRecord, OrderError> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        let row =
            sqlx::query("SELECT status::text AS status FROM email_outbox WHERE id = $1 FOR UPDATE")
                .bind(outbox_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db_err)?
                .ok_or_else(|| {
                    OrderError::NotFound(format!("notification {outbox_id} not found"))
                })?;

        let st = EmailOutboxStatus::from_db_str(row.get("status"))?;
        if st == EmailOutboxStatus::Sent {
            return Err(OrderError::Conflict(
                "Notificacao ja foi enviada com sucesso.".into(),
            ));
        }

        let updated = sqlx::query(
            "UPDATE email_outbox
             SET status = 'PENDING',
                 attempts = 0,
                 next_attempt_at = $2,
                 last_resent_by = $3,
                 last_resent_at = $2,
                 updated_at = $2
             WHERE id = $1
             RETURNING id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                       recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                       provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                       created_at, updated_at",
        )
        .bind(outbox_id)
        .bind(now)
        .bind(staff_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;

        let rec = map_outbox_row(&updated)?;

        let audit_entry = AuditEntry::new(
            AuditActor::User(staff_id),
            "EMAIL_OUTBOX_MANUAL_RESEND",
            "EMAIL_OUTBOX",
            outbox_id.to_string(),
        )
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?
        .with_request_id(request_id)
        .with_metadata(json!({
            "dedup_key": rec.dedup_key,
            "trigger_type": rec.trigger_type.as_db_str(),
        }))
        .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;
        PgBusinessAuditWriter::record_in_tx(&mut tx, &audit_entry)
            .await
            .map_err(|e| OrderError::Internal(format!("audit error: {e}")))?;

        tx.commit().await.map_err(db_err)?;
        Ok(rec)
    }
}

async fn insert_outbox_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    input: &EnqueueSelectiveEmailInput,
) -> Result<EmailOutboxRecord, OrderError> {
    let dedup = input.dedup_key.trim();
    let recipient = input.recipient_email.trim().to_ascii_lowercase();
    let subject = input.subject.trim();
    let body = input.body_text.trim();
    if dedup.is_empty() || !recipient.contains('@') || subject.is_empty() || body.is_empty() {
        return Err(OrderError::InvalidInput(
            "dedup_key, recipient_email, subject e body_text sao obrigatorios.".into(),
        ));
    }

    let id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO email_outbox (
            id, dedup_key, order_id, ticket_id, trigger_type,
            recipient_email, subject, body_text, status, attempts, next_attempt_at,
            created_at, updated_at
         ) VALUES (
            $1, $2, $3, $4, $5::email_notification_trigger,
            $6, $7, $8, 'PENDING', 0, $9, $9, $9
         )
         ON CONFLICT (dedup_key) DO NOTHING
         RETURNING id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                   recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                   provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                   created_at, updated_at",
    )
    .bind(id)
    .bind(dedup)
    .bind(input.order_id)
    .bind(input.ticket_id)
    .bind(input.trigger_type.as_db_str())
    .bind(&recipient)
    .bind(subject)
    .bind(body)
    .bind(input.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?;

    if let Some(row) = inserted {
        return map_outbox_row(&row);
    }

    // Idempotent dedup_key hit: return existing record without creating duplicate notification (LOG-08)
    let existing = sqlx::query(
        "SELECT id, dedup_key, order_id, ticket_id, trigger_type::text AS trigger_type,
                recipient_email, subject, status::text AS status, attempts, next_attempt_at,
                provider_message_id, last_error, sent_at, last_resent_by, last_resent_at,
                created_at, updated_at
         FROM email_outbox
         WHERE dedup_key = $1",
    )
    .bind(dedup)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_err)?;

    map_outbox_row(&existing)
}

fn map_outbox_row(row: &sqlx::postgres::PgRow) -> Result<EmailOutboxRecord, OrderError> {
    Ok(EmailOutboxRecord {
        id: row.get("id"),
        dedup_key: row.get("dedup_key"),
        order_id: row.get("order_id"),
        ticket_id: row.get("ticket_id"),
        trigger_type: EmailNotificationTrigger::from_db_str(row.get("trigger_type"))?,
        recipient_email: row.get("recipient_email"),
        subject: row.get("subject"),
        status: EmailOutboxStatus::from_db_str(row.get("status"))?,
        attempts: row.get("attempts"),
        next_attempt_at: row.get("next_attempt_at"),
        provider_message_id: row.get("provider_message_id"),
        last_error: row.get("last_error"),
        sent_at: row.get("sent_at"),
        last_resent_by: row.get("last_resent_by"),
        last_resent_at: row.get("last_resent_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}

fn db_err(err: sqlx::Error) -> OrderError {
    OrderError::Internal(format!("database error in support repository: {err}"))
}
