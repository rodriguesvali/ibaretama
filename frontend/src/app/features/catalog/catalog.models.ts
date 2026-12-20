export type ProductModality = 'STANDARD' | 'UNIQUE' | 'KIT';
export type ProductStatus = 'DRAFT' | 'ACTIVE' | 'INACTIVE' | 'ARCHIVED';
export type TriStateFlag = 'YES' | 'NO' | 'UNKNOWN';
export type ImageRepresentationKind = 'REAL' | 'REPRESENTATIVE';
export type PublicAvailability =
  | 'AVAILABLE'
  | 'LOW_STOCK'
  | 'UNIQUE_AVAILABLE'
  | 'OUT_OF_STOCK';

export interface FamilyDto {
  id: string;
  name: string;
}

export interface GenusDto {
  id: string;
  family_id: string;
  name: string;
}

export interface SpeciesDto {
  id: string;
  genus_id: string;
  name: string;
}

export interface StockBalance {
  physical: number;
  reserved: number;
  sold: number;
}

export interface ProductImageDto {
  id: string;
  storage_key: string;
  position: number;
  is_primary: boolean;
  representation_kind: ImageRepresentationKind;
  alt_text: string;
  width_px: number;
  height_px: number;
  url_300: string;
  url_800: string;
  url_1600: string;
}

export interface KitComponentDto {
  component_id: string;
  component_sku: string;
  component_name: string;
  component_modality: ProductModality;
  quantity: number;
}

export interface AdminProductDto {
  id: string;
  sku: string;
  slug: string;
  commercial_name: string;
  description: string;
  modality: ProductModality;
  status: ProductStatus;
  has_ever_been_activated: boolean;
  family_id: string | null;
  genus_id: string | null;
  species_id: string | null;
  family_name: string | null;
  genus_name: string | null;
  species_name: string | null;
  cultivar: string | null;
  hybrid: string | null;
  variegation: TriStateFlag;
  cristation: TriStateFlag;
  light_care: string | null;
  watering_care: string | null;
  currency: string;
  price_regular: string | null;
  price_promo: string | null;
  effective_price: string | null;
  promo_starts_at: string | null;
  promo_ends_at: string | null;
  /** Present exclusively when logged in as ADMIN (ADR-006 / LOG-09). */
  cost_price?: string | null;
  weight_grams: number | null;
  length_cm: string | null;
  width_cm: string | null;
  height_cm: string | null;
  stock_balance: StockBalance | null;
  available_qty: number;
  images: ProductImageDto[];
  kit_components: KitComponentDto[];
  created_at: string;
  updated_at: string;
}

export interface AdminProductListResponse {
  items: AdminProductDto[];
  total: number;
  page: number;
  page_size: number;
}

export interface PublicProductDto {
  id: string;
  sku: string;
  slug: string;
  commercial_name: string;
  description: string;
  modality: ProductModality;
  family_id: string | null;
  genus_id: string | null;
  species_id: string | null;
  family_name: string | null;
  genus_name: string | null;
  species_name: string | null;
  cultivar: string | null;
  hybrid: string | null;
  variegation: TriStateFlag;
  cristation: TriStateFlag;
  light_care: string | null;
  watering_care: string | null;
  currency: string;
  price_regular: string;
  price_promo?: string | null;
  promo_ends_at?: string | null;
  effective_price: string;
  availability: PublicAvailability;
  shipping_notice: string;
  images: ProductImageDto[];
  kit_components: KitComponentDto[];
}

export interface PublicProductListResponse {
  items: PublicProductDto[];
  total: number;
  page: number;
  page_size: number;
}

export interface CreateProductPayload {
  sku: string;
  slug: string;
  commercial_name: string;
  description: string;
  modality: ProductModality;
  family_id?: string | null;
  genus_id?: string | null;
  species_id?: string | null;
  cultivar?: string | null;
  hybrid?: string | null;
  variegation: TriStateFlag;
  cristation: TriStateFlag;
  light_care?: string | null;
  watering_care?: string | null;
  price_regular?: string | null;
  price_promo?: string | null;
  promo_starts_at?: string | null;
  promo_ends_at?: string | null;
  /** Must ONLY be included when actor is ADMIN; omit entirely for MANAGER. */
  cost_price?: string | null;
  weight_grams?: number | null;
  length_cm?: string | null;
  width_cm?: string | null;
  height_cm?: string | null;
}

export interface PublicProductQuery {
  family_id?: string;
  genus_id?: string;
  species_id?: string;
  cultivar?: string;
  hybrid?: string;
  variegation?: TriStateFlag;
  cristation?: TriStateFlag;
  modality?: ProductModality;
  available_only?: boolean;
  q?: string;
  page?: number;
  page_size?: number;
}

export interface InitialEntryPayload {
  product_id: string;
  quantity: number;
  reason: string;
}

export interface InitialEntryResponse {
  product_id: string;
  movement_id: string;
  balance: StockBalance;
  available_qty: number;
}
