import { ProductStatus, PublicProductDto } from '../catalog/catalog.models';

export type StandStatus = 'DRAFT' | 'PUBLISHED' | 'SUSPENDED' | 'CLOSED';

export interface AdminStandItemDto {
  product_id: string;
  position: number;
  product_status: ProductStatus;
}

export interface AdminStandDto {
  id: string;
  title: string;
  description: string;
  slug: string;
  status: StandStatus;
  has_ever_been_published: boolean;
  cover_storage_key: string | null;
  cover_url_300: string | null;
  cover_url_800: string | null;
  cover_url_1600: string | null;
  youtube_url: string | null;
  items: AdminStandItemDto[];
  published_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface PublicStandSummaryDto {
  id: string;
  title: string;
  description: string;
  slug: string;
  status: StandStatus;
  cover_url_300: string | null;
  cover_url_800: string | null;
  cover_url_1600: string | null;
  youtube_url: string | null;
  active_product_count: number;
  published_at: string | null;
}

export interface PublicStandDetailDto {
  id: string;
  title: string;
  description: string;
  slug: string;
  status: StandStatus;
  purchasing_enabled: boolean;
  status_notice?: string | null;
  cover_url_300: string | null;
  cover_url_800: string | null;
  cover_url_1600: string | null;
  youtube_url: string | null;
  published_at: string | null;
  items: PublicProductDto[];
}

export interface UpsertStandPayload {
  title: string;
  description: string;
  slug: string;
  youtube_url?: string | null;
}
