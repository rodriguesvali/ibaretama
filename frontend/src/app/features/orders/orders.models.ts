import { CheckoutPaymentSessionInfoDto } from '../checkout/checkout.models';

export type OrderStatus =
  | 'PENDING_PAYMENT'
  | 'PAID'
  | 'PREPARING'
  | 'SHIPPED'
  | 'DELIVERED'
  | 'CANCELLED';

export interface OrderSummaryDto {
  id: string;
  public_number: string;
  status: OrderStatus;
  currency: string;
  items_subtotal: string;
  shipping_amount: string;
  total_amount: string;
  item_count: number;
  created_at: string;
  paid_at: string | null;
  cancelled_at: string | null;
}

export interface OrderListResponseDto {
  items: OrderSummaryDto[];
}

export interface OrderAddressSnapshotDto {
  recipient_name: string;
  postal_code: string;
  street: string;
  number: string;
  complement: string | null;
  neighborhood: string;
  city: string;
  state: string;
}

export interface OrderShippingSnapshotDto {
  provider_code: string;
  service_code: string;
  service_name: string;
  carrier: string;
  estimated_delivery_days: number;
  box_profile_code: string;
  packaging_rule_version: number;
  gross_weight_grams: number;
  outer_length_cm: string;
  outer_width_cm: string;
  outer_height_cm: string;
  bare_root_notice: string;
}

export interface OrderKitComponentDto {
  component_product_id: string;
  component_sku: string;
  component_name: string;
  component_modality: string;
  quantity_per_kit: number;
  total_quantity: number;
}

export interface OrderItemDto {
  id: string;
  product_id: string;
  sku: string;
  product_name: string;
  modality: string;
  quantity: number;
  unit_price: string;
  subtotal: string;
  promo_applied: boolean;
  primary_image_url: string | null;
  origin_stand_id: string | null;
  kit_composition_hash: string | null;
  kit_components: OrderKitComponentDto[];
}

export interface OrderEventDto {
  id: string;
  event_type: string;
  from_status: OrderStatus | null;
  to_status: OrderStatus | null;
  actor_type: string;
  note: string;
  created_at: string;
}

export interface OrderIncidentDto {
  id: string;
  incident_type: string;
  status: string;
  blocking: boolean;
  summary: string;
  created_at: string;
  resolved_at: string | null;
}

export interface OrderReservationDto {
  id: string;
  status: string;
  expires_at: string;
}

export interface OrderPaymentDto {
  intent_status: string;
  provider_code: string;
  provider_mode: string;
  active_attempt_status: string | null;
  checkout_url: string | null;
  expires_at: string | null;
  can_retry_payment: boolean;
}

export interface OrderTrackingEventDto {
  id: string;
  status_code: string;
  description: string;
  location: string | null;
  occurred_at: string;
}

export interface OrderShipmentSummaryDto {
  id: string;
  status: string;
  carrier: string;
  service_name: string;
  tracking_code: string | null;
  shipped_at: string | null;
  delivered_at: string | null;
  last_tracking_sync_at: string | null;
  tracking_events: OrderTrackingEventDto[];
}

export interface CustomerCancelRequestOutcomeDto {
  order_id: string;
  order_status: OrderStatus;
  immediate_cancellation: boolean;
  incident_id: string | null;
  message: string;
}

export interface CustomerTicketMessageDto {
  id: string;
  actor_type: string;
  body: string;
  created_at: string;
}

export interface CustomerSupportTicketDto {
  id: string;
  public_protocol: string;
  category: string;
  subject: string;
  status: 'OPEN' | 'IN_PROGRESS' | 'RESOLVED';
  resolution_summary: string | null;
  created_at: string;
  messages: CustomerTicketMessageDto[];
}

export interface OrderDetailDto {
  id: string;
  public_number: string;
  status: OrderStatus;
  version: number;
  currency: string;
  items_subtotal: string;
  shipping_amount: string;
  total_amount: string;
  address_snapshot: OrderAddressSnapshotDto;
  shipping_snapshot: OrderShippingSnapshotDto;
  terms_version: string;
  accepted_at: string;
  paid_at: string | null;
  cancelled_at: string | null;
  cancellation_reason: string | null;
  created_at: string;
  updated_at: string;
  items: OrderItemDto[];
  events: OrderEventDto[];
  incidents: OrderIncidentDto[];
  reservation: OrderReservationDto | null;
  payment: OrderPaymentDto | null;
  shipment?: OrderShipmentSummaryDto | null;
}

export interface RecoveredCartItemSkipDto {
  product_id: string;
  sku: string;
  product_name: string;
  reason: string;
}

export interface RecoverOrderCartResponseDto {
  added_items_count: number;
  skipped_items: RecoveredCartItemSkipDto[];
}

export type RetryPaymentResponseDto = CheckoutPaymentSessionInfoDto;

export function orderStatusLabel(status: OrderStatus): { label: string; cssClass: string } {
  switch (status) {
    case 'PENDING_PAYMENT':
      return {
        label: 'Aguardando pagamento',
        cssClass: 'bg-amber-100 text-amber-950 border border-amber-300',
      };
    case 'PAID':
      return {
        label: 'Pago',
        cssClass: 'bg-emerald-100 text-emerald-950 border border-emerald-300',
      };
    case 'PREPARING':
      return {
        label: 'Em preparo (raiz nua)',
        cssClass: 'bg-sky-100 text-sky-950 border border-sky-300',
      };
    case 'SHIPPED':
      return {
        label: 'Enviado',
        cssClass: 'bg-indigo-100 text-indigo-950 border border-indigo-300',
      };
    case 'DELIVERED':
      return {
        label: 'Entregue',
        cssClass: 'bg-emerald-200 text-emerald-950 border border-emerald-400',
      };
    case 'CANCELLED':
      return {
        label: 'Cancelado',
        cssClass: 'bg-neutral-200 text-neutral-800 border border-neutral-300',
      };
  }
}
