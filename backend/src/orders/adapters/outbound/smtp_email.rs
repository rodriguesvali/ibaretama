use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::header::ContentType,
    transport::smtp::{authentication::Credentials, client::Tls},
};

use crate::orders::domain::OrderError;

#[derive(Debug, Clone)]
pub struct OutboundEmailMessage {
    pub to: String,
    pub subject: String,
    pub body_text: String,
}

#[derive(Debug, Clone)]
pub struct SentEmailReceipt {
    pub provider_message_id: String,
}

pub trait EmailSender: Send + Sync {
    fn send_email(
        &self,
        msg: &OutboundEmailMessage,
    ) -> impl Future<Output = Result<SentEmailReceipt, OrderError>> + Send;
}

type BoxSendFuture<'a> =
    Pin<Box<dyn Future<Output = Result<SentEmailReceipt, OrderError>> + Send + 'a>>;

trait DynEmailSender: Send + Sync {
    fn send_boxed<'a>(&'a self, msg: &'a OutboundEmailMessage) -> BoxSendFuture<'a>;
}

impl<T: EmailSender> DynEmailSender for T {
    fn send_boxed<'a>(&'a self, msg: &'a OutboundEmailMessage) -> BoxSendFuture<'a> {
        Box::pin(self.send_email(msg))
    }
}

#[derive(Clone)]
pub struct SharedEmailSender {
    inner: Arc<dyn DynEmailSender>,
}

impl SharedEmailSender {
    pub fn new<S: EmailSender + 'static>(sender: S) -> Self {
        Self {
            inner: Arc::new(sender),
        }
    }

    pub async fn send_email(
        &self,
        msg: &OutboundEmailMessage,
    ) -> Result<SentEmailReceipt, OrderError> {
        self.inner.send_boxed(msg).await
    }
}

/// Fail-closed stub when SMTP credentials are not configured (keeps outbox retryable/visible, never fakes delivery).
#[derive(Debug, Clone, Copy, Default)]
pub struct UnconfiguredEmailSender;

impl EmailSender for UnconfiguredEmailSender {
    async fn send_email(
        &self,
        _msg: &OutboundEmailMessage,
    ) -> Result<SentEmailReceipt, OrderError> {
        Err(OrderError::Internal(
            "SMTP nao configurado no servidor (ADR-015).".into(),
        ))
    }
}

/// ADR-015 / LOG-08: Gmail/SMTP adapter powered by `lettre` (Tokio + RustLS).
/// Never logs SMTP password; acceptance by SMTP does not guarantee inbox delivery.
#[derive(Clone)]
pub struct LettreSmtpEmailSender {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from_address: String,
}

impl LettreSmtpEmailSender {
    pub fn new(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
        from_address: &str,
    ) -> Result<Self, OrderError> {
        let host = host.trim();
        let from_address = from_address.trim();
        if host.is_empty() || from_address.is_empty() {
            return Err(OrderError::InvalidInput(
                "SMTP_HOST e SMTP_FROM sao obrigatorios quando SMTP estiver habilitado.".into(),
            ));
        }

        let creds = Credentials::new(username.trim().to_string(), password.to_string());
        let transport = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)
            .map_err(|e| OrderError::Internal(format!("SMTP relay config error: {e}")))?
            .port(port)
            .credentials(creds)
            .timeout(Some(Duration::from_secs(12)))
            .build();

        Ok(Self {
            transport,
            from_address: from_address.to_string(),
        })
    }

    /// Plaintext/unencrypted builder strictly for local dev/mailhog tests if needed.
    pub fn dangerous_plaintext(
        host: &str,
        port: u16,
        from_address: &str,
    ) -> Result<Self, OrderError> {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host.trim())
            .port(port)
            .tls(Tls::None)
            .timeout(Some(Duration::from_secs(5)))
            .build();
        Ok(Self {
            transport,
            from_address: from_address.trim().to_string(),
        })
    }
}

impl EmailSender for LettreSmtpEmailSender {
    async fn send_email(&self, msg: &OutboundEmailMessage) -> Result<SentEmailReceipt, OrderError> {
        let from = self
            .from_address
            .parse()
            .map_err(|e| OrderError::InvalidInput(format!("invalid SMTP_FROM address: {e}")))?;
        let to = msg
            .to
            .trim()
            .parse()
            .map_err(|e| OrderError::InvalidInput(format!("invalid recipient email: {e}")))?;

        let email = Message::builder()
            .from(from)
            .to(to)
            .subject(msg.subject.trim())
            .header(ContentType::TEXT_PLAIN)
            .body(msg.body_text.clone())
            .map_err(|e| OrderError::Internal(format!("failed to build email message: {e}")))?;

        let response = self
            .transport
            .send(email)
            .await
            .map_err(|e| OrderError::Internal(format!("SMTP send failed: {e}")))?;

        let receipt_id = response
            .message()
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_string();

        Ok(SentEmailReceipt {
            provider_message_id: if receipt_id.is_empty() {
                format!("smtp-code-{}", response.code())
            } else {
                receipt_id
            },
        })
    }
}
