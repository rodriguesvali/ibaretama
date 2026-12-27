import { DatePipe } from '@angular/common';
import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import { extractProblemDetail, formatBrl } from '../../shared/format-brl';
import { OrderSummaryDto, orderStatusLabel } from './orders.models';
import { OrdersService } from './orders.service';

@Component({
  selector: 'app-my-orders-page',
  imports: [RouterLink, DatePipe, MatButtonModule],
  template: `
    <section class="space-y-6">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 class="text-2xl font-semibold m-0">Meus pedidos</h1>
          <p class="text-xs text-neutral-600 m-0 mt-1">
            Acompanhe o status oficial, os snapshots da compra e retome pagamentos pendentes.
          </p>
        </div>
        <a routerLink="/catalogo" class="text-xs text-emerald-800 underline">
          Explorar catálogo
        </a>
      </div>

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          <div class="h-24 rounded-lg bg-neutral-200 animate-pulse"></div>
          <div class="h-24 rounded-lg bg-neutral-200 animate-pulse"></div>
        </div>
      } @else if (errorMessage()) {
        <div role="alert" class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2">
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadOrders()">Tentar novamente</button>
        </div>
      } @else if (orders().length === 0) {
        <div
          role="status"
          data-testid="empty-orders-state"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-3"
        >
          <p class="text-base font-medium m-0">Você ainda não realizou nenhum pedido.</p>
          <a mat-flat-button routerLink="/">Ver stands ativos</a>
        </div>
      } @else {
        <div class="space-y-3">
          @for (order of orders(); track order.id) {
            <article
              class="rounded-lg border border-black/10 bg-white p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
            >
              <div class="space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="font-semibold text-base">{{ order.public_number }}</span>
                  <span
                    class="rounded-full px-2.5 py-0.5 text-xs font-medium"
                    [class]="statusInfo(order.status).cssClass"
                  >
                    {{ statusInfo(order.status).label }}
                  </span>
                </div>
                <p class="text-xs text-neutral-600 m-0">
                  {{ order.created_at | date: 'dd/MM/yyyy HH:mm' }} · {{ order.item_count }} item(ns)
                </p>
              </div>

              <div class="flex items-center justify-between sm:justify-end gap-4">
                <span class="text-base font-semibold text-emerald-950">
                  {{ formatPrice(order.total_amount) }}
                </span>
                <a mat-stroked-button [routerLink]="['/meus-pedidos', order.id]">
                  Ver detalhes
                </a>
              </div>
            </article>
          }
        </div>
      }
    </section>
  `,
})
export class MyOrdersPage implements OnInit {
  private readonly ordersService = inject(OrdersService);

  protected readonly orders = signal<OrderSummaryDto[]>([]);
  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);

  protected readonly formatPrice = formatBrl;
  protected readonly statusInfo = orderStatusLabel;

  async ngOnInit(): Promise<void> {
    await this.loadOrders();
  }

  protected async loadOrders(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const resp = await this.ordersService.listMyOrders();
      this.orders.set(resp.items);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
