export interface PackagePlanDto {
  box_profile_id: string;
  box_code: string;
  box_name: string;
  rule_version: number;
  plant_count: number;
  net_plants_weight_grams: number;
  protection_weight_grams: number;
  tare_grams: number;
  gross_weight_grams: number;
  outer_length_cm: string;
  outer_width_cm: string;
  outer_height_cm: string;
  used_volume_cm3: string;
  usable_volume_cm3: string;
}

export interface EligibleShippingOptionDto {
  service_code: string;
  service_name: string;
  carrier: string;
  price: string;
  delivery_days: number;
}

export interface ShippingQuoteResponseDto {
  quote_id: string;
  origin_postal_code: string;
  destination_postal_code: string;
  destination_state: string | null;
  provider_code: string;
  bare_root_notice: string;
  package: PackagePlanDto;
  options: EligibleShippingOptionDto[];
  expires_at: string;
  created_at: string;
}

export interface AddressDto {
  id: string;
  recipient_name: string;
  postal_code: string;
  street: string;
  number: string;
  complement: string | null;
  neighborhood: string;
  city: string;
  state: string;
  is_default: boolean;
}

export interface UpsertAddressRequest {
  recipient_name: string;
  postal_code: string;
  street: string;
  number: string;
  complement?: string | null;
  neighborhood: string;
  city: string;
  state: string;
  is_default: boolean;
}

export interface CreateCheckoutQuoteRequest {
  address_id: string;
  selected_service_code: string;
  shipping_quote_id?: string | null;
}

export interface CheckoutAddressSnapshotDto {
  id: string;
  recipient_name: string;
  postal_code: string;
  street: string;
  number: string;
  complement: string | null;
  neighborhood: string;
  city: string;
  state: string;
}

export interface CheckoutQuoteResponseDto {
  checkout_quote_id: string;
  cart_id: string;
  cart_version: number;
  shipping_quote_id: string;
  quote_hash: string;
  currency: string;
  items_subtotal: string;
  shipping_amount: string;
  total_amount: string;
  bare_root_notice: string;
  address: CheckoutAddressSnapshotDto;
  package: PackagePlanDto;
  selected_option: EligibleShippingOptionDto;
  expires_at: string;
  created_at: string;
}

export interface ConfirmCheckoutRequest {
  checkout_quote_id: string;
  quote_hash: string;
  terms_version: string;
  terms_accepted: boolean;
  bare_root_acknowledged: boolean;
}

export interface ConfirmedOrderSummaryDto {
  order_id: string;
  public_number: string;
  status: string;
  currency: string;
  items_subtotal: string;
  shipping_amount: string;
  total_amount: string;
  reservation_id: string;
  reservation_status: string;
  reservation_expires_at: string;
}

export interface CheckoutPaymentSessionInfoDto {
  intent_status: string;
  provider_code: string;
  provider_mode: string;
  checkout_url: string | null;
  expires_at: string | null;
  retry_available: boolean;
  message: string | null;
}

export interface ConfirmCheckoutResponseDto {
  order: ConfirmedOrderSummaryDto;
  payment: CheckoutPaymentSessionInfoDto;
  replayed: boolean;
  existing_open_reservation: boolean;
}
