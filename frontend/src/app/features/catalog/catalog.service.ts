import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AdminProductDto,
  AdminProductListResponse,
  CreateProductPayload,
  FamilyDto,
  GenusDto,
  ImageRepresentationKind,
  InitialEntryPayload,
  InitialEntryResponse,
  ProductImageDto,
  ProductModality,
  ProductStatus,
  PublicProductDto,
  PublicProductListResponse,
  PublicProductQuery,
  SpeciesDto,
} from './catalog.models';

const API_BASE = '/api/v1';

@Injectable({ providedIn: 'root' })
export class CatalogService {
  private readonly http = inject(HttpClient);

  // === Public storefront endpoints ===

  async listPublicProducts(query: PublicProductQuery = {}): Promise<PublicProductListResponse> {
    let params = new HttpParams();
    if (query.family_id) params = params.set('family_id', query.family_id);
    if (query.genus_id) params = params.set('genus_id', query.genus_id);
    if (query.species_id) params = params.set('species_id', query.species_id);
    if (query.cultivar) params = params.set('cultivar', query.cultivar);
    if (query.hybrid) params = params.set('hybrid', query.hybrid);
    if (query.variegation) params = params.set('variegation', query.variegation);
    if (query.cristation) params = params.set('cristation', query.cristation);
    if (query.modality) params = params.set('modality', query.modality);
    if (query.available_only) params = params.set('available_only', 'true');
    if (query.q) params = params.set('q', query.q);
    if (query.page) params = params.set('page', String(query.page));
    if (query.page_size) params = params.set('page_size', String(query.page_size));

    return firstValueFrom(
      this.http.get<PublicProductListResponse>(`${API_BASE}/products`, { params }),
    );
  }

  async getPublicProductBySlug(slug: string): Promise<PublicProductDto> {
    return firstValueFrom(
      this.http.get<PublicProductDto>(`${API_BASE}/products/${encodeURIComponent(slug)}`),
    );
  }

  async listPublicFamilies(q?: string): Promise<FamilyDto[]> {
    const params = q ? new HttpParams().set('q', q) : undefined;
    return firstValueFrom(
      this.http.get<FamilyDto[]>(`${API_BASE}/taxonomy/families`, { params }),
    );
  }

  async listPublicGenera(familyId?: string, q?: string): Promise<GenusDto[]> {
    let params = new HttpParams();
    if (familyId) params = params.set('family_id', familyId);
    if (q) params = params.set('q', q);
    return firstValueFrom(
      this.http.get<GenusDto[]>(`${API_BASE}/taxonomy/genera`, { params }),
    );
  }

  async listPublicSpecies(genusId?: string, q?: string): Promise<SpeciesDto[]> {
    let params = new HttpParams();
    if (genusId) params = params.set('genus_id', genusId);
    if (q) params = params.set('q', q);
    return firstValueFrom(
      this.http.get<SpeciesDto[]>(`${API_BASE}/taxonomy/species`, { params }),
    );
  }

  // === Admin taxonomy ===

  async listAdminFamilies(q?: string): Promise<FamilyDto[]> {
    const params = q ? new HttpParams().set('q', q) : undefined;
    return firstValueFrom(
      this.http.get<FamilyDto[]>(`${API_BASE}/admin/taxonomy/families`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async upsertFamily(name: string): Promise<FamilyDto> {
    return firstValueFrom(
      this.http.post<FamilyDto>(
        `${API_BASE}/admin/taxonomy/families`,
        { name },
        { withCredentials: true },
      ),
    );
  }

  async listAdminGenera(familyId?: string, q?: string): Promise<GenusDto[]> {
    let params = new HttpParams();
    if (familyId) params = params.set('family_id', familyId);
    if (q) params = params.set('q', q);
    return firstValueFrom(
      this.http.get<GenusDto[]>(`${API_BASE}/admin/taxonomy/genera`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async upsertGenus(familyId: string, name: string): Promise<GenusDto> {
    return firstValueFrom(
      this.http.post<GenusDto>(
        `${API_BASE}/admin/taxonomy/genera`,
        { family_id: familyId, name },
        { withCredentials: true },
      ),
    );
  }

  async listAdminSpecies(genusId?: string, q?: string): Promise<SpeciesDto[]> {
    let params = new HttpParams();
    if (genusId) params = params.set('genus_id', genusId);
    if (q) params = params.set('q', q);
    return firstValueFrom(
      this.http.get<SpeciesDto[]>(`${API_BASE}/admin/taxonomy/species`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async upsertSpecies(genusId: string, name: string): Promise<SpeciesDto> {
    return firstValueFrom(
      this.http.post<SpeciesDto>(
        `${API_BASE}/admin/taxonomy/species`,
        { genus_id: genusId, name },
        { withCredentials: true },
      ),
    );
  }

  // === Admin products & kits ===

  async listAdminProducts(
    filters: {
      status?: ProductStatus;
      modality?: ProductModality;
      q?: string;
      page?: number;
      page_size?: number;
    } = {},
  ): Promise<AdminProductListResponse> {
    let params = new HttpParams();
    if (filters.status) params = params.set('status', filters.status);
    if (filters.modality) params = params.set('modality', filters.modality);
    if (filters.q) params = params.set('q', filters.q);
    if (filters.page) params = params.set('page', String(filters.page));
    if (filters.page_size) params = params.set('page_size', String(filters.page_size));

    return firstValueFrom(
      this.http.get<AdminProductListResponse>(`${API_BASE}/admin/products`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async getAdminProduct(id: string): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.get<AdminProductDto>(`${API_BASE}/admin/products/${id}`, {
        withCredentials: true,
      }),
    );
  }

  async createProduct(payload: CreateProductPayload): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.post<AdminProductDto>(`${API_BASE}/admin/products`, payload, {
        withCredentials: true,
      }),
    );
  }

  async updateProduct(id: string, payload: CreateProductPayload): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.patch<AdminProductDto>(`${API_BASE}/admin/products/${id}`, payload, {
        withCredentials: true,
      }),
    );
  }

  async deleteDraftProduct(id: string): Promise<void> {
    await firstValueFrom(
      this.http.delete<void>(`${API_BASE}/admin/products/${id}`, {
        withCredentials: true,
      }),
    );
  }

  async activateProduct(id: string): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.post<AdminProductDto>(
        `${API_BASE}/admin/products/${id}/activate`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async deactivateProduct(id: string): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.post<AdminProductDto>(
        `${API_BASE}/admin/products/${id}/deactivate`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async archiveProduct(id: string): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.post<AdminProductDto>(
        `${API_BASE}/admin/products/${id}/archive`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async setKitComponents(
    kitId: string,
    components: { component_id: string; quantity: number }[],
  ): Promise<AdminProductDto> {
    return firstValueFrom(
      this.http.put<AdminProductDto>(
        `${API_BASE}/admin/products/${kitId}/kit-components`,
        { components },
        { withCredentials: true },
      ),
    );
  }

  // === Admin product images ===

  async uploadProductImage(
    productId: string,
    file: File,
    representationKind: ImageRepresentationKind,
    altText: string,
    isPrimary: boolean,
  ): Promise<ProductImageDto> {
    const formData = new FormData();
    formData.append('file', file);
    formData.append('representation_kind', representationKind);
    formData.append('alt_text', altText);
    formData.append('is_primary', isPrimary ? 'true' : 'false');

    return firstValueFrom(
      this.http.post<ProductImageDto>(
        `${API_BASE}/admin/products/${productId}/images`,
        formData,
        { withCredentials: true },
      ),
    );
  }

  async replaceProductImage(
    productId: string,
    imageId: string,
    file: File,
    representationKind: ImageRepresentationKind,
    altText: string,
  ): Promise<ProductImageDto> {
    const formData = new FormData();
    formData.append('file', file);
    formData.append('representation_kind', representationKind);
    formData.append('alt_text', altText);

    return firstValueFrom(
      this.http.put<ProductImageDto>(
        `${API_BASE}/admin/products/${productId}/images/${imageId}`,
        formData,
        { withCredentials: true },
      ),
    );
  }

  async reorderProductImages(
    productId: string,
    imageIds: string[],
    primaryImageId?: string,
  ): Promise<ProductImageDto[]> {
    return firstValueFrom(
      this.http.put<ProductImageDto[]>(
        `${API_BASE}/admin/products/${productId}/images/order`,
        { image_ids: imageIds, primary_image_id: primaryImageId ?? null },
        { withCredentials: true },
      ),
    );
  }

  async deleteProductImage(productId: string, imageId: string): Promise<void> {
    await firstValueFrom(
      this.http.delete<void>(`${API_BASE}/admin/products/${productId}/images/${imageId}`, {
        withCredentials: true,
      }),
    );
  }

  // === Admin initial inventory entry ===

  async registerInitialEntry(payload: InitialEntryPayload): Promise<InitialEntryResponse> {
    return firstValueFrom(
      this.http.post<InitialEntryResponse>(
        `${API_BASE}/admin/inventory/initial-entry`,
        payload,
        { withCredentials: true },
      ),
    );
  }
}
