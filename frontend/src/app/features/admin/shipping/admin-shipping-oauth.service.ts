import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

export interface MelhorEnvioOAuthStatusDto {
  provider_code: string;
  configured: boolean;
  connected: boolean;
  base_url: string | null;
  scopes: string | null;
  expires_at: string | null;
  refresh_expires_at: string | null;
  updated_at: string | null;
}

export interface MelhorEnvioAuthorizeResponseDto {
  authorize_url: string;
}

const API_BASE = '/api/v1/admin/shipping/melhor-envio';

@Injectable({ providedIn: 'root' })
export class AdminShippingOAuthService {
  private readonly http = inject(HttpClient);

  async getStatus(): Promise<MelhorEnvioOAuthStatusDto> {
    return firstValueFrom(
      this.http.get<MelhorEnvioOAuthStatusDto>(`${API_BASE}/status`, {
        withCredentials: true,
      }),
    );
  }

  async getAuthorizeUrl(): Promise<MelhorEnvioAuthorizeResponseDto> {
    return firstValueFrom(
      this.http.get<MelhorEnvioAuthorizeResponseDto>(`${API_BASE}/authorize`, {
        withCredentials: true,
      }),
    );
  }
}
