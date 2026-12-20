import { Component, effect, inject, input, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { extractProblemDetail } from '../../../shared/format-brl';
import {
  AdminInventoryBalanceDto,
  InventoryMovementDto,
  MovementType,
  formatPtBrDateTime,
  movementTypeLabel,
} from '../../inventory/inventory.models';
import { InventoryAdminService } from '../../inventory/inventory.service';

const MOVEMENT_TYPE_OPTIONS: MovementType[] = [
  'INITIAL_ENTRY',
  'RESTOCK',
  'RESERVE',
  'RELEASE',
  'SALE',
  'SHIPMENT',
  'LOSS',
  'RETURN',
  'ADJUSTMENT_IN',
  'ADJUSTMENT_OUT',
  'QUARANTINE_OUT',
  'QUARANTINE_IN',
  'TRANSFER_OUT',
  'TRANSFER_IN',
  'COMMITTED_LOSS',
  'DEFICIT_REALLOCATED',
];

@Component({
  selector: 'app-admin-inventory-history',
  imports: [FormsModule, MatButtonModule],
  template: `
    <section aria-labelledby="history-heading" class="space-y-4">
      <div>
        <h2 id="history-heading" class="text-lg font-medium m-0">
          Histórico Imutável de Movimentações
        </h2>
        <p class="text-xs text-neutral-600 mt-1 mb-0">
          Registro auditável de todas as alterações de saldo, quarentena, déficits e transferências.
        </p>
      </div>

      <form
        class="grid grid-cols-1 sm:grid-cols-3 gap-3 rounded-lg border border-black/10 bg-white p-3"
        (ngSubmit)="applyFilters()"
      >
        <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
          Produto
          <select
            name="historyProductId"
            [(ngModel)]="productFilter"
            (change)="applyFilters()"
            class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
          >
            <option value="">Todos os produtos</option>
            @for (item of products(); track item.product_id) {
              <option [value]="item.product_id">
                {{ item.sku }} — {{ item.commercial_name }}
              </option>
            }
          </select>
        </label>

        <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
          Tipo de movimentação
          <select
            name="historyMovementType"
            [(ngModel)]="typeFilter"
            (change)="applyFilters()"
            class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
          >
            <option value="">Todos os tipos</option>
            @for (opt of movementOptions; track opt) {
              <option [value]="opt">{{ movementTypeLabel(opt) }}</option>
            }
          </select>
        </label>

        <div class="flex items-end justify-end">
          <button mat-stroked-button type="submit" class="min-h-11 w-full sm:w-auto">
            Atualizar histórico
          </button>
        </div>
      </form>

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          @for (item of [1, 2, 3]; track item) {
            <div class="h-24 rounded-lg bg-neutral-200 animate-pulse"></div>
          }
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadMovements()">
            Tentar novamente
          </button>
        </div>
      } @else if (movements().length === 0) {
        <div
          role="status"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center"
        >
          <p class="text-sm font-medium m-0">Nenhuma movimentação encontrada para o filtro atual.</p>
        </div>
      } @else {
        <p class="text-xs text-neutral-600 m-0">
          Exibindo {{ movements().length }} de {{ total() }} registro(s) · página {{ page() }}
        </p>

        <ul role="list" class="list-none p-0 m-0 space-y-3">
          @for (mov of movements(); track mov.id) {
            <li class="rounded-lg border border-black/10 bg-white p-4 space-y-2">
              <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                  <p class="text-sm font-semibold m-0">
                    {{ movementTypeLabel(mov.movement_type) }}
                    <span class="font-mono text-emerald-900">({{ mov.quantity }} un.)</span>
                  </p>
                  <p class="text-xs text-neutral-700 m-0">
                    <span class="font-mono">{{ mov.product_sku }}</span> — {{ mov.product_name }}
                  </p>
                </div>

                <time class="text-xs text-neutral-600 tabular-nums" [attr.datetime]="mov.created_at">
                  {{ formatPtBrDateTime(mov.created_at) }}
                </time>
              </div>

              <div class="grid grid-cols-1 sm:grid-cols-2 gap-2 text-xs bg-neutral-50 rounded p-2">
                <div>
                  <span class="font-medium text-neutral-600">Antes:</span>
                  <span class="tabular-nums">
                    Fís {{ mov.balances_before.physical }} · Res {{ mov.balances_before.reserved }} ·
                    Vend {{ mov.balances_before.sold }}
                    @if (
                      mov.balances_before.reserved_deficit > 0 ||
                      mov.balances_before.sold_deficit > 0
                    ) {
                      · Déf R:{{ mov.balances_before.reserved_deficit }}/V:{{
                        mov.balances_before.sold_deficit
                      }}
                    }
                  </span>
                </div>
                <div>
                  <span class="font-medium text-neutral-600">Depois:</span>
                  <span class="tabular-nums font-medium">
                    Fís {{ mov.balances_after.physical }} · Res {{ mov.balances_after.reserved }} ·
                    Vend {{ mov.balances_after.sold }}
                    @if (
                      mov.balances_after.reserved_deficit > 0 ||
                      mov.balances_after.sold_deficit > 0
                    ) {
                      · Déf R:{{ mov.balances_after.reserved_deficit }}/V:{{
                        mov.balances_after.sold_deficit
                      }}
                    }
                  </span>
                </div>
              </div>

              <p class="text-xs text-neutral-800 m-0">
                <span class="font-medium">Motivo:</span> {{ mov.reason }}
              </p>

              <div class="flex flex-wrap gap-3 text-[11px] text-neutral-500">
                <span>Ator: {{ mov.actor_type }}</span>
                @if (mov.correlation_id) {
                  <span class="font-mono text-indigo-800">
                    Correlação transferência: {{ mov.correlation_id.slice(0, 8) }}
                  </span>
                }
              </div>
            </li>
          }
        </ul>

        <div class="flex items-center justify-between gap-2 pt-2">
          <button
            mat-stroked-button
            type="button"
            class="min-h-11"
            [disabled]="page() <= 1 || loading()"
            (click)="goToPage(page() - 1)"
          >
            Anterior
          </button>

          <span class="text-xs text-neutral-600 tabular-nums">
            Página {{ page() }} de {{ totalPages() }}
          </span>

          <button
            mat-stroked-button
            type="button"
            class="min-h-11"
            [disabled]="page() >= totalPages() || loading()"
            (click)="goToPage(page() + 1)"
          >
            Próxima
          </button>
        </div>
      }
    </section>
  `,
})
export class AdminInventoryHistory {
  private readonly inventoryService = inject(InventoryAdminService);

  readonly products = input.required<AdminInventoryBalanceDto[]>();
  readonly refreshToken = input<number>(0);

  protected readonly movementOptions = MOVEMENT_TYPE_OPTIONS;
  protected readonly movementTypeLabel = movementTypeLabel;
  protected readonly formatPtBrDateTime = formatPtBrDateTime;

  protected readonly movements = signal<InventoryMovementDto[]>([]);
  protected readonly total = signal(0);
  protected readonly page = signal(1);
  protected readonly pageSize = 20;
  protected readonly loading = signal(false);
  protected readonly errorMessage = signal<string | null>(null);

  protected productFilter = '';
  protected typeFilter: MovementType | '' = '';

  constructor() {
    effect(() => {
      this.refreshToken();
      void this.loadMovements();
    });
  }

  protected totalPages(): number {
    return Math.max(1, Math.ceil(this.total() / this.pageSize));
  }

  protected applyFilters(): void {
    this.page.set(1);
    void this.loadMovements();
  }

  protected goToPage(target: number): void {
    this.page.set(Math.max(1, target));
    void this.loadMovements();
  }

  protected async loadMovements(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const response = await this.inventoryService.listMovements({
        product_id: this.productFilter || undefined,
        movement_type: this.typeFilter || undefined,
        page: this.page(),
        page_size: this.pageSize,
      });
      this.movements.set(response.items);
      this.total.set(response.total);
    } catch (error) {
      this.errorMessage.set(
        extractProblemDetail(error, 'Não foi possível carregar o histórico de movimentações.'),
      );
    } finally {
      this.loading.set(false);
    }
  }
}
