import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AdminInventoryBalanceDto,
  IncidentResolutionResponse,
  InventorySettingsDto,
  MovementListQuery,
  MovementListResponse,
  MovementOutcomeDto,
  ReallocateDeficitPayload,
  RegisterMovementPayload,
  ResolveQuarantinePayload,
  StockIncidentDto,
  StockIncidentStatus,
  TransferOutcomeDto,
  TransferSkusPayload,
} from './inventory.models';

const API_BASE = '/api/v1/admin/inventory';

@Injectable({ providedIn: 'root' })
export class InventoryAdminService {
  private readonly http = inject(HttpClient);

  async listBalances(q?: string): Promise<AdminInventoryBalanceDto[]> {
    const trimmed = q?.trim();
    const params = trimmed ? new HttpParams().set('q', trimmed) : undefined;
    return firstValueFrom(
      this.http.get<AdminInventoryBalanceDto[]>(`${API_BASE}/balances`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async listMovements(query: MovementListQuery = {}): Promise<MovementListResponse> {
    let params = new HttpParams();
    if (query.product_id) params = params.set('product_id', query.product_id);
    if (query.movement_type) params = params.set('movement_type', query.movement_type);
    if (query.page) params = params.set('page', String(query.page));
    if (query.page_size) params = params.set('page_size', String(query.page_size));

    return firstValueFrom(
      this.http.get<MovementListResponse>(`${API_BASE}/movements`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async registerMovement(payload: RegisterMovementPayload): Promise<MovementOutcomeDto> {
    return firstValueFrom(
      this.http.post<MovementOutcomeDto>(`${API_BASE}/movements`, payload, {
        withCredentials: true,
      }),
    );
  }

  async transferBetweenSkus(payload: TransferSkusPayload): Promise<TransferOutcomeDto> {
    return firstValueFrom(
      this.http.post<TransferOutcomeDto>(`${API_BASE}/transfers`, payload, {
        withCredentials: true,
      }),
    );
  }

  async listIncidents(
    status?: StockIncidentStatus | '',
    productId?: string,
  ): Promise<StockIncidentDto[]> {
    let params = new HttpParams();
    if (status) params = params.set('status', status);
    if (productId) params = params.set('product_id', productId);

    return firstValueFrom(
      this.http.get<StockIncidentDto[]>(`${API_BASE}/incidents`, {
        params,
        withCredentials: true,
      }),
    );
  }

  async resolveQuarantine(
    incidentId: string,
    payload: ResolveQuarantinePayload,
  ): Promise<IncidentResolutionResponse> {
    return firstValueFrom(
      this.http.post<IncidentResolutionResponse>(
        `${API_BASE}/incidents/${encodeURIComponent(incidentId)}/quarantine-resolve`,
        payload,
        { withCredentials: true },
      ),
    );
  }

  async reallocateDeficit(
    incidentId: string,
    payload: ReallocateDeficitPayload,
  ): Promise<IncidentResolutionResponse> {
    return firstValueFrom(
      this.http.post<IncidentResolutionResponse>(
        `${API_BASE}/incidents/${encodeURIComponent(incidentId)}/reallocate`,
        payload,
        { withCredentials: true },
      ),
    );
  }

  async getSettings(): Promise<InventorySettingsDto> {
    return firstValueFrom(
      this.http.get<InventorySettingsDto>(`${API_BASE}/settings`, {
        withCredentials: true,
      }),
    );
  }

  async updateSettings(reservationTtlMinutes: number): Promise<InventorySettingsDto> {
    return firstValueFrom(
      this.http.patch<InventorySettingsDto>(
        `${API_BASE}/settings`,
        { reservation_ttl_minutes: reservationTtlMinutes },
        { withCredentials: true },
      ),
    );
  }
}
