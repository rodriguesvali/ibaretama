import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AdminStandDto,
  PublicStandDetailDto,
  PublicStandSummaryDto,
  StandStatus,
  UpsertStandPayload,
} from './stands.models';

const API_BASE = '/api/v1';

@Injectable({ providedIn: 'root' })
export class StandsService {
  private readonly http = inject(HttpClient);

  // === Public storefront endpoints ===

  async listPublicStands(): Promise<PublicStandSummaryDto[]> {
    return firstValueFrom(this.http.get<PublicStandSummaryDto[]>(`${API_BASE}/stands`));
  }

  async getPublicStandBySlug(slug: string): Promise<PublicStandDetailDto> {
    return firstValueFrom(
      this.http.get<PublicStandDetailDto>(`${API_BASE}/stands/${encodeURIComponent(slug)}`),
    );
  }

  // === Admin stands endpoints ===

  async listAdminStands(status?: StandStatus): Promise<AdminStandDto[]> {
    const params = status ? new HttpParams().set('status', status) : undefined;
    return firstValueFrom(
      this.http.get<AdminStandDto[]>(`${API_BASE}/admin/stands`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async getAdminStand(id: string): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.get<AdminStandDto>(`${API_BASE}/admin/stands/${id}`, {
        withCredentials: true,
      }),
    );
  }

  async createStand(payload: UpsertStandPayload): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.post<AdminStandDto>(`${API_BASE}/admin/stands`, payload, {
        withCredentials: true,
      }),
    );
  }

  async updateStand(id: string, payload: UpsertStandPayload): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.patch<AdminStandDto>(`${API_BASE}/admin/stands/${id}`, payload, {
        withCredentials: true,
      }),
    );
  }

  async deleteDraftStand(id: string): Promise<void> {
    await firstValueFrom(
      this.http.delete<void>(`${API_BASE}/admin/stands/${id}`, {
        withCredentials: true,
      }),
    );
  }

  async uploadStandCover(id: string, file: File): Promise<AdminStandDto> {
    const formData = new FormData();
    formData.append('file', file);
    return firstValueFrom(
      this.http.post<AdminStandDto>(`${API_BASE}/admin/stands/${id}/cover`, formData, {
        withCredentials: true,
      }),
    );
  }

  async setStandItems(id: string, productIds: string[]): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.put<AdminStandDto>(
        `${API_BASE}/admin/stands/${id}/items`,
        { product_ids: productIds },
        { withCredentials: true },
      ),
    );
  }

  async publishStand(id: string): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.post<AdminStandDto>(
        `${API_BASE}/admin/stands/${id}/publish`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async suspendStand(id: string): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.post<AdminStandDto>(
        `${API_BASE}/admin/stands/${id}/suspend`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async closeStand(id: string): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.post<AdminStandDto>(
        `${API_BASE}/admin/stands/${id}/close`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async duplicateStand(id: string, slug: string, title?: string): Promise<AdminStandDto> {
    return firstValueFrom(
      this.http.post<AdminStandDto>(
        `${API_BASE}/admin/stands/${id}/duplicate`,
        { slug, title: title ?? null },
        { withCredentials: true },
      ),
    );
  }
}
