import { ProductModality } from '../catalog/catalog.models';

export type CartStatus = 'ACTIVE' | 'CONVERTED' | 'EXPIRED';

export type CartDivergenceKind =
  | 'PRODUCT_UNAVAILABLE'
  | 'PRICE_CHANGED'
  | 'PROMO_CHANGED'
  | 'KIT_COMPOSITION_CHANGED'
  | 'OUT_OF_STOCK'
  | 'INSUFFICIENT_STOCK';

export interface CartKitComponentView {
  component_id: string;
  sku: string;
  commercial_name: string;
  modality: ProductModality;
  quantity: number;
  is_active: boolean;
  available_qty: number;
}

export interface CartDivergenceDto {
  product_id: string;
  kind: CartDivergenceKind;
  message: string;
  previous_unit_price: string | null;
  current_unit_price: string | null;
  available_qty: number | null;
}

export interface CartItemDto {
  product_id: string;
  sku: string;
  slug: string;
  commercial_name: string;
  modality: ProductModality;
  quantity: number;
  seen_unit_price: string;
  current_unit_price: string | null;
  line_subtotal: string;
  promo_applied: boolean;
  promo_ends_at: string | null;
  kit_components: CartKitComponentView[];
  primary_image_url: string | null;
  origin_stand_id: string | null;
  available_qty: number;
  divergences: CartDivergenceDto[];
}

export interface CartResponseDto {
  cart_id: string | null;
  status: CartStatus;
  version: number;
  expires_at: string | null;
  currency: string;
  subtotal: string;
  total_units: number;
  has_blocking_divergences: boolean;
  requires_acceptance: boolean;
  items: CartItemDto[];
  divergences: CartDivergenceDto[];
}

export interface AddCartItemRequest {
  product_id: string;
  quantity: number;
  origin_stand_id?: string | null;
  expected_version?: number | null;
}

export interface UpdateCartItemRequest {
  quantity: number;
  expected_version?: number | null;
}
