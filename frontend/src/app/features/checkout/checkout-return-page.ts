import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, RouterLink } from '@angular/router';

import { extractProblemDetail, formatBrl } from '../../shared/format-brl';
import { OrderDetailDto, orderStatusLabel } from '../orders/orders.models';
import { OrdersService } from '../orders/orders.service';

/**
 * COM-06: Browser return URL is strictly INFORMATIVE — never treated as payment proof!
 * Always queries GET /api/v1/me/orders/{order_id} to render the official server-side state.
 */
@Component({
  selector: 'app-checkout-return-page',
  imports: [RouterLink, MatButtonModule],
  template: `
    <section class="max-w-xl mx-auto space-y-5">
      <div class="rounded-lg border border-black/10 bg-white p-6 space-y-4">
        <div class="space-y-1">
          <p class="text-xs uppercase tracking-wide text-neutral-500 m-0">
            Retorno do pagamento
          </p>
          <h1 class="text-2xl font-semibold m-0">Status oficial do seu pedido</h1>
        </div>

        <p
          data-testid="return-informative-notice"
          class="text-xs text-neutral-600 bg-neutral-50 border border-black/5 rounded p-3 m-0"
        >
          O retorno do navegador é apenas informativo. A confirmação oficial do pagamento é sempre validada diretamente no servidor da Ibaretama com o provedor.
        </p>

        @if (loading()) {
          <div role="status" aria-busy="true" class="space-y-2">
            <div class="h-6 rounded bg-neutral-200 animate-pulse"></div>
            <div class="h-16 rounded bg-neutral-200 animate-pulse"></div>
          </div>
        } @else if (errorMessage()) {
          <div role="alert" class="rounded border border-red-300 bg-red-50 p-3 text-sm text-red-900 space-y-2">
            <p class="m-0">{{ errorMessage() }}</p>
            <button mat-stroked-button type="button" (click)="refreshStatus()">
              Consultar novamente
            </button>
          </div>
        } @else if (order(); as o) {
          <div data-testid="official-order-status-card" class="space-y-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-sm font-semibold">Pedido {{ o.public_number }}</span>
              <span
                data-testid="official-status-badge"
                class="rounded-full px-3 py-0.5 text-xs font-medium"
                [class]="statusBadge().cssClass"
              >
                {{ statusBadge().label }}
              </span>
            </div>

            @if (o.status === 'PAID') {
              <div class="rounded border border-emerald-300 bg-emerald-50 p-3 text-sm text-emerald-950">
                Pagamento confirmado oficialmente pelo servidor! Suas plantas em raiz nua seguirão para preparo.
              </div>
            } @else if (o.status === 'PENDING_PAYMENT') {
              <div
                data-testid="awaiting-official-confirmation"
                class="rounded border border-amber-300 bg-amber-50 p-3 text-sm text-amber-950"
              >
                Aguardando confirmação oficial do pagamento
                @if (o.reservation?.status === 'RECONCILING') {
                  <span> (conciliação em andamento — sua reserva de estoque está preservada com segurança).</span>
                } @else {
                  <span>. Assim que o Mercado Pago notificar o servidor, o status será atualizado automaticamente.</span>
                }
              </div>
            } @else if (o.status === 'CANCELLED') {
              <div class="rounded border border-neutral-300 bg-neutral-100 p-3 text-sm text-neutral-800">
                Este pedido foi cancelado. Você pode recuperar os itens disponíveis em um novo carrinho nos detalhes do pedido.
              </div>
            }

            <div class="flex justify-between text-sm pt-2 border-t border-black/10">
              <span>Total do pedido</span>
              <span class="font-semibold">{{ formatPrice(o.total_amount) }}</span>
            </div>

            <div class="flex flex-wrap gap-2 pt-2">
              <a mat-flat-button [routerLink]="['/meus-pedidos', o.id]">
                Ver detalhes do pedido
              </a>
              <button mat-stroked-button type="button" (click)="refreshStatus()">
                Atualizar status
              </button>
            </div>
          </div>
        } @else {
          <div class="space-y-3">
            <p class="text-sm text-neutral-700 m-0">
              Não foi possível identificar o número do pedido neste retorno. Acesse seus pedidos para conferir o status oficial.
            </p>
            <a mat-flat-button routerLink="/meus-pedidos">Ir para Meus pedidos</a>
          </div>
        }
      </div>
    </section>
  `,
})
export class CheckoutReturnPage implements OnInit {
  private readonly route = inject(ActivatedRoute);
  private readonly ordersService = inject(OrdersService);

  protected readonly order = signal<OrderDetailDto | null>(null);
  protected readonly loading = signal(false);
  protected readonly errorMessage = signal<string | null>(null);

  protected readonly formatPrice = formatBrl;

  protected readonly statusBadge = computed(() =>
    orderStatusLabel(this.order()?.status ?? 'PENDING_PAYMENT'),
  );

  async ngOnInit(): Promise<void> {
    await this.refreshStatus();
  }

  protected async refreshStatus(): Promise<void> {
    const orderId = this.route.snapshot.queryParamMap.get('order_id');
    if (!orderId) {
      this.order.set(null);
      return;
    }

    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const detail = await this.ordersService.getMyOrder(orderId);
      this.order.set(detail);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
