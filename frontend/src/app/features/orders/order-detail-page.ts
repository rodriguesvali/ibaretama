import { DatePipe } from '@angular/common';
import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';

import { extractProblemDetail, formatBrl } from '../../shared/format-brl';
import { CartService } from '../checkout/cart.service';
import { EXTERNAL_REDIRECTOR } from '../checkout/external-redirector';
import { OrderDetailDto, orderStatusLabel } from './orders.models';
import { OrdersService } from './orders.service';

@Component({
  selector: 'app-order-detail-page',
  imports: [RouterLink, DatePipe, MatButtonModule],
  template: `
    <section class="space-y-6">
      <a routerLink="/meus-pedidos" class="text-xs text-emerald-800 underline">
        ← Voltar para Meus pedidos
      </a>

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          <div class="h-28 rounded-lg bg-neutral-200 animate-pulse"></div>
          <div class="h-44 rounded-lg bg-neutral-200 animate-pulse"></div>
        </div>
      } @else if (errorMessage()) {
        <div role="alert" class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2">
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadOrder()">Tentar novamente</button>
        </div>
      } @else if (order(); as o) {
        <header class="rounded-lg border border-black/10 bg-white p-4 sm:p-5 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h1 class="text-2xl font-semibold m-0">Pedido {{ o.public_number }}</h1>
              <p class="text-xs text-neutral-600 m-0 mt-0.5">
                Realizado em {{ o.created_at | date: 'dd/MM/yyyy HH:mm' }}
              </p>
            </div>
            <span
              data-testid="order-detail-status"
              class="rounded-full px-3 py-1 text-xs font-medium"
              [class]="statusBadge().cssClass"
            >
              {{ statusBadge().label }}
            </span>
          </div>

          @if (actionMessage()) {
            <div role="status" class="rounded border border-emerald-300 bg-emerald-50 p-3 text-xs text-emerald-950">
              {{ actionMessage() }}
            </div>
          }
          @if (actionError()) {
            <div role="alert" class="rounded border border-red-300 bg-red-50 p-3 text-xs text-red-900">
              {{ actionError() }}
            </div>
          }

          <div class="flex flex-wrap gap-2 pt-1">
            @if (o.status === 'PENDING_PAYMENT' && o.payment?.can_retry_payment) {
              <button
                mat-flat-button
                type="button"
                data-testid="retry-payment-btn"
                [disabled]="busy()"
                (click)="retryPayment(o)"
              >
                {{ busy() ? 'Preparando pagamento...' : 'Retomar pagamento' }}
              </button>
            }

            @if (o.status === 'CANCELLED') {
              <button
                mat-flat-button
                type="button"
                data-testid="recover-cart-btn"
                [disabled]="busy()"
                (click)="recoverCart(o)"
              >
                {{ busy() ? 'Recuperando itens...' : 'Recuperar itens em novo carrinho' }}
              </button>
            }

            <button mat-stroked-button type="button" [disabled]="busy()" (click)="loadOrder()">
              Atualizar status
            </button>
          </div>
        </header>

        @if (o.incidents.length > 0) {
          <div
            role="alert"
            data-testid="order-incidents-box"
            class="rounded-lg border border-amber-400 bg-amber-50 p-4 space-y-2"
          >
            <h2 class="text-sm font-semibold text-amber-950 m-0">Ocorrências registradas</h2>
            <ul class="list-disc pl-5 m-0 text-xs text-amber-950 space-y-1">
              @for (inc of o.incidents; track inc.id) {
                <li>{{ inc.summary }}</li>
              }
            </ul>
          </div>
        }

        <div class="grid grid-cols-1 lg:grid-cols-3 gap-6 items-start">
          <!-- Itens imutaveis (COM-04) -->
          <section class="lg:col-span-2 rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <h2 class="text-base font-semibold m-0">Itens do pedido (snapshot da compra)</h2>
            <ul class="divide-y divide-black/10 list-none p-0 m-0 text-sm">
              @for (item of o.items; track item.id) {
                <li class="py-3 flex items-start justify-between gap-3">
                  <div class="space-y-1">
                    <div class="font-medium">{{ item.quantity }}x {{ item.product_name }}</div>
                    <div class="text-xs text-neutral-500">
                      SKU: {{ item.sku }} · {{ formatPrice(item.unit_price) }} / un.
                    </div>
                    @if (item.kit_components.length > 0) {
                      <div class="text-xs text-neutral-600 bg-neutral-50 border border-black/5 rounded px-2 py-1">
                        Composição do kit:
                        @for (comp of item.kit_components; track comp.component_product_id; let last = $last) {
                          <span>{{ comp.quantity_per_kit }}x {{ comp.component_name }}{{ last ? '' : ', ' }}</span>
                        }
                      </div>
                    }
                  </div>
                  <span class="font-semibold text-emerald-950">{{ formatPrice(item.subtotal) }}</span>
                </li>
              }
            </ul>

            <div class="pt-3 border-t border-black/10 space-y-1 text-sm">
              <div class="flex justify-between">
                <span>Subtotal dos itens</span>
                <span>{{ formatPrice(o.items_subtotal) }}</span>
              </div>
              <div class="flex justify-between">
                <span>Frete ({{ o.shipping_snapshot.service_name }})</span>
                <span>{{ formatPrice(o.shipping_amount) }}</span>
              </div>
              <div class="flex justify-between font-bold text-base text-emerald-950 pt-1">
                <span>Total</span>
                <span>{{ formatPrice(o.total_amount) }}</span>
              </div>
            </div>
          </section>

          <!-- Endereco, envio e timeline -->
          <aside class="space-y-4">
            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-2 text-xs">
              <h2 class="text-sm font-semibold m-0">Entrega e embalagem</h2>
              <p class="font-medium m-0">{{ o.address_snapshot.recipient_name }}</p>
              <p class="m-0 text-neutral-700">
                {{ o.address_snapshot.street }}, {{ o.address_snapshot.number }}
                @if (o.address_snapshot.complement) {
                  — {{ o.address_snapshot.complement }}
                }
              </p>
              <p class="m-0 text-neutral-700">
                {{ o.address_snapshot.neighborhood }} · {{ o.address_snapshot.city }}/{{ o.address_snapshot.state }}
              </p>
              <p class="m-0 text-neutral-600">CEP {{ o.address_snapshot.postal_code }}</p>
              <div class="pt-2 border-t border-black/5 space-y-1">
                <p class="m-0">
                  <strong>{{ o.shipping_snapshot.service_name }}</strong> ({{ o.shipping_snapshot.carrier }}) ·
                  {{ o.shipping_snapshot.estimated_delivery_days }} dia(s) útil(eis)
                </p>
                <p class="m-0 text-emerald-900 bg-emerald-50 border border-emerald-200 rounded p-2">
                  {{ o.shipping_snapshot.bare_root_notice }}
                </p>
              </div>
            </section>

            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-2 text-xs">
              <h2 class="text-sm font-semibold m-0">Histórico do pedido</h2>
              @if (o.events.length === 0) {
                <p class="text-neutral-500 m-0">Sem eventos adicionais registrados.</p>
              } @else {
                <ol class="list-none p-0 m-0 space-y-2">
                  @for (ev of o.events; track ev.id) {
                    <li class="border-l-2 border-emerald-700 pl-2.5 space-y-0.5">
                      <div class="font-medium">{{ ev.note || ev.event_type }}</div>
                      <div class="text-[11px] text-neutral-500">
                        {{ ev.created_at | date: 'dd/MM/yyyy HH:mm' }}
                      </div>
                    </li>
                  }
                </ol>
              }
            </section>
          </aside>
        </div>
      }
    </section>
  `,
})
export class OrderDetailPage implements OnInit {
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly ordersService = inject(OrdersService);
  private readonly cartService = inject(CartService);
  private readonly redirectExternal = inject(EXTERNAL_REDIRECTOR);

  protected readonly order = signal<OrderDetailDto | null>(null);
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly actionMessage = signal<string | null>(null);
  protected readonly actionError = signal<string | null>(null);

  protected readonly formatPrice = formatBrl;

  protected readonly statusBadge = computed(() =>
    orderStatusLabel(this.order()?.status ?? 'PENDING_PAYMENT'),
  );

  async ngOnInit(): Promise<void> {
    if (this.route.snapshot.queryParamMap.get('open_reservation') === '1') {
      this.actionMessage.set(
        'Você já possui uma reserva em aberto para este pedido. Conclua o pagamento abaixo antes de iniciar uma nova compra.',
      );
    }
    await this.loadOrder();
  }

  protected async loadOrder(): Promise<void> {
    const id = this.route.snapshot.paramMap.get('id') ?? '';
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      this.order.set(await this.ordersService.getMyOrder(id));
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }

  protected async retryPayment(order: OrderDetailDto): Promise<void> {
    this.busy.set(true);
    this.actionMessage.set(null);
    this.actionError.set(null);
    try {
      const resp = await this.ordersService.retryPayment(order.id);
      if (resp.checkout_url) {
        this.redirectExternal(resp.checkout_url);
        return;
      }
      this.actionMessage.set(
        resp.message ?? 'Status do pagamento atualizado. Verifique o pedido.',
      );
      await this.loadOrder();
    } catch (err) {
      this.actionError.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }

  protected async recoverCart(order: OrderDetailDto): Promise<void> {
    this.busy.set(true);
    this.actionMessage.set(null);
    this.actionError.set(null);
    try {
      const outcome = await this.ordersService.recoverCart(order.id);
      await this.cartService.loadCart().catch(() => undefined);
      if (outcome.added_items_count > 0) {
        await this.router.navigateByUrl('/carrinho');
      } else {
        this.actionMessage.set(
          'Nenhum item deste pedido está disponível no catálogo atual para recuperação.',
        );
      }
    } catch (err) {
      this.actionError.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }
}
