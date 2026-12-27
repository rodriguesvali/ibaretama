import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, computed, inject, signal } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AddCartItemRequest,
  CartResponseDto,
  UpdateCartItemRequest,
} from './cart.models';

const API_BASE = '/api/v1';

/**
 * Server-authoritative cart state kept strictly in memory via Signals (COM-01/COM-02).
 * Never uses localStorage as source of truth; anonymous persistence relies on the HttpOnly server cookie.
 */
@Injectable({ providedIn: 'root' })
export class CartService {
  private readonly http = inject(HttpClient);

  private readonly cartState = signal<CartResponseDto | null>(null);
  private readonly loadingState = signal(false);

  readonly cart = this.cartState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly totalUnits = computed(() => this.cartState()?.total_units ?? 0);
  readonly items = computed(() => this.cartState()?.items ?? []);
  readonly hasBlockingDivergences = computed(
    () => this.cartState()?.has_blocking_divergences ?? false,
  );
  readonly requiresAcceptance = computed(
    () => this.cartState()?.requires_acceptance ?? false,
  );

  async loadCart(): Promise<CartResponseDto> {
    this.loadingState.set(true);
    try {
      const response = await firstValueFrom(
        this.http.get<CartResponseDto>(`${API_BASE}/cart`, { withCredentials: true }),
      );
      this.cartState.set(response);
      return response;
    } finally {
      this.loadingState.set(false);
    }
  }

  async addItem(req: AddCartItemRequest): Promise<CartResponseDto> {
    const response = await firstValueFrom(
      this.http.post<CartResponseDto>(`${API_BASE}/cart/items`, req, {
        withCredentials: true,
      }),
    );
    this.cartState.set(response);
    return response;
  }

  async updateItemQuantity(
    productId: string,
    req: UpdateCartItemRequest,
  ): Promise<CartResponseDto> {
    const response = await firstValueFrom(
      this.http.patch<CartResponseDto>(`${API_BASE}/cart/items/${productId}`, req, {
        withCredentials: true,
      }),
    );
    this.cartState.set(response);
    return response;
  }

  async removeItem(productId: string, expectedVersion?: number): Promise<CartResponseDto> {
    let params = new HttpParams();
    if (expectedVersion !== undefined) {
      params = params.set('expected_version', String(expectedVersion));
    }
    const response = await firstValueFrom(
      this.http.delete<CartResponseDto>(`${API_BASE}/cart/items/${productId}`, {
        withCredentials: true,
        params,
      }),
    );
    this.cartState.set(response);
    return response;
  }

  async clearCart(expectedVersion?: number): Promise<CartResponseDto> {
    let params = new HttpParams();
    if (expectedVersion !== undefined) {
      params = params.set('expected_version', String(expectedVersion));
    }
    const response = await firstValueFrom(
      this.http.delete<CartResponseDto>(`${API_BASE}/cart`, {
        withCredentials: true,
        params,
      }),
    );
    this.cartState.set(response);
    return response;
  }

  async acceptDivergences(expectedVersion?: number): Promise<CartResponseDto> {
    const response = await firstValueFrom(
      this.http.post<CartResponseDto>(
        `${API_BASE}/cart/accept-divergences`,
        { expected_version: expectedVersion ?? null },
        { withCredentials: true },
      ),
    );
    this.cartState.set(response);
    return response;
  }

  resetLocalState(): void {
    this.cartState.set(null);
  }
}
