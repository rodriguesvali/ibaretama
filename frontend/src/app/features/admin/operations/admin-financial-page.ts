import { Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { extractProblemDetail, formatBrl } from '../../../shared/format-brl';
import { FinancialOrderLineDto, FinancialSummaryReportDto } from './admin-operations.models';
import { AdminOperationsService } from './admin-operations.service';

@Component({
  selector: 'app-admin-financial-page',
  imports: [FormsModule, MatButtonModule],
  template: `
    <section class="space-y-6">
      <header class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-2xl font-semibold m-0">Financeiro Operacional (ADMIN)</h1>
          <p class="text-sm text-neutral-600 m-0 mt-1">
            Conciliação operacional por pedido (LOG-09). Custo ausente nunca é assumido como zero;
            aprovação não implica saldo liquidado.
          </p>
        </div>

        <div class="flex flex-wrap gap-2">
          <button mat-stroked-button type="button" (click)="loadReport()">Atualizar</button>
          <a
            mat-flat-button
            href="/api/v1/admin/financial/export.csv"
            data-testid="export-financial-csv-link"
          >
            Exportar CSV restrito
          </a>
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

      @if (summary(); as s) {
        <div class="grid grid-cols-2 md:grid-cols-4 gap-3">
          <article class="rounded-lg border border-black/10 bg-white p-3.5">
            <div class="text-xs text-neutral-600">Capturado (pagos)</div>
            <div class="text-lg font-semibold text-emerald-950">{{ formatPrice(s.captured_total) }}</div>
            <div class="text-[11px] text-neutral-500">Produtos {{ formatPrice(s.gross_products_total) }} + Frete {{ formatPrice(s.shipping_charged_total) }}</div>
          </article>
          <article class="rounded-lg border border-black/10 bg-white p-3.5">
            <div class="text-xs text-neutral-600">Receita líquida</div>
            <div class="text-lg font-semibold text-emerald-950">{{ formatPrice(s.net_revenue_total) }}</div>
            <div class="text-[11px] text-neutral-500">Taxas {{ formatPrice(s.gateway_fees_total) }} · Estornos {{ formatPrice(s.confirmed_refunds_total) }}</div>
          </article>
          <article class="rounded-lg border border-black/10 bg-white p-3.5">
            <div class="text-xs text-neutral-600">Diferença de frete</div>
            <div class="text-lg font-semibold">{{ formatPrice(s.shipping_difference_total) }}</div>
            <div class="text-[11px] text-neutral-500">Etiquetas reais: {{ formatPrice(s.actual_label_cost_total) }}</div>
          </article>
          <article class="rounded-lg border border-black/10 bg-white p-3.5">
            <div class="text-xs text-neutral-600">Margem (custo completo)</div>
            <div class="text-lg font-semibold" data-testid="summary-margin-value">
              {{ s.margin_on_complete_cost_orders ? formatPrice(s.margin_on_complete_cost_orders) : 'Custo desconhecido' }}
            </div>
            <div class="text-[11px] text-neutral-500">
              Completos: {{ s.orders_with_complete_cost_count }} · Sem custo: {{ s.orders_with_unknown_cost_count }}
            </div>
          </article>
        </div>

        @if (s.orders_with_unknown_cost_count > 0) {
          <div
            role="note"
            data-testid="unknown-cost-warning"
            class="rounded border border-amber-300 bg-amber-50 p-3 text-xs text-amber-950"
          >
            {{ s.orders_with_unknown_cost_count }} pedido(s) possuem itens sem custo unitário cadastrado.
            A margem operacional desses pedidos permanece explicitamente desconhecida (nunca assumida como R$ 0,00).
          </div>
        }
      }

      <div class="space-y-3">
        @for (line of lines(); track line.order_id) {
          <article
            data-testid="financial-order-line"
            class="rounded-lg border border-black/10 bg-white p-4 text-xs space-y-2"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <strong class="text-sm">{{ line.public_number }} ({{ line.order_status }})</strong>
              <span class="rounded bg-neutral-100 px-2 py-0.5 font-medium">{{ line.settlement_status }}</span>
            </div>

            <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-neutral-700">
              <div>Capturado: <strong>{{ formatPrice(line.captured_amount) }}</strong></div>
              <div>Taxa gateway: <strong>{{ formatPrice(line.gateway_fee_amount) }}</strong></div>
              <div>Estornos: <strong>{{ formatPrice(line.confirmed_refunds_amount) }}</strong></div>
              <div>Líquido: <strong>{{ formatPrice(line.net_revenue_amount) }}</strong></div>
              <div>
                Etiqueta real:
                <strong>{{ line.actual_label_cost_amount ? formatPrice(line.actual_label_cost_amount) : 'Pendente' }}</strong>
              </div>
              <div>
                Dif. frete:
                <strong>{{ line.shipping_difference_amount ? formatPrice(line.shipping_difference_amount) : '—' }}</strong>
              </div>
              <div>
                Custo produtos:
                <strong>{{ line.known_product_cost_amount ? formatPrice(line.known_product_cost_amount) : 'Custo desconhecido' }}</strong>
              </div>
              <div>
                Margem:
                <strong data-testid="line-margin-value">
                  {{ line.operational_margin_amount ? formatPrice(line.operational_margin_amount) : 'Custo desconhecido' }}
                </strong>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 pt-2 border-t border-black/5">
              <button
                mat-stroked-button
                type="button"
                (click)="startReconcile(line)"
              >
                Conciliar taxas / extrato
              </button>
              @if (line.reconciliation_reference) {
                <span class="text-neutral-500">Ref: {{ line.reconciliation_reference }}</span>
              }
            </div>

            @if (reconcilingOrderId() === line.order_id) {
              <div class="grid grid-cols-1 sm:grid-cols-4 gap-2 pt-2 bg-neutral-50 p-3 rounded border border-black/10">
                <input
                  type="text"
                  aria-label="Taxa do gateway"
                  placeholder="Taxa gateway (ex: 5.00)"
                  class="rounded border border-black/20 px-2 py-1"
                  [(ngModel)]="recFee"
                />
                <select
                  aria-label="Status de liquidação"
                  class="rounded border border-black/20 px-2 py-1 bg-white"
                  [(ngModel)]="recStatus"
                >
                  <option value="RECEIVABLE">RECEIVABLE</option>
                  <option value="CONFIRMED_SETTLED">CONFIRMED_SETTLED</option>
                  <option value="RECONCILED">RECONCILED</option>
                </select>
                <input
                  type="text"
                  aria-label="Referência do extrato"
                  placeholder="Referência extrato"
                  class="rounded border border-black/20 px-2 py-1"
                  [(ngModel)]="recRef"
                />
                <button
                  mat-flat-button
                  type="button"
                  [disabled]="busy()"
                  (click)="saveReconciliation(line.order_id)"
                >
                  Salvar conciliação
                </button>
              </div>
            }
          </article>
        }
      </div>
    </section>
  `,
})
export class AdminFinancialPage implements OnInit {
  private readonly ops = inject(AdminOperationsService);

  protected readonly summary = signal<FinancialSummaryReportDto | null>(null);
  protected readonly lines = signal<FinancialOrderLineDto[]>([]);
  protected readonly reconcilingOrderId = signal<string | null>(null);
  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly feedbackMessage = signal<string | null>(null);

  protected recFee = '0.00';
  protected recStatus = 'RECONCILED';
  protected recRef = '';

  protected readonly formatPrice = formatBrl;

  async ngOnInit(): Promise<void> {
    await this.loadReport();
  }

  protected async loadReport(): Promise<void> {
    this.errorMessage.set(null);
    try {
      const [sum, ord] = await Promise.all([
        this.ops.getFinancialSummary(),
        this.ops.listFinancialOrders(),
      ]);
      this.summary.set(sum);
      this.lines.set(ord.items);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected startReconcile(line: FinancialOrderLineDto): void {
    this.reconcilingOrderId.set(line.order_id);
    this.recFee = line.gateway_fee_amount;
    this.recStatus = line.settlement_status;
    this.recRef = line.reconciliation_reference ?? '';
  }

  protected async saveReconciliation(orderId: string): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      await this.ops.updateFinancialReconciliation(orderId, {
        gateway_fee_amount: this.recFee.trim(),
        gateway_fee_confirmed: true,
        settlement_status: this.recStatus,
        reconciliation_reference: this.recRef.trim() || null,
      });
      this.reconcilingOrderId.set(null);
      await this.loadReport();
      this.feedbackMessage.set('Conciliação financeira salva e auditada.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }
}
