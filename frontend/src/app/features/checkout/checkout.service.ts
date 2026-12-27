import { HttpClient, HttpHeaders } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AddressDto,
  CheckoutQuoteResponseDto,
  ConfirmCheckoutRequest,
  ConfirmCheckoutResponseDto,
  CreateCheckoutQuoteRequest,
  ShippingQuoteResponseDto,
  UpsertAddressRequest,
} from './checkout.models';

const API_BASE = '/api/v1';

@Injectable({ providedIn: 'root' })
export class CheckoutService {
  private readonly http = inject(HttpClient);

  async estimateShipping(postalCode: string): Promise<ShippingQuoteResponseDto> {
    return firstValueFrom(
      this.http.post<ShippingQuoteResponseDto>(
        `${API_BASE}/shipping/quotes`,
        { postal_code: postalCode },
        { withCredentials: true },
      ),
    );
  }

  async createCheckoutQuote(
    req: CreateCheckoutQuoteRequest,
  ): Promise<CheckoutQuoteResponseDto> {
    return firstValueFrom(
      this.http.post<CheckoutQuoteResponseDto>(`${API_BASE}/checkout/quote`, req, {
        withCredentials: true,
      }),
    );
  }

  async confirmCheckout(
    req: ConfirmCheckoutRequest,
    idempotencyKey: string,
  ): Promise<ConfirmCheckoutResponseDto> {
    const headers = new HttpHeaders({
      'Idempotency-Key': idempotencyKey,
    });
    return firstValueFrom(
      this.http.post<ConfirmCheckoutResponseDto>(`${API_BASE}/checkout/confirm`, req, {
        withCredentials: true,
        headers,
      }),
    );
  }

  async listAddresses(): Promise<AddressDto[]> {
    return firstValueFrom(
      this.http.get<AddressDto[]>(`${API_BASE}/me/addresses`, { withCredentials: true }),
    );
  }

  async createAddress(req: UpsertAddressRequest): Promise<AddressDto> {
    return firstValueFrom(
      this.http.post<AddressDto>(`${API_BASE}/me/addresses`, req, {
        withCredentials: true,
      }),
    );
  }
}

/**
 * Generates a unique client-side Idempotency-Key per checkout confirmation attempt (COM-03).
 */
export function generateIdempotencyKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return `iba-chk-${crypto.randomUUID()}`;
  }
  return `iba-chk-${Date.now()}-${Math.random().toString(36).slice(2, 12)}`;
}
