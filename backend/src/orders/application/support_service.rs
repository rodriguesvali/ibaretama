use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::orders::{
    adapters::outbound::{
        pg_support_repository::{EnqueueSelectiveEmailInput, PgSupportRepository},
        smtp_email::{OutboundEmailMessage, SharedEmailSender},
    },
    domain::{
        OrderError,
        support::{
            EmailNotificationTrigger, EmailOutboxRecord, EmailOutboxStatus, SupportCategory,
            SupportTicketRecord, SupportTicketStatus,
        },
    },
};

#[derive(Clone)]
pub struct SupportService {
    repo: PgSupportRepository,
    email_sender: SharedEmailSender,
}

impl SupportService {
    pub fn new(repo: PgSupportRepository, email_sender: SharedEmailSender) -> Self {
        Self { repo, email_sender }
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
        self.repo
            .create_customer_order_ticket(
                order_id,
                customer_id,
                category,
                subject,
                message_body,
                evidence_reference,
                now,
            )
            .await
    }

    pub async fn create_public_access_help_ticket(
        &self,
        requester_email: &str,
        subject: &str,
        message_body: &str,
        now: DateTime<Utc>,
    ) -> Result<SupportTicketRecord, OrderError> {
        self.repo
            .create_public_access_help_ticket(requester_email, subject, message_body, now)
            .await
    }

    pub async fn list_customer_order_tickets(
        &self,
        order_id: Uuid,
        customer_id: Uuid,
    ) -> Result<Vec<SupportTicketRecord>, OrderError> {
        self.repo
            .list_customer_order_tickets(order_id, customer_id)
            .await
    }

    pub async fn append_customer_message(
        &self,
        ticket_id: Uuid,
        customer_id: Uuid,
        body: &str,
        evidence_reference: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<SupportTicketRecord, OrderError> {
        self.repo
            .append_customer_message(ticket_id, customer_id, body, evidence_reference, now)
            .await
    }

    pub async fn list_admin_tickets(
        &self,
        status_filter: Option<SupportTicketStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<SupportTicketRecord>, OrderError> {
        self.repo
            .list_admin_tickets(status_filter, limit, offset)
            .await
    }

    pub async fn get_admin_ticket(
        &self,
        ticket_id: Uuid,
    ) -> Result<SupportTicketRecord, OrderError> {
        self.repo
            .load_ticket_by_id(ticket_id)
            .await?
            .ok_or_else(|| OrderError::NotFound(format!("ticket {ticket_id} not found")))
    }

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
        self.repo
            .append_staff_message(
                ticket_id,
                staff_id,
                body,
                evidence_reference,
                notify_trigger,
                request_id,
                now,
            )
            .await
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
        self.repo
            .update_ticket_status(
                ticket_id,
                new_status,
                resolution_summary,
                staff_id,
                request_id,
                now,
            )
            .await
    }

    pub async fn enqueue_selective_email(
        &self,
        input: EnqueueSelectiveEmailInput,
        actor_id: Uuid,
        request_id: Option<String>,
    ) -> Result<EmailOutboxRecord, OrderError> {
        self.repo
            .enqueue_selective_email(input, actor_id, request_id)
            .await
    }

    pub async fn list_email_outbox(
        &self,
        status_filter: Option<EmailOutboxStatus>,
        limit: i64,
    ) -> Result<Vec<EmailOutboxRecord>, OrderError> {
        self.repo.list_email_outbox(status_filter, limit).await
    }

    pub async fn resend_email_notification(
        &self,
        outbox_id: Uuid,
        staff_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<EmailOutboxRecord, OrderError> {
        self.repo
            .schedule_audited_manual_resend(outbox_id, staff_id, request_id, now)
            .await
    }

    /// LOG-08 background outbox drain: executes SMTP calls strictly outside DB locks and
    /// applies the 5 min -> 30 min -> 2 h -> FAILED_FINAL retry schedule.
    pub async fn drain_due_outbox(
        &self,
        now: DateTime<Utc>,
        batch_size: i64,
    ) -> Result<(usize, usize), OrderError> {
        let due = self.repo.list_due_outbox_items(now, batch_size).await?;
        let mut sent = 0usize;
        let mut failed = 0usize;

        for item in due {
            let msg = OutboundEmailMessage {
                to: item.recipient_email,
                subject: item.subject,
                body_text: item.body_text,
            };
            match self.email_sender.send_email(&msg).await {
                Ok(receipt) => {
                    self.repo
                        .mark_outbox_sent(item.id, &receipt.provider_message_id, Utc::now())
                        .await?;
                    sent += 1;
                }
                Err(err) => {
                    self.repo
                        .mark_outbox_attempt_failed(
                            item.id,
                            item.attempts,
                            &err.to_string(),
                            Utc::now(),
                        )
                        .await?;
                    failed += 1;
                }
            }
        }

        Ok((sent, failed))
    }
}
