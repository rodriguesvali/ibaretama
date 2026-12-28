use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::orders::domain::OrderStatus;
use crate::shipping::{
    adapters::outbound::pg_shipment_repository::{
        AdminOrderListItem, PgShipmentRepository, PrepareShipmentInput, ShipmentRecord,
    },
    application::fulfillment_ports::{
        CreateProviderLabelRequest, ProviderLabelResult, SharedShippingFulfillmentProvider,
    },
    domain::{
        ShippingError,
        shipment::{
            ComplianceDocumentRecord, ComplianceDocumentType, ShipmentIncidentRecord,
            ShipmentIncidentType, ShipmentStatus,
        },
    },
};

/// Orchestrates Onda 5A bare-root fulfillment, Mejor Envio label lifecycle (cart -> checkout ->
/// generate -> print -> tracking -> cancel), single physical handoff stock deduction, and 6h tracking sync.
/// Strictly runs ALL external provider HTTP calls OUTSIDE database transactions/locks (DOM-10 / LOG-04 / LOG-05).
#[derive(Clone)]
pub struct ShipmentService {
    repository: PgShipmentRepository,
    provider: SharedShippingFulfillmentProvider,
    origin_postal_code: String,
}

impl ShipmentService {
    pub fn new(
        repository: PgShipmentRepository,
        provider: SharedShippingFulfillmentProvider,
        origin_postal_code: impl Into<String>,
    ) -> Self {
        Self {
            repository,
            provider,
            origin_postal_code: origin_postal_code.into(),
        }
    }

    pub async fn list_admin_orders(
        &self,
        status_filter: Option<OrderStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<AdminOrderListItem>, ShippingError> {
        self.repository
            .list_admin_orders(status_filter, limit, offset)
            .await
    }

    pub async fn list_order_shipments(
        &self,
        order_id: Uuid,
    ) -> Result<Vec<ShipmentRecord>, ShippingError> {
        self.repository.list_order_shipments(order_id).await
    }

    pub async fn list_order_compliance_documents(
        &self,
        order_id: Uuid,
    ) -> Result<Vec<ComplianceDocumentRecord>, ShippingError> {
        self.repository
            .list_order_compliance_documents(order_id)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_compliance_document(
        &self,
        order_id: Uuid,
        doc_type: ComplianceDocumentType,
        reference_code: &str,
        external_uri: Option<&str>,
        notes: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ComplianceDocumentRecord, ShippingError> {
        let trimmed_ref = reference_code.trim();
        if trimmed_ref.is_empty() {
            return Err(ShippingError::InvalidInput(
                "reference_code is required for compliance document".into(),
            ));
        }
        self.repository
            .record_compliance_document(
                order_id,
                doc_type,
                trimmed_ref,
                external_uri.map(str::trim).filter(|s| !s.is_empty()),
                notes.trim(),
                actor_id,
                request_id,
                now,
            )
            .await
    }

    pub async fn start_preparation(
        &self,
        input: PrepareShipmentInput,
    ) -> Result<ShipmentRecord, ShippingError> {
        if input.measured_weight_grams <= 0
            || input.measured_length_cm <= Decimal::ZERO
            || input.measured_width_cm <= Decimal::ZERO
            || input.measured_height_cm <= Decimal::ZERO
        {
            return Err(ShippingError::InvalidInput(
                "Peso e dimensoes medidos devem ser positivos (LOG-02/04).".into(),
            ));
        }
        self.repository.start_preparation(&input).await
    }

    pub async fn approve_cost_divergence(
        &self,
        shipment_id: Uuid,
        actor_id: Uuid,
        note: &str,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let trimmed = note.trim();
        if trimmed.is_empty() {
            return Err(ShippingError::InvalidInput(
                "Justificativa obrigatoria para aprovar divergencia de custo de frete.".into(),
            ));
        }
        self.repository
            .approve_cost_divergence(shipment_id, actor_id, trimmed, request_id, now)
            .await
    }

    /// Reuses a persisted cart until its first purchase starts. Later requests reconcile
    /// the remote state and print the label once the provider confirms purchase.
    pub async fn purchase_or_reprint_label(
        &self,
        shipment_id: Uuid,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let prep = self
            .repository
            .prepare_durable_label_intent(shipment_id, now)
            .await?;

        // Idempotent reprint: already LABEL_READY / SHIPPED / DELIVERED -> never buys a second label!
        if prep.shipment.status.allows_label_print() && prep.shipment.label_url.is_some() {
            return Ok(prep.shipment);
        }

        let provider_cart_id = match prep.shipment.provider_cart_id.clone() {
            Some(existing_id) => existing_id,
            None => {
                self.repository
                    .claim_provider_cart_creation(shipment_id, now)
                    .await?;
                let cart_entry = self
                    .provider
                    .add_to_cart(&CreateProviderLabelRequest {
                        shipment_id,
                        order_public_number: prep.order_public_number.clone(),
                        service_code: prep.shipment.service_code.clone(),
                        origin_postal_code: self.origin_postal_code.clone(),
                        destination: prep.destination,
                        weight_grams: prep.weight_grams,
                        length_cm: prep.length_cm,
                        width_cm: prep.width_cm,
                        height_cm: prep.height_cm,
                        declared_value: prep.declared_value,
                        invoice_key: prep.invoice_key,
                        items: prep.items,
                    })
                    .await;
                let cart_entry = match cart_entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        // The cart operation does not purchase a label.
                        self.repository
                            .release_provider_cart_creation(shipment_id, now)
                            .await?;
                        return Err(error);
                    }
                };
                self.repository
                    .persist_provider_cart_id(
                        shipment_id,
                        &cart_entry.provider_cart_id,
                        cart_entry.provider_protocol.as_deref(),
                        cart_entry.actual_price,
                        now,
                    )
                    .await?;
                // Cart creation can reveal a cost change that requires approval before purchase.
                self.repository
                    .prepare_durable_label_intent(shipment_id, now)
                    .await?;
                cart_entry.provider_cart_id
            }
        };

        let label = if self
            .repository
            .try_start_label_purchase(shipment_id, &provider_cart_id, now)
            .await?
        {
            self.provider
                .checkout_and_generate_label(&provider_cart_id)
                .await?
        } else {
            let status = self.provider.get_order_status(&provider_cart_id).await?;
            if !status.is_purchased_or_released {
                return Err(ShippingError::Conflict(
                    "A compra da etiqueta está em conciliação com a transportadora.".into(),
                ));
            }
            let label_url = self
                .provider
                .print_existing_label(&provider_cart_id)
                .await?;
            ProviderLabelResult {
                provider_cart_id,
                provider_protocol: prep.shipment.provider_protocol,
                tracking_code: status.tracking_code,
                label_url,
                actual_price: status.actual_price,
            }
        };

        self.repository
            .mark_label_ready(
                shipment_id,
                &label.provider_cart_id,
                label.provider_protocol.as_deref(),
                label.tracking_code.as_deref(),
                &label.label_url,
                label.actual_price,
                actor_id,
                request_id,
                now,
            )
            .await
    }

    pub async fn confirm_physical_handoff(
        &self,
        shipment_id: Uuid,
        tracking_code: Option<&str>,
        handoff_evidence: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        self.repository
            .confirm_physical_handoff(
                shipment_id,
                tracking_code,
                handoff_evidence,
                actor_id,
                request_id,
                now,
            )
            .await
    }

    pub async fn confirm_delivery(
        &self,
        shipment_id: Uuid,
        delivery_evidence: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        self.repository
            .confirm_delivery(
                shipment_id,
                delivery_evidence,
                Some(actor_id),
                request_id,
                now,
            )
            .await
    }

    /// LOG-05: Cancels shipment/label before physical handoff, cancelling on Melhor Envio when a cart/label exists.
    pub async fn cancel_shipment(
        &self,
        shipment_id: Uuid,
        reason: &str,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let trimmed = reason.trim();
        if trimmed.is_empty() {
            return Err(ShippingError::InvalidInput(
                "Motivo obrigatorio para cancelar expedicao/etiqueta.".into(),
            ));
        }

        let current = self
            .repository
            .load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))?;

        if !current.status.can_transition_to(ShipmentStatus::Cancelled) {
            return Err(ShippingError::Conflict(format!(
                "Expedicao em estado {} nao pode ser cancelada apos postagem (LOG-05).",
                current.status.as_db_str()
            )));
        }

        // Cancel label at Melhor Envio outside DB locks when a provider_cart_id exists
        if let Some(cart_id) = current.provider_cart_id.as_deref()
            && matches!(
                current.status,
                ShipmentStatus::LabelPending | ShipmentStatus::LabelReady
            )
        {
            self.provider.cancel_label(cart_id, trimmed).await?;
        }

        self.repository
            .mark_cancelled(shipment_id, trimmed, actor_id, request_id, now)
            .await
    }

    /// LOG-05: Queries official tracking status from Melhor Envio outside DB locks and persists events.
    /// Marks DELIVERED only when provider supplies official delivery evidence!
    pub async fn sync_shipment_tracking(
        &self,
        shipment_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<ShipmentRecord, ShippingError> {
        let current = self
            .repository
            .load_shipment_by_id(shipment_id)
            .await?
            .ok_or_else(|| ShippingError::NotFound(format!("shipment {shipment_id} not found")))?;

        let Some(provider_cart_id) = current.provider_cart_id.as_deref() else {
            return Err(ShippingError::Conflict(
                "Expedicao ainda nao possui etiqueta vinculada no provedor para rastreamento."
                    .into(),
            ));
        };

        match self.provider.get_order_status(provider_cart_id).await {
            Ok(status) => {
                self.repository
                    .record_tracking_events_and_schedule(
                        shipment_id,
                        status.tracking_code.as_deref(),
                        &status.events,
                        now,
                    )
                    .await?;

                if status.is_delivered && current.status == ShipmentStatus::Shipped {
                    let ev_note = match status.delivered_at {
                        Some(dt) => format!("Entrega confirmada pela transportadora em {dt}"),
                        None => "Entrega confirmada pelo rastreamento oficial da transportadora"
                            .to_string(),
                    };
                    return self
                        .repository
                        .confirm_delivery(shipment_id, &ev_note, None, None, now)
                        .await;
                }

                self.repository
                    .load_shipment_by_id(shipment_id)
                    .await?
                    .ok_or_else(|| {
                        ShippingError::NotFound(format!("shipment {shipment_id} not found"))
                    })
            }
            Err(err) => {
                let _ = self
                    .repository
                    .record_tracking_sync_failure(shipment_id, &err.to_string(), now)
                    .await;
                Err(err)
            }
        }
    }

    /// Periodic 6-hour background tracking sync tick (LOG-05).
    /// Reuses the already-fetched `provider_cart_id` without hydrating events/incidents twice per shipment.
    pub async fn run_tracking_sync_tick(
        &self,
        now: DateTime<Utc>,
        batch_size: i64,
    ) -> Result<usize, ShippingError> {
        let due = self
            .repository
            .list_due_tracking_shipments(now, batch_size)
            .await?;
        let mut synced = 0usize;
        for (shipment_id, provider_cart_id) in due {
            match self.provider.get_order_status(&provider_cart_id).await {
                Ok(status) => {
                    if self
                        .repository
                        .record_tracking_events_and_schedule(
                            shipment_id,
                            status.tracking_code.as_deref(),
                            &status.events,
                            now,
                        )
                        .await
                        .is_ok()
                    {
                        if status.is_delivered {
                            let ev_note = match status.delivered_at {
                                Some(dt) => {
                                    format!("Entrega confirmada pela transportadora em {dt}")
                                }
                                None => {
                                    "Entrega confirmada pelo rastreamento oficial da transportadora"
                                        .to_string()
                                }
                            };
                            let _ = self
                                .repository
                                .confirm_delivery(shipment_id, &ev_note, None, None, now)
                                .await;
                        }
                        synced += 1;
                    }
                }
                Err(err) => {
                    let _ = self
                        .repository
                        .record_tracking_sync_failure(shipment_id, &err.to_string(), now)
                        .await;
                }
            }
        }
        Ok(synced)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_shipment_incident(
        &self,
        shipment_id: Uuid,
        incident_type: ShipmentIncidentType,
        blocking: bool,
        summary: &str,
        evidence_note: Option<&str>,
        actor_id: Uuid,
        request_id: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<ShipmentIncidentRecord, ShippingError> {
        let trimmed = summary.trim();
        if trimmed.is_empty() {
            return Err(ShippingError::InvalidInput(
                "Descricao da ocorrencia logistica e obrigatoria.".into(),
            ));
        }
        self.repository
            .record_shipment_incident(
                shipment_id,
                incident_type,
                blocking,
                trimmed,
                evidence_note.map(str::trim).filter(|s| !s.is_empty()),
                actor_id,
                request_id,
                now,
            )
            .await
    }
}
