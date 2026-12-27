import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AdminOrderListItemDto,
  ComplianceDocumentRecordDto,
  ComplianceDocumentType,
  EmailNotificationTrigger,
  EmailOutboxRecordDto,
  EmailOutboxStatus,
  FinancialOrderLineDto,
  FinancialSummaryReportDto,
  OrderFulfillmentDetailDto,
  OrderPostSaleSummaryDto,
  RefundRequestRecordDto,
  ShipmentRecordDto,
  SupportTicketDto,
  SupportTicketStatus,
} from './admin-operations.models';

const API_BASE = '/api/v1';

@Injectable({ providedIn: 'root' })
export class AdminOperationsService {
  private readonly http = inject(HttpClient);

  async listOrders(status?: string): Promise<{ items: AdminOrderListItemDto[] }> {
    let params = new HttpParams().set('limit', '50');
    if (status && status !== 'ALL') {
      params = params.set('status', status);
    }
    return firstValueFrom(
      this.http.get<{ items: AdminOrderListItemDto[] }>(`${API_BASE}/admin/orders`, {
        withCredentials: true,
        params,
      }),
    );
  }

  async getFulfillment(orderId: string): Promise<OrderFulfillmentDetailDto> {
    return firstValueFrom(
      this.http.get<OrderFulfillmentDetailDto>(
        `${API_BASE}/admin/orders/${orderId}/fulfillment`,
        { withCredentials: true },
      ),
    );
  }

  async recordComplianceDocument(
    orderId: string,
    payload: {
      document_type: ComplianceDocumentType;
      reference_code: string;
      notes?: string;
    },
  ): Promise<ComplianceDocumentRecordDto> {
    return firstValueFrom(
      this.http.post<ComplianceDocumentRecordDto>(
        `${API_BASE}/admin/orders/${orderId}/compliance-documents`,
        payload,
        { withCredentials: true },
      ),
    );
  }

  async prepareShipment(
    orderId: string,
    payload: {
      measured_weight_grams: number;
      measured_length_cm: string;
      measured_width_cm: string;
      measured_height_cm: string;
      bare_root_inspected: boolean;
    },
  ): Promise<ShipmentRecordDto> {
    return firstValueFrom(
      this.http.post<ShipmentRecordDto>(
        `${API_BASE}/admin/orders/${orderId}/prepare`,
        payload,
        { withCredentials: true },
      ),
    );
  }

  async purchaseOrReprintLabel(shipmentId: string): Promise<ShipmentRecordDto> {
    return firstValueFrom(
      this.http.post<ShipmentRecordDto>(
        `${API_BASE}/admin/shipments/${shipmentId}/label`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async dispatchShipment(
    shipmentId: string,
    payload: { tracking_code?: string; handoff_evidence: string },
  ): Promise<ShipmentRecordDto> {
    return firstValueFrom(
      this.http.post<ShipmentRecordDto>(
        `${API_BASE}/admin/shipments/${shipmentId}/dispatch`,
        payload,
        { withCredentials: true },
      ),
    );
  }

  async deliverShipment(
    shipmentId: string,
    deliveryEvidence: string,
  ): Promise<ShipmentRecordDto> {
    return firstValueFrom(
      this.http.post<ShipmentRecordDto>(
        `${API_BASE}/admin/shipments/${shipmentId}/deliver`,
        { delivery_evidence: deliveryEvidence },
        { withCredentials: true },
      ),
    );
  }

  async syncShipmentTracking(shipmentId: string): Promise<ShipmentRecordDto> {
    return firstValueFrom(
      this.http.post<ShipmentRecordDto>(
        `${API_BASE}/admin/shipments/${shipmentId}/sync-tracking`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async cancelShipment(shipmentId: string, reason: string): Promise<ShipmentRecordDto> {
    return firstValueFrom(
      this.http.post<ShipmentRecordDto>(
        `${API_BASE}/admin/shipments/${shipmentId}/cancel`,
        { reason },
        { withCredentials: true },
      ),
    );
  }

  async getOrderPostSale(orderId: string): Promise<OrderPostSaleSummaryDto> {
    return firstValueFrom(
      this.http.get<OrderPostSaleSummaryDto>(`${API_BASE}/admin/orders/${orderId}/refunds`, {
        withCredentials: true,
      }),
    );
  }

  async cancelOrderPreDispatch(
    orderId: string,
    reason: string,
    openRefundRequest = true,
  ): Promise<unknown> {
    return firstValueFrom(
      this.http.post(
        `${API_BASE}/admin/orders/${orderId}/cancel`,
        { reason, open_refund_request: openRefundRequest, stock_destinations: [] },
        { withCredentials: true },
      ),
    );
  }

  async createRefundRequest(
    orderId: string,
    requestedAmount: string,
    reason: string,
  ): Promise<RefundRequestRecordDto> {
    return firstValueFrom(
      this.http.post<RefundRequestRecordDto>(
        `${API_BASE}/admin/orders/${orderId}/refunds`,
        { requested_amount: requestedAmount, reason },
        { withCredentials: true },
      ),
    );
  }

  async authorizeRefund(
    refundId: string,
    authorizationNote: string,
  ): Promise<RefundRequestRecordDto> {
    return firstValueFrom(
      this.http.post<RefundRequestRecordDto>(
        `${API_BASE}/admin/refunds/${refundId}/authorize`,
        { authorization_note: authorizationNote },
        { withCredentials: true },
      ),
    );
  }

  async executeRefund(refundId: string): Promise<RefundRequestRecordDto> {
    return firstValueFrom(
      this.http.post<RefundRequestRecordDto>(
        `${API_BASE}/admin/refunds/${refundId}/execute`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async listTickets(status?: SupportTicketStatus): Promise<{ items: SupportTicketDto[] }> {
    let params = new HttpParams().set('limit', '50');
    if (status) {
      params = params.set('status', status);
    }
    return firstValueFrom(
      this.http.get<{ items: SupportTicketDto[] }>(`${API_BASE}/admin/tickets`, {
        withCredentials: true,
        params,
      }),
    );
  }

  async replyTicket(
    ticketId: string,
    body: string,
    notifyTrigger?: EmailNotificationTrigger | null,
  ): Promise<{ ticket: SupportTicketDto; enqueued_notification: EmailOutboxRecordDto | null }> {
    return firstValueFrom(
      this.http.post<{
        ticket: SupportTicketDto;
        enqueued_notification: EmailOutboxRecordDto | null;
      }>(
        `${API_BASE}/admin/tickets/${ticketId}/messages`,
        { body, notify_trigger: notifyTrigger ?? null },
        { withCredentials: true },
      ),
    );
  }

  async updateTicketStatus(
    ticketId: string,
    status: SupportTicketStatus,
    resolutionSummary?: string,
  ): Promise<SupportTicketDto> {
    return firstValueFrom(
      this.http.patch<SupportTicketDto>(
        `${API_BASE}/admin/tickets/${ticketId}/status`,
        { status, resolution_summary: resolutionSummary ?? null },
        { withCredentials: true },
      ),
    );
  }

  async listEmailOutbox(status?: EmailOutboxStatus): Promise<{ items: EmailOutboxRecordDto[] }> {
    let params = new HttpParams().set('limit', '50');
    if (status) {
      params = params.set('status', status);
    }
    return firstValueFrom(
      this.http.get<{ items: EmailOutboxRecordDto[] }>(
        `${API_BASE}/admin/notifications/outbox`,
        { withCredentials: true, params },
      ),
    );
  }

  async resendEmailNotification(outboxId: string): Promise<EmailOutboxRecordDto> {
    return firstValueFrom(
      this.http.post<EmailOutboxRecordDto>(
        `${API_BASE}/admin/notifications/${outboxId}/resend`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async listFinancialOrders(): Promise<{ items: FinancialOrderLineDto[] }> {
    return firstValueFrom(
      this.http.get<{ items: FinancialOrderLineDto[] }>(`${API_BASE}/admin/financial/orders`, {
        withCredentials: true,
      }),
    );
  }

  async getFinancialSummary(): Promise<FinancialSummaryReportDto> {
    return firstValueFrom(
      this.http.get<FinancialSummaryReportDto>(`${API_BASE}/admin/financial/summary`, {
        withCredentials: true,
      }),
    );
  }

  async updateFinancialReconciliation(
    orderId: string,
    payload: {
      gateway_fee_amount: string;
      gateway_fee_confirmed: boolean;
      settlement_status: string;
      reconciliation_reference?: string | null;
      notes?: string;
    },
  ): Promise<void> {
    await firstValueFrom(
      this.http.patch<void>(
        `${API_BASE}/admin/financial/orders/${orderId}/reconciliation`,
        payload,
        { withCredentials: true },
      ),
    );
  }
}
