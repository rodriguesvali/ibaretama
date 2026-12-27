import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  CustomerCancelRequestOutcomeDto,
  CustomerSupportTicketDto,
  OrderDetailDto,
  OrderListResponseDto,
  RecoverOrderCartResponseDto,
  RetryPaymentResponseDto,
} from './orders.models';

const API_BASE = '/api/v1';

@Injectable({ providedIn: 'root' })
export class OrdersService {
  private readonly http = inject(HttpClient);

  async listMyOrders(limit = 20, offset = 0): Promise<OrderListResponseDto> {
    const params = new HttpParams()
      .set('limit', String(limit))
      .set('offset', String(offset));
    return firstValueFrom(
      this.http.get<OrderListResponseDto>(`${API_BASE}/me/orders`, {
        withCredentials: true,
        params,
      }),
    );
  }

  async getMyOrder(orderId: string): Promise<OrderDetailDto> {
    return firstValueFrom(
      this.http.get<OrderDetailDto>(`${API_BASE}/me/orders/${orderId}`, {
        withCredentials: true,
      }),
    );
  }

  async retryPayment(orderId: string): Promise<RetryPaymentResponseDto> {
    return firstValueFrom(
      this.http.post<RetryPaymentResponseDto>(
        `${API_BASE}/me/orders/${orderId}/retry-payment`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async recoverCart(orderId: string): Promise<RecoverOrderCartResponseDto> {
    return firstValueFrom(
      this.http.post<RecoverOrderCartResponseDto>(
        `${API_BASE}/me/orders/${orderId}/recover-cart`,
        {},
        { withCredentials: true },
      ),
    );
  }

  async requestCancellation(
    orderId: string,
    reason: string,
  ): Promise<CustomerCancelRequestOutcomeDto> {
    return firstValueFrom(
      this.http.post<CustomerCancelRequestOutcomeDto>(
        `${API_BASE}/me/orders/${orderId}/cancel-request`,
        { reason },
        { withCredentials: true },
      ),
    );
  }

  async listOrderTickets(orderId: string): Promise<{ items: CustomerSupportTicketDto[] }> {
    return firstValueFrom(
      this.http.get<{ items: CustomerSupportTicketDto[] }>(
        `${API_BASE}/me/orders/${orderId}/tickets`,
        { withCredentials: true },
      ),
    );
  }

  async createOrderTicket(
    orderId: string,
    payload: { category: string; subject: string; message: string },
  ): Promise<CustomerSupportTicketDto> {
    return firstValueFrom(
      this.http.post<CustomerSupportTicketDto>(
        `${API_BASE}/me/orders/${orderId}/tickets`,
        payload,
        { withCredentials: true },
      ),
    );
  }
}
