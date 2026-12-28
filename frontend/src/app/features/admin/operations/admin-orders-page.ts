import { DatePipe } from '@angular/common';
import { Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { AuthService } from '../../../core/auth/auth.service';
import { extractProblemDetail, formatBrl } from '../../../shared/format-brl';
import { orderStatusLabel } from '../../orders/orders.models';
import {
  AdminOrderListItemDto,
  ComplianceDocumentType,
  OrderFulfillmentDetailDto,
  OrderPostSaleSummaryDto,
} from './admin-operations.models';
import { AdminOperationsService } from './admin-operations.service';

@Component({
  selector: 'app-admin-orders-page',
  imports: [DatePipe, FormsModule, MatButtonModule],
  template: `
    <section class="space-y-6">
      <header class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-2xl font-semibold m-0">Pedidos, Expedição e Estornos</h1>
          <p class="text-sm text-neutral-600 m-0 mt-1">
            Envio exclusivo em raiz nua (LOG-01/04/05/10). Documentação obrigatória e saída física
            auditada em transação única.
          </p>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <label class="text-xs font-medium text-neutral-700" for="status-filter">Estado:</label>
          <select
            id="status-filter"
            class="rounded border border-black/20 bg-white px-2.5 py-1.5 text-sm"
            [ngModel]="statusFilter()"
            (ngModelChange)="onFilterChange($event)"
          >
            <option value="ALL">Todos</option>
            <option value="PAID">Pagos (prontos p/ preparo)</option>
            <option value="PREPARING">Em preparo</option>
            <option value="SHIPPED">Enviados</option>
            <option value="DELIVERED">Entregues</option>
            <option value="PENDING_PAYMENT">Aguardando pagamento</option>
            <option value="CANCELLED">Cancelados</option>
          </select>
          <button mat-stroked-button type="button" (click)="loadOrders()">Atualizar</button>
        </div>
      </header>

      @if (feedbackMessage()) {
        <div role="status" class="rounded border border-emerald-300 bg-emerald-50 p-3 text-xs text-emerald-950">
          {{ feedbackMessage() }}
        </div>
      }
      @if (errorMessage()) {
        <div role="alert" class="rounded border border-red-300 bg-red-50 p-3 text-xs text-red-900">
          {{ errorMessage() }}
        </div>
      }

      <div class="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
        <!-- Fila operacional -->
        <div class="lg:col-span-5 space-y-2">
          @if (loading()) {
            <div role="status" aria-busy="true" class="space-y-2">
              <div class="h-20 rounded bg-neutral-200 animate-pulse"></div>
              <div class="h-20 rounded bg-neutral-200 animate-pulse"></div>
            </div>
          } @else if (orders().length === 0) {
            <p class="rounded-lg border border-black/10 bg-white p-4 text-sm text-neutral-600 m-0">
              Nenhum pedido encontrado para o filtro selecionado.
            </p>
          } @else {
            @for (o of orders(); track o.id) {
              <button
                type="button"
                data-testid="admin-order-row"
                class="w-full text-left rounded-lg border p-3.5 transition bg-white hover:border-emerald-700 space-y-1.5"
                [class.border-emerald-800]="selectedOrder()?.id === o.id"
                [class.ring-1]="selectedOrder()?.id === o.id"
                [class.ring-emerald-700]="selectedOrder()?.id === o.id"
                [class.border-black/10]="selectedOrder()?.id !== o.id"
                (click)="selectOrder(o)"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="font-semibold text-sm">{{ o.public_number }}</span>
                  <span class="rounded-full px-2.5 py-0.5 text-[11px] font-medium" [class]="badge(o.status).cssClass">
                    {{ badge(o.status).label }}
                  </span>
                </div>
                <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-neutral-600">
                  <span>{{ o.item_count }} item(ns) · {{ formatPrice(o.total_amount) }}</span>
                  <span>{{ o.created_at | date: 'dd/MM HH:mm' }}</span>
                </div>
                <div class="flex flex-wrap gap-1.5 text-[11px]">
                  @if (o.active_shipment_status) {
                    <span class="rounded bg-sky-50 border border-sky-200 text-sky-900 px-2 py-0.5">
                      Expedição: {{ o.active_shipment_status }}
                    </span>
                  }
                  @if (o.open_blocking_incidents > 0) {
                    <span class="rounded bg-red-100 border border-red-300 text-red-950 px-2 py-0.5 font-medium">
                      {{ o.open_blocking_incidents }} bloqueio(s) aberto(s)
                    </span>
                  }
                </div>
              </button>
            }
          }
        </div>

        <!-- Workspace do pedido selecionado -->
        <div class="lg:col-span-7 space-y-4">
          @if (!selectedOrder()) {
            <div class="rounded-lg border border-dashed border-black/20 bg-white p-6 text-sm text-neutral-600">
              Selecione um pedido na fila para gerenciar conformidade fiscal/fitossanitária (LOG-10),
              preparo em raiz nua, etiqueta Melhor Envio, rastreamento e estornos (COM-09).
            </div>
          } @else if (selectedOrder(); as ord) {
            <div class="rounded-lg border border-black/10 bg-white p-4 space-y-4">
              <div class="flex flex-wrap items-center justify-between gap-2 border-b border-black/10 pb-3">
                <div>
                  <h2 class="text-lg font-semibold m-0">Pedido {{ ord.public_number }}</h2>
                  <p class="text-xs text-neutral-600 m-0">
                    Total {{ formatPrice(ord.total_amount) }} (frete {{ formatPrice(ord.shipping_amount) }})
                  </p>
                </div>
                <span class="rounded-full px-3 py-1 text-xs font-medium" [class]="badge(ord.status).cssClass">
                  {{ badge(ord.status).label }}
                </span>
              </div>

              <!-- Documentacao obrigatoria LOG-10 -->
              <section class="space-y-2 border-b border-black/10 pb-4">
                <h3 class="text-sm font-semibold m-0">Documentação obrigatória (LOG-10)</h3>
                @if (fulfillment()?.compliance_documents?.length) {
                  <ul class="list-disc pl-5 m-0 text-xs space-y-1 text-neutral-800">
                    @for (doc of fulfillment()!.compliance_documents; track doc.id) {
                      <li>
                        <strong>{{ doc.document_type }}</strong>: {{ doc.reference_code }}
                        @if (doc.notes) { — {{ doc.notes }} }
                      </li>
                    }
                  </ul>
                } @else {
                  <p class="text-xs text-amber-900 bg-amber-50 border border-amber-200 rounded p-2 m-0">
                    Nenhum documento registrado. A contratação de etiqueta e o despacho ficam bloqueados até registrar documentação obrigatória.
                  </p>
                }

                <div class="grid grid-cols-1 sm:grid-cols-3 gap-2 pt-1">
                  <select
                    aria-label="Tipo de documento"
                    class="rounded border border-black/20 px-2 py-1.5 text-xs bg-white"
                    [(ngModel)]="docType"
                  >
                    <option value="NFE_ACCESS_KEY">Chave NF-e</option>
                    <option value="CONTENT_DECLARATION">Declaração de conteúdo</option>
                    <option value="RENASEM_PROOF">Comprovante RENASEM</option>
                    <option value="PTV_TRANSIT_PERMIT">PTV Trânsito Vegetal</option>
                    <option value="OTHER_COMPLIANCE">Outro documento</option>
                  </select>
                  <input
                    type="text"
                    aria-label="Código ou chave de referência do documento"
                    placeholder="Código / chave de referência"
                    class="rounded border border-black/20 px-2.5 py-1.5 text-xs"
                    [(ngModel)]="docRefCode"
                  />
                  <button
                    mat-stroked-button
                    type="button"
                    [disabled]="busy() || !docRefCode.trim()"
                    (click)="addComplianceDoc(ord.id)"
                  >
                    Registrar documento
                  </button>
                </div>
              </section>

              <!-- Expedicao raiz nua LOG-01 / LOG-04 / LOG-05 -->
              <section class="space-y-3 border-b border-black/10 pb-4">
                <h3 class="text-sm font-semibold m-0">Expedição em raiz nua (LOG-01 / LOG-04 / LOG-05)</h3>

                @if (fulfillment()?.active_shipment; as ship) {
                  <div class="rounded bg-neutral-50 border border-black/10 p-3 text-xs space-y-1.5">
                    <div class="flex flex-wrap justify-between gap-2">
                      <strong>Estado: {{ ship.status }}</strong>
                      <span>{{ ship.carrier }} · {{ ship.service_name }}</span>
                    </div>
                    @if (ship.tracking_code) {
                      <div>Rastreio: <code class="font-mono">{{ ship.tracking_code }}</code></div>
                    }
                    @if (ship.label_url) {
                      <div>
                        <a
                          [href]="ship.label_url"
                          target="_blank"
                          rel="noopener noreferrer"
                          class="text-emerald-800 underline font-medium"
                        >
                          Abrir/reimprimir etiqueta PDF
                        </a>
                      </div>
                    }
                    <div class="flex flex-wrap gap-2 pt-2">
                      @if (ship.status === 'PREPARING' || ship.status === 'LABEL_PENDING' || ship.status === 'LABEL_READY') {
                        <button mat-flat-button type="button" [disabled]="busy()" (click)="purchaseLabel(ship.id)">
                          {{ ship.label_url ? 'Reimprimir etiqueta' : 'Contratar etiqueta Melhor Envio' }}
                        </button>
                      }
                      @if (ship.status === 'SHIPPED') {
                        <button mat-stroked-button type="button" [disabled]="busy()" (click)="syncTracking(ship.id)">
                          Sincronizar rastreio
                        </button>
                      }
                    </div>
                  </div>

                  @if (ship.status === 'LABEL_READY') {
                    <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                      <input
                        type="text"
                        aria-label="Código de rastreio"
                        placeholder="Código de rastreio"
                        class="rounded border border-black/20 px-2.5 py-1.5 text-xs"
                        [(ngModel)]="handoffTracking"
                      />
                      <input
                        type="text"
                        aria-label="Evidência de postagem"
                        placeholder="Evidência de postagem (obrigatória)"
                        class="rounded border border-black/20 px-2.5 py-1.5 text-xs"
                        [(ngModel)]="handoffEvidence"
                      />
                      <button
                        mat-flat-button
                        type="button"
                        [disabled]="busy() || !handoffEvidence.trim()"
                        (click)="dispatchShipment(ship.id)"
                      >
                        Confirmar saída física
                      </button>
                    </div>
                  }

                  @if (ship.status === 'SHIPPED') {
                    <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                      <input
                        type="text"
                        aria-label="Evidência confiável de entrega"
                        placeholder="Evidência confiável de entrega"
                        class="sm:col-span-2 rounded border border-black/20 px-2.5 py-1.5 text-xs"
                        [(ngModel)]="deliveryEvidence"
                      />
                      <button
                        mat-flat-button
                        type="button"
                        [disabled]="busy() || !deliveryEvidence.trim()"
                        (click)="deliverShipment(ship.id)"
                      >
                        Confirmar entrega
                      </button>
                    </div>
                  }
                } @else if (ord.status === 'PAID') {
                  <div class="space-y-2 text-xs">
                    <div class="grid grid-cols-2 sm:grid-cols-4 gap-2">
                      <label class="space-y-0.5">
                        <span class="block text-neutral-600">Peso (g)</span>
                        <input type="number" class="w-full rounded border border-black/20 px-2 py-1" [(ngModel)]="prepWeightGrams" />
                      </label>
                      <label class="space-y-0.5">
                        <span class="block text-neutral-600">Comp. (cm)</span>
                        <input type="text" class="w-full rounded border border-black/20 px-2 py-1" [(ngModel)]="prepLengthCm" />
                      </label>
                      <label class="space-y-0.5">
                        <span class="block text-neutral-600">Larg. (cm)</span>
                        <input type="text" class="w-full rounded border border-black/20 px-2 py-1" [(ngModel)]="prepWidthCm" />
                      </label>
                      <label class="space-y-0.5">
                        <span class="block text-neutral-600">Alt. (cm)</span>
                        <input type="text" class="w-full rounded border border-black/20 px-2 py-1" [(ngModel)]="prepHeightCm" />
                      </label>
                    </div>
                    <label class="flex items-center gap-2">
                      <input type="checkbox" [(ngModel)]="prepBareRootInspected" />
                      <span>Sanidade conferida e raízes limpas para envio exclusivamente em raiz nua (LOG-01)</span>
                    </label>
                    <button
                      mat-flat-button
                      type="button"
                      [disabled]="busy() || !prepBareRootInspected"
                      (click)="prepareOrder(ord.id)"
                    >
                      Iniciar preparo do pedido
                    </button>
                  </div>
                } @else {
                  <p class="text-xs text-neutral-500 m-0">Sem expedição ativa para este estado.</p>
                }
              </section>

              <!-- Pos-venda, Cancelamento e Estornos COM-09 (Autorizacao estritamente ADMIN!) -->
              <section class="space-y-3" data-testid="post-sale-section">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <h3 class="text-sm font-semibold m-0">Cancelamento e Estornos (COM-09)</h3>
                  @if (postSale(); as ps) {
                    <span class="text-xs text-neutral-600">
                      Capturado: {{ formatPrice(ps.captured_amount) }} · Saldo estornável:
                      {{ formatPrice(ps.remaining_refundable_amount) }}
                    </span>
                  }
                </div>

                @if (ord.status === 'PAID' || ord.status === 'PREPARING') {
                  <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                    <input
                      type="text"
                      aria-label="Motivo do cancelamento pré-despacho"
                      placeholder="Motivo do cancelamento pré-despacho"
                      class="sm:col-span-2 rounded border border-black/20 px-2.5 py-1.5 text-xs"
                      [(ngModel)]="cancelReason"
                    />
                    <button
                      mat-stroked-button
                      type="button"
                      [disabled]="busy() || !cancelReason.trim()"
                      (click)="cancelPreDispatch(ord.id)"
                    >
                      Cancelar pré-despacho
                    </button>
                  </div>
                }

                @if (postSale()?.refunds?.length) {
                  <ul class="list-none p-0 m-0 space-y-2">
                    @for (rf of postSale()!.refunds; track rf.id) {
                      <li
                        data-testid="refund-item-row"
                        class="rounded border border-black/10 bg-neutral-50 p-3 text-xs space-y-1.5"
                      >
                        <div class="flex flex-wrap justify-between gap-2">
                          <strong>{{ formatPrice(rf.requested_amount) }} — {{ rf.status }}</strong>
                          <span class="text-neutral-600">{{ rf.reason }}</span>
                        </div>
                        @if (rf.provider_refund_id) {
                          <div class="text-emerald-900">Ref. provedor: {{ rf.provider_refund_id }}</div>
                        }
                        @if (rf.last_error) {
                          <div class="text-red-800">Erro/conciliação: {{ rf.last_error }}</div>
                        }

                        <!-- ESTRITO RBAC (COM-09 / ADR-006): MANAGER nunca ve controles de autorizacao/execucao de estorno! -->
                        @if (auth.isAdmin()) {
                          <div class="flex flex-wrap gap-2 pt-1" data-testid="admin-only-refund-controls">
                            @if (rf.status === 'REQUESTED') {
                              <button
                                mat-flat-button
                                type="button"
                                data-testid="authorize-refund-btn"
                                [disabled]="busy()"
                                (click)="authorizeRefund(rf.id)"
                              >
                                Autorizar estorno (ADMIN)
                              </button>
                            }
                            @if (rf.status === 'AUTHORIZED' || rf.status === 'UNKNOWN' || rf.status === 'FAILED') {
                              <button
                                mat-stroked-button
                                type="button"
                                data-testid="execute-refund-btn"
                                [disabled]="busy()"
                                (click)="executeRefund(rf.id)"
                              >
                                {{ rf.status === 'AUTHORIZED' ? 'Executar estorno' : 'Conciliar / reexecutar' }}
                              </button>
                            }
                          </div>
                        } @else if (rf.status === 'REQUESTED') {
                          <p class="m-0 text-amber-900">
                            Aguardando autorização financeira exclusiva de um ADMIN.
                          </p>
                        }
                      </li>
                    }
                  </ul>
                } @else {
                  <p class="text-xs text-neutral-500 m-0">Nenhuma solicitação de estorno registrada.</p>
                }
              </section>
            </div>
          }
        </div>
      </div>
    </section>
  `,
})
export class AdminOrdersPage implements OnInit {
  protected readonly auth = inject(AuthService);
  private readonly ops = inject(AdminOperationsService);

  protected readonly orders = signal<AdminOrderListItemDto[]>([]);
  protected readonly statusFilter = signal('ALL');
  protected readonly selectedOrder = signal<AdminOrderListItemDto | null>(null);
  protected readonly fulfillment = signal<OrderFulfillmentDetailDto | null>(null);
  protected readonly postSale = signal<OrderPostSaleSummaryDto | null>(null);

  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly feedbackMessage = signal<string | null>(null);

  protected docType: ComplianceDocumentType = 'NFE_ACCESS_KEY';
  protected docRefCode = '';
  protected prepWeightGrams = 300;
  protected prepLengthCm = '18.00';
  protected prepWidthCm = '14.00';
  protected prepHeightCm = '10.00';
  protected prepBareRootInspected = false;
  protected handoffTracking = '';
  protected handoffEvidence = '';
  protected deliveryEvidence = '';
  protected cancelReason = '';

  protected readonly formatPrice = formatBrl;
  protected readonly badge = orderStatusLabel;

  async ngOnInit(): Promise<void> {
    await this.loadOrders();
  }

  protected async onFilterChange(status: string): Promise<void> {
    this.statusFilter.set(status);
    await this.loadOrders();
  }

  protected async loadOrders(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const resp = await this.ops.listOrders(this.statusFilter());
      this.orders.set(resp.items);
      const current = this.selectedOrder();
      if (current) {
        const refreshed = resp.items.find((i) => i.id === current.id) ?? null;
        this.selectedOrder.set(refreshed);
        if (refreshed) {
          await this.loadSelectedDetails(refreshed.id);
        }
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }

  protected async selectOrder(order: AdminOrderListItemDto): Promise<void> {
    this.selectedOrder.set(order);
    this.feedbackMessage.set(null);
    this.errorMessage.set(null);
    await this.loadSelectedDetails(order.id);
  }

  private async loadSelectedDetails(orderId: string): Promise<void> {
    try {
      const [fulf, ps] = await Promise.all([
        this.ops.getFulfillment(orderId),
        this.ops.getOrderPostSale(orderId),
      ]);
      this.fulfillment.set(fulf);
      this.postSale.set(ps);
      this.handoffTracking = fulf.active_shipment?.tracking_code ?? '';
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected async addComplianceDoc(orderId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.recordComplianceDocument(orderId, {
        document_type: this.docType,
        reference_code: this.docRefCode.trim(),
      });
      this.docRefCode = '';
      await this.loadSelectedDetails(orderId);
      this.feedbackMessage.set('Documentação obrigatória (LOG-10) registrada com sucesso.');
    });
  }

  protected async prepareOrder(orderId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.prepareShipment(orderId, {
        measured_weight_grams: Number(this.prepWeightGrams),
        measured_length_cm: this.prepLengthCm,
        measured_width_cm: this.prepWidthCm,
        measured_height_cm: this.prepHeightCm,
        bare_root_inspected: this.prepBareRootInspected,
      });
      await this.loadOrders();
      this.feedbackMessage.set('Preparo em raiz nua iniciado.');
    });
  }

  protected async purchaseLabel(shipmentId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.purchaseOrReprintLabel(shipmentId);
      await this.loadOrders();
      this.feedbackMessage.set('Etiqueta gerada/reimpressa com segurança.');
    });
  }

  protected async dispatchShipment(shipmentId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.dispatchShipment(shipmentId, {
        tracking_code: this.handoffTracking.trim() || undefined,
        handoff_evidence: this.handoffEvidence.trim(),
      });
      this.handoffEvidence = '';
      await this.loadOrders();
      this.feedbackMessage.set('Saída física confirmada e baixa única de estoque executada.');
    });
  }

  protected async deliverShipment(shipmentId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.deliverShipment(shipmentId, this.deliveryEvidence.trim());
      this.deliveryEvidence = '';
      await this.loadOrders();
      this.feedbackMessage.set('Entrega confirmada por evidência.');
    });
  }

  protected async syncTracking(shipmentId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.syncShipmentTracking(shipmentId);
      await this.loadOrders();
      this.feedbackMessage.set('Rastreamento sincronizado com a transportadora.');
    });
  }

  protected async cancelPreDispatch(orderId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.cancelOrderPreDispatch(orderId, this.cancelReason.trim(), true);
      this.cancelReason = '';
      await this.loadOrders();
      this.feedbackMessage.set(
        'Pedido cancelado pré-despacho e solicitação de estorno aberta (aguarda autorização ADMIN).',
      );
    });
  }

  protected async authorizeRefund(refundId: string): Promise<void> {
    await this.runAction(async () => {
      await this.ops.authorizeRefund(refundId, 'Autorizado via painel ADMIN');
      const id = this.selectedOrder()?.id;
      if (id) await this.loadSelectedDetails(id);
      this.feedbackMessage.set('Estorno autorizado (ADMIN). Pronto para execução no provedor.');
    });
  }

  protected async executeRefund(refundId: string): Promise<void> {
    await this.runAction(async () => {
      const updated = await this.ops.executeRefund(refundId);
      const id = this.selectedOrder()?.id;
      if (id) await this.loadSelectedDetails(id);
      this.feedbackMessage.set(`Estorno processado — estado atual: ${updated.status}.`);
    });
  }

  private async runAction(fn: () => Promise<void>): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    this.feedbackMessage.set(null);
    try {
      await fn();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }
}
