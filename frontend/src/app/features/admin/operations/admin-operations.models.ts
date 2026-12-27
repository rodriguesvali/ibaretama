import { OrderStatus } from '../../orders/orders.models';

export type ShipmentStatus =
  | 'PENDING'
  | 'PREPARING'
  | 'LABEL_PENDING'
  | 'LABEL_READY'
  | 'SHIPPED'
  | 'DELIVERED'
  | 'CANCELLED';

export type ComplianceDocumentType =
  | 'NFE_ACCESS_KEY'
  | 'CONTENT_DECLARATION'
  | 'RENASEM_PROOF'
  | 'PTV_TRANSIT_PERMIT'
  | 'OTHER_COMPLIANCE';

export type RefundRequestStatus =
  | 'REQUESTED'
  | 'AUTHORIZED'
  | 'PROCESSING'
  | 'CONFIRMED'
  | 'FAILED'
  | 'UNKNOWN';

export type ReturnInspectionDisposition = 'APT_FOR_RETURN' | 'LOSS';

export type SupportTicketStatus = 'OPEN' | 'IN_PROGRESS' | 'RESOLVED';

export type SupportCategory =
  | 'ADDRESS_CORRECTION'
  | 'DELIVERY_ISSUE'
  | 'STOCK_UNAVAILABILITY'
  | 'AGENCY_PICKUP'
  | 'CANCELLATION_RETURN'
  | 'ACCESS_ISSUE'
  | 'OTHER';

export type EmailNotificationTrigger =
  | 'ADDRESS_CORRECTION_REQUIRED'
  | 'DELIVERY_INCIDENT_ACTION'
  | 'STOCK_UNAVAILABILITY_DECISION'
  | 'AGENCY_PICKUP_REQUIRED'
  | 'LEGAL_ORDER_CONFIRMATION';

export type EmailOutboxStatus = 'PENDING' | 'SENT' | 'FAILED_FINAL';

export interface AdminOrderListItemDto {
  id: string;
  public_number: string;
  customer_id: string;
  status: OrderStatus;
  items_subtotal: string;
  shipping_amount: string;
  total_amount: string;
  item_count: number;
  open_blocking_incidents: number;
  active_shipment_id: string | null;
  active_shipment_status: ShipmentStatus | null;
  created_at: string;
  paid_at: string | null;
}

export interface TrackingEventRecordDto {
  id: string;
  status_code: string;
  description: string;
  location: string | null;
  source: string;
  occurred_at: string;
}

export interface ComplianceDocumentRecordDto {
  id: string;
  order_id: string;
  document_type: ComplianceDocumentType;
  reference_code: string;
  external_uri: string | null;
  notes: string;
  created_at: string;
}

export interface ShipmentRecordDto {
  id: string;
  order_id: string;
  order_public_number: string;
  status: ShipmentStatus;
  version: number;
  provider_code: string;
  service_code: string;
  service_name: string;
  carrier: string;
  quoted_shipping_amount: string;
  actual_label_cost: string | null;
  cost_divergence_approved: boolean;
  cost_divergence_note: string | null;
  measured_weight_grams: number | null;
  measured_length_cm: string | null;
  measured_width_cm: string | null;
  measured_height_cm: string | null;
  bare_root_inspected: boolean;
  tracking_code: string | null;
  label_url: string | null;
  handoff_evidence: string | null;
  shipped_at: string | null;
  delivery_evidence: string | null;
  delivered_at: string | null;
  cancelled_at: string | null;
  cancellation_reason: string | null;
  last_tracking_sync_at: string | null;
  tracking_events: TrackingEventRecordDto[];
}

export interface OrderFulfillmentDetailDto {
  order_id: string;
  active_shipment: ShipmentRecordDto | null;
  compliance_documents: ComplianceDocumentRecordDto[];
}

export interface RefundRequestRecordDto {
  id: string;
  order_id: string;
  provider_code: string;
  provider_payment_id: string;
  requested_amount: string;
  captured_amount: string;
  status: RefundRequestStatus;
  reason: string;
  authorized_by: string | null;
  authorized_at: string | null;
  authorization_note: string | null;
  provider_refund_id: string | null;
  last_error: string | null;
  confirmed_at: string | null;
  created_at: string;
}

export interface ReturnInspectionRecordDto {
  id: string;
  order_id: string;
  product_id: string;
  quantity: number;
  disposition: ReturnInspectionDisposition;
  is_same_unique_specimen: boolean;
  condition_notes: string;
  inventory_movement_id: string | null;
  inspected_at: string;
}

export interface PaymentDisputeRecordDto {
  id: string;
  order_id: string;
  provider_dispute_id: string;
  disputed_amount: string;
  status: string;
  reason: string;
  evidence_summary: string;
  created_at: string;
}

export interface OrderPostSaleSummaryDto {
  order_id: string;
  captured_amount: string;
  total_committed_refunds: string;
  open_disputed_amount: string;
  remaining_refundable_amount: string;
  refunds: RefundRequestRecordDto[];
  return_inspections: ReturnInspectionRecordDto[];
  disputes: PaymentDisputeRecordDto[];
}

export interface SupportTicketMessageDto {
  id: string;
  ticket_id: string;
  actor_type: string;
  actor_id: string | null;
  body: string;
  evidence_reference: string | null;
  created_at: string;
}

export interface SupportTicketDto {
  id: string;
  public_protocol: string;
  order_id: string | null;
  order_public_number: string | null;
  customer_id: string | null;
  requester_email: string | null;
  category: SupportCategory;
  subject: string;
  status: SupportTicketStatus;
  assigned_to: string | null;
  resolution_summary: string | null;
  resolved_at: string | null;
  created_at: string;
  updated_at: string;
  messages: SupportTicketMessageDto[];
}

export interface EmailOutboxRecordDto {
  id: string;
  dedup_key: string;
  order_id: string | null;
  ticket_id: string | null;
  trigger_type: EmailNotificationTrigger;
  recipient_email: string;
  subject: string;
  status: EmailOutboxStatus;
  attempts: number;
  next_attempt_at: string;
  provider_message_id: string | null;
  last_error: string | null;
  sent_at: string | null;
  last_resent_at: string | null;
  created_at: string;
}

export interface FinancialOrderLineDto {
  order_id: string;
  public_number: string;
  order_status: OrderStatus;
  created_at: string;
  paid_at: string | null;
  gross_products_amount: string;
  shipping_charged_amount: string;
  captured_amount: string;
  gateway_fee_amount: string;
  gateway_fee_confirmed: boolean;
  confirmed_refunds_amount: string;
  net_revenue_amount: string;
  actual_label_cost_amount: string | null;
  shipping_difference_amount: string | null;
  known_product_cost_amount: string | null;
  cost_complete: boolean;
  operational_margin_amount: string | null;
  settlement_status: string;
  reconciliation_reference: string | null;
  reconciled_at: string | null;
}

export interface FinancialSummaryReportDto {
  orders_count: number;
  paid_orders_count: number;
  gross_products_total: string;
  shipping_charged_total: string;
  captured_total: string;
  gateway_fees_total: string;
  confirmed_refunds_total: string;
  net_revenue_total: string;
  actual_label_cost_total: string;
  shipping_difference_total: string;
  receivable_orders_count: number;
  confirmed_settled_orders_count: number;
  reconciled_orders_count: number;
  orders_with_complete_cost_count: number;
  orders_with_unknown_cost_count: number;
  margin_on_complete_cost_orders: string | null;
}
