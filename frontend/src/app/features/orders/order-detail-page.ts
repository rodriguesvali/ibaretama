import { DatePipe } from '@angular/common';
import { Component, DestroyRef, OnInit, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { distinctUntilChanged, map } from 'rxjs';

import { extractProblemDetail, formatBrl } from '../../shared/format-brl';
import { CartService } from '../checkout/cart.service';
import { EXTERNAL_REDIRECTOR } from '../checkout/external-redirector';
import { CustomerSupportTicketDto, OrderDetailDto, orderStatusLabel } from './orders.models';
import { OrdersService } from './orders.service';

@Component({
  selector: 'app-order-detail-page',
  imports: [RouterLink, DatePipe, FormsModule, MatButtonModule],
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

            @if (o.status !== 'CANCELLED') {
              <button
                mat-stroked-button
                type="button"
                data-testid="toggle-cancel-form-btn"
                [disabled]="busy()"
                (click)="showCancelForm.set(!showCancelForm())"
              >
                {{ o.status === 'SHIPPED' || o.status === 'DELIVERED' ? 'Solicitar devolução' : 'Solicitar cancelamento' }}
              </button>
            }

            <button
              mat-stroked-button
              type="button"
              data-testid="open-support-panel-btn"
              [disabled]="busy()"
              (click)="toggleSupportPanel(o.id)"
            >
              Atendimento / Ajuda
            </button>
          </div>

          @if (showCancelForm() && o.status !== 'CANCELLED') {
            <div class="rounded border border-amber-300 bg-amber-50 p-3 space-y-2 text-xs">
              <p class="font-medium m-0 text-amber-950">
                {{
                  o.status === 'SHIPPED' || o.status === 'DELIVERED'
                    ? 'Descreva o motivo da devolução para orientação de logística reversa e inspeção:'
                    : 'Descreva o motivo do cancelamento (pedidos pagos têm expedição bloqueada até resolução):'
                }}
              </p>
              <div class="flex flex-col sm:flex-row gap-2">
                <input
                  type="text"
                  data-testid="cancel-reason-input"
                  placeholder="Informe o motivo"
                  class="flex-1 rounded border border-black/20 bg-white px-2.5 py-1.5"
                  [(ngModel)]="cancelReason"
                />
                <button
                  mat-flat-button
                  type="button"
                  data-testid="submit-cancel-request-btn"
                  [disabled]="busy() || !cancelReason.trim()"
                  (click)="submitCancellationRequest(o)"
                >
                  Enviar solicitação
                </button>
              </div>
            </div>
          }
        </header>

        @if (o.shipment; as ship) {
          <section
            data-testid="customer-tracking-section"
            class="rounded-lg border border-sky-200 bg-sky-50/60 p-4 space-y-2 text-xs"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h2 class="text-sm font-semibold m-0 text-sky-950">
                Rastreamento e Envio ({{ ship.carrier }} · {{ ship.service_name }})
              </h2>
              <span class="rounded bg-white border border-sky-300 px-2 py-0.5 font-medium text-sky-950">
                {{ ship.status }}
              </span>
            </div>
            @if (ship.tracking_code) {
              <p class="m-0">
                Código de rastreio: <strong class="font-mono">{{ ship.tracking_code }}</strong>
              </p>
            }
            @if (ship.tracking_events.length > 0) {
              <ol class="list-none p-0 m-0 space-y-1.5 pt-1">
                @for (ev of ship.tracking_events; track ev.id) {
                  <li class="border-l-2 border-sky-700 pl-2.5">
                    <div class="font-medium">{{ ev.description }}</div>
                    <div class="text-[11px] text-neutral-600">
                      {{ ev.occurred_at | date: 'dd/MM/yyyy HH:mm' }}
                      @if (ev.location) { · {{ ev.location }} }
                    </div>
                  </li>
                }
              </ol>
            } @else {
              <p class="m-0 text-neutral-600">Aguardando eventos oficiais da transportadora.</p>
            }
          </section>
        }

        @if (showSupportPanel()) {
          <section
            data-testid="customer-support-section"
            class="rounded-lg border border-black/10 bg-white p-4 space-y-3 text-xs"
          >
            <h2 class="text-sm font-semibold m-0">Atendimento deste pedido (LOG-08)</h2>

            @if (tickets().length > 0) {
              <ul class="list-none p-0 m-0 space-y-2">
                @for (t of tickets(); track t.id) {
                  <li class="rounded border border-black/10 bg-neutral-50 p-3 space-y-1">
                    <div class="flex justify-between gap-2">
                      <strong>{{ t.public_protocol }} — {{ t.subject }}</strong>
                      <span class="rounded bg-white border border-black/10 px-2 py-0.5">{{ t.status }}</span>
                    </div>
                    @for (m of t.messages; track m.id) {
                      <p class="m-0 text-neutral-700">
                        <strong>{{ m.actor_type }}:</strong> {{ m.body }}
                      </p>
                    }
                  </li>
                }
              </ul>
            } @else {
              <p class="text-neutral-500 m-0">Nenhum ticket aberto para este pedido.</p>
            }

            <div class="space-y-2 border-t border-black/10 pt-3">
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                <select
                  aria-label="Categoria do atendimento"
                  class="rounded border border-black/20 bg-white px-2 py-1.5"
                  [(ngModel)]="ticketCategory"
                >
                  <option value="ADDRESS_CORRECTION">Correção de endereço</option>
                  <option value="DELIVERY_ISSUE">Problema na entrega</option>
                  <option value="AGENCY_PICKUP">Retirada em agência</option>
                  <option value="CANCELLATION_RETURN">Cancelamento / devolução</option>
                  <option value="OTHER">Outro assunto</option>
                </select>
                <input
                  type="text"
                  data-testid="ticket-subject-input"
                  placeholder="Assunto"
                  class="rounded border border-black/20 px-2.5 py-1.5"
                  [(ngModel)]="ticketSubject"
                />
              </div>
              <textarea
                rows="2"
                data-testid="ticket-message-input"
                placeholder="Descreva sua dúvida ou pendência..."
                class="w-full rounded border border-black/20 p-2"
                [(ngModel)]="ticketMessage"
              ></textarea>
              <button
                mat-flat-button
                type="button"
                data-testid="submit-ticket-btn"
                [disabled]="busy() || !ticketSubject.trim() || !ticketMessage.trim()"
                (click)="submitTicket(o.id)"
              >
                Abrir ticket de atendimento
              </button>
            </div>
          </section>
        }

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
  private readonly destroyRef = inject(DestroyRef);
  private readonly ordersService = inject(OrdersService);
  private readonly cartService = inject(CartService);
  private readonly redirectExternal = inject(EXTERNAL_REDIRECTOR);

  protected readonly order = signal<OrderDetailDto | null>(null);
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly actionMessage = signal<string | null>(null);
  protected readonly actionError = signal<string | null>(null);
  protected readonly showCancelForm = signal(false);
  protected readonly showSupportPanel = signal(false);
  protected readonly tickets = signal<CustomerSupportTicketDto[]>([]);
  private currentOrderId = '';

  protected cancelReason = '';
  protected ticketCategory = 'DELIVERY_ISSUE';
  protected ticketSubject = '';
  protected ticketMessage = '';

  protected readonly formatPrice = formatBrl;

  protected readonly statusBadge = computed(() =>
    orderStatusLabel(this.order()?.status ?? 'PENDING_PAYMENT'),
  );

  ngOnInit(): void {
    if (this.route.snapshot.queryParamMap.get('open_reservation') === '1') {
      this.actionMessage.set(
        'Você já possui uma reserva em aberto para este pedido. Conclua o pagamento abaixo antes de iniciar uma nova compra.',
      );
    }
    this.route.paramMap
      .pipe(
        map((params) => params.get('id') ?? ''),
        distinctUntilChanged(),
        takeUntilDestroyed(this.destroyRef),
      )
      .subscribe((id) => {
        this.currentOrderId = id;
        void this.loadOrder(id);
      });
  }

  protected async loadOrder(id = this.currentOrderId): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    this.showCancelForm.set(false);
    this.showSupportPanel.set(false);
    this.tickets.set([]);
    try {
      const loaded = await this.ordersService.getMyOrder(id);
      if (id === this.currentOrderId) {
        this.order.set(loaded);
      }
    } catch (err) {
      if (id === this.currentOrderId) {
        this.errorMessage.set(extractProblemDetail(err));
      }
    } finally {
      if (id === this.currentOrderId) {
        this.loading.set(false);
      }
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

  protected async submitCancellationRequest(order: OrderDetailDto): Promise<void> {
    this.busy.set(true);
    this.actionMessage.set(null);
    this.actionError.set(null);
    try {
      const resp = await this.ordersService.requestCancellation(order.id, this.cancelReason.trim());
      this.cancelReason = '';
      this.showCancelForm.set(false);
      this.actionMessage.set(resp.message);
      await this.loadOrder();
    } catch (err) {
      this.actionError.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }

  protected async toggleSupportPanel(orderId: string): Promise<void> {
    const next = !this.showSupportPanel();
    this.showSupportPanel.set(next);
    if (next) {
      try {
        const resp = await this.ordersService.listOrderTickets(orderId);
        this.tickets.set(resp.items);
      } catch (err) {
        this.actionError.set(extractProblemDetail(err));
      }
    }
  }

  protected async submitTicket(orderId: string): Promise<void> {
    this.busy.set(true);
    this.actionMessage.set(null);
    this.actionError.set(null);
    try {
      const created = await this.ordersService.createOrderTicket(orderId, {
        category: this.ticketCategory,
        subject: this.ticketSubject.trim(),
        message: this.ticketMessage.trim(),
      });
      this.ticketSubject = '';
      this.ticketMessage = '';
      this.tickets.update((list) => [created, ...list]);
      this.actionMessage.set(`Atendimento ${created.public_protocol} aberto com sucesso.`);
    } catch (err) {
      this.actionError.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }
}
