import { Component, effect, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { extractProblemDetail, modalityLabel } from '../../../shared/format-brl';
import {
  AdminInventoryBalanceDto,
  QuarantineResolutionAction,
  StockIncidentDto,
  StockIncidentStatus,
  formatPtBrDateTime,
  incidentTypeLabel,
} from '../../inventory/inventory.models';
import { InventoryAdminService } from '../../inventory/inventory.service';

interface IncidentDraft {
  quantity: number;
  note: string;
}

@Component({
  selector: 'app-admin-inventory-incidents',
  imports: [FormsModule, MatButtonModule],
  template: `
    <section aria-labelledby="incidents-heading" class="space-y-4">
      <div class="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 id="incidents-heading" class="text-lg font-medium m-0">
            Incidentes de Quarentena e Déficits Comprometidos (LOG-06)
          </h2>
          <p class="text-xs text-neutral-600 mt-1 mb-0">
            Resolva plantas em quarentena ou realoque saldo disponível para déficits em produtos
            Padrão. Exemplares únicos exigem tratativa direta com o cliente ou estorno.
          </p>
        </div>

        <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
          Status
          <select
            name="incidentStatusFilter"
            [(ngModel)]="statusFilter"
            (change)="loadIncidents()"
            class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
          >
            <option value="OPEN">Abertos</option>
            <option value="RESOLVED">Resolvidos</option>
            <option value="">Todos</option>
          </select>
        </label>
      </div>

      @if (feedbackMessage()) {
        <div
          role="status"
          class="rounded-md border border-emerald-300 bg-emerald-50 p-3 text-sm text-emerald-950"
        >
          {{ feedbackMessage() }}
        </div>
      }

      @if (actionError()) {
        <div
          role="alert"
          class="rounded-md border border-red-300 bg-red-50 p-3 text-sm text-red-900"
        >
          {{ actionError() }}
        </div>
      }

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          @for (item of [1, 2]; track item) {
            <div class="h-28 rounded-lg bg-neutral-200 animate-pulse"></div>
          }
        </div>
      } @else if (loadError()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ loadError() }}</p>
          <button mat-stroked-button type="button" (click)="loadIncidents()">
            Tentar novamente
          </button>
        </div>
      } @else if (incidents().length === 0) {
        <div
          role="status"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center"
        >
          <p class="text-sm font-medium m-0">Nenhum incidente encontrado para o filtro atual.</p>
        </div>
      } @else {
        <ul role="list" class="list-none p-0 m-0 space-y-4">
          @for (inc of incidents(); track inc.id) {
            <li
              class="rounded-lg border bg-white p-4 space-y-3"
              [class]="inc.blocking && inc.status === 'OPEN' ? 'border-red-400' : 'border-black/10'"
              [attr.data-testid]="'incident-card-' + inc.id"
            >
              <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                  <div class="flex flex-wrap items-center gap-2">
                    <span
                      class="rounded px-2 py-0.5 text-xs font-semibold"
                      [class]="
                        inc.incident_type === 'QUARANTINE'
                          ? 'bg-amber-100 text-amber-950'
                          : 'bg-red-100 text-red-950'
                      "
                    >
                      {{ incidentTypeLabel(inc.incident_type) }}
                    </span>

                    @if (inc.blocking && inc.status === 'OPEN') {
                      <span
                        class="rounded bg-red-700 px-2 py-0.5 text-[11px] font-semibold text-white"
                      >
                        BLOQUEANTE
                      </span>
                    }

                    <span class="rounded bg-neutral-100 px-2 py-0.5 text-xs text-neutral-800">
                      {{ modalityLabel(inc.product_modality) }}
                    </span>

                    <span class="rounded bg-neutral-100 px-2 py-0.5 text-xs text-neutral-700">
                      {{ inc.status === 'OPEN' ? 'Aberto' : 'Resolvido' }}
                    </span>
                  </div>

                  <p class="text-sm font-semibold mt-2 mb-0">
                    {{ inc.product_name }}
                    <span class="font-mono text-xs text-neutral-600">({{ inc.product_sku }})</span>
                  </p>
                </div>

                <div class="text-right text-xs text-neutral-600 tabular-nums">
                  <p class="m-0 font-semibold text-neutral-900">
                    Restante: {{ inc.remaining_qty }} / {{ inc.quantity }} un.
                  </p>
                  <time [attr.datetime]="inc.created_at">
                    {{ formatPtBrDateTime(inc.created_at) }}
                  </time>
                </div>
              </div>

              <p class="text-xs text-neutral-800 m-0">
                <span class="font-medium">Motivo:</span> {{ inc.reason }}
              </p>

              @if (inc.resolution_note) {
                <p class="text-xs text-emerald-900 m-0">
                  <span class="font-medium">Última resolução:</span> {{ inc.resolution_note }}
                </p>
              }

              @if (inc.status === 'OPEN') {
                @if (inc.incident_type === 'QUARANTINE') {
                  <div class="rounded-md border border-amber-200 bg-amber-50/70 p-3 space-y-3">
                    <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                      <label class="flex flex-col gap-1 text-xs font-medium text-neutral-800">
                        Quantidade a resolver
                        <input
                          type="number"
                          min="1"
                          [max]="inc.remaining_qty"
                          [ngModel]="draftFor(inc).quantity"
                          (ngModelChange)="updateDraftQuantity(inc, $event)"
                          class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm tabular-nums"
                        />
                      </label>

                      <label
                        class="sm:col-span-2 flex flex-col gap-1 text-xs font-medium text-neutral-800"
                      >
                        Nota de resolução (obrigatória)
                        <input
                          type="text"
                          [ngModel]="draftFor(inc).note"
                          (ngModelChange)="updateDraftNote(inc, $event)"
                          placeholder="Ex.: Planta recuperada e apta / perda definitiva confirmada"
                          class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                        />
                      </label>
                    </div>

                    <div class="flex flex-wrap gap-2 justify-end">
                      <button
                        mat-flat-button
                        type="button"
                        class="min-h-11"
                        data-testid="quarantine-return-btn"
                        [disabled]="busyIncidentId() === inc.id"
                        (click)="resolveQuarantine(inc, 'RETURN_TO_STOCK')"
                      >
                        Retornar ao estoque apto
                      </button>

                      <button
                        mat-stroked-button
                        type="button"
                        class="min-h-11"
                        data-testid="quarantine-loss-btn"
                        [disabled]="busyIncidentId() === inc.id"
                        (click)="resolveQuarantine(inc, 'DECLARE_LOSS')"
                      >
                        Declarar perda definitiva
                      </button>
                    </div>
                  </div>
                } @else if (inc.product_modality === 'UNIQUE') {
                  <!-- LOG-06: UNIQUE deficit NEVER exposes unilateral reallocation button! -->
                  <div
                    data-testid="unique-deficit-guidance"
                    class="rounded-md border border-red-300 bg-red-50 p-3 text-xs text-red-950 space-y-1"
                  >
                    <p class="font-semibold m-0">
                      Realocação automática bloqueada para Exemplar Único (LOG-06)
                    </p>
                    <p class="m-0">
                      Não é permitido substituir unilateralmente um exemplar único por outro.
                      Entre em contato com o cliente ou proceda com o estorno autorizado do pedido
                      correspondente.
                    </p>
                  </div>
                } @else {
                  <!-- STANDARD committed deficit: allows reallocation when available stock exists -->
                  <div class="rounded-md border border-red-200 bg-red-50/60 p-3 space-y-3">
                    <p class="text-xs text-neutral-800 m-0">
                      Saldo disponível atual deste SKU:
                      <strong class="tabular-nums">{{ availableFor(inc.product_id) }} un.</strong>
                      @if (availableFor(inc.product_id) <= 0) {
                        — registre uma reposição de saldo livre antes de realocar.
                      }
                    </p>

                    <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                      <label class="flex flex-col gap-1 text-xs font-medium text-neutral-800">
                        Quantidade a realocar
                        <input
                          type="number"
                          min="1"
                          [max]="inc.remaining_qty"
                          [ngModel]="draftFor(inc).quantity"
                          (ngModelChange)="updateDraftQuantity(inc, $event)"
                          class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm tabular-nums"
                        />
                      </label>

                      <label
                        class="sm:col-span-2 flex flex-col gap-1 text-xs font-medium text-neutral-800"
                      >
                        Nota de realocação (obrigatória)
                        <input
                          type="text"
                          [ngModel]="draftFor(inc).note"
                          (ngModelChange)="updateDraftNote(inc, $event)"
                          placeholder="Ex.: Realocado a partir da reposição do lote estufa A"
                          class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                        />
                      </label>
                    </div>

                    <div class="flex justify-end">
                      <button
                        mat-flat-button
                        type="button"
                        class="min-h-11"
                        data-testid="reallocate-deficit-btn"
                        [disabled]="
                          busyIncidentId() === inc.id || availableFor(inc.product_id) <= 0
                        "
                        (click)="reallocateDeficit(inc)"
                      >
                        Realocar unidade disponível
                      </button>
                    </div>
                  </div>
                }
              }
            </li>
          }
        </ul>
      }
    </section>
  `,
})
export class AdminInventoryIncidents {
  private readonly inventoryService = inject(InventoryAdminService);

  readonly balances = input.required<AdminInventoryBalanceDto[]>();
  readonly refreshToken = input<number>(0);
  readonly incidentResolved = output<void>();

  protected readonly modalityLabel = modalityLabel;
  protected readonly incidentTypeLabel = incidentTypeLabel;
  protected readonly formatPtBrDateTime = formatPtBrDateTime;

  protected statusFilter: StockIncidentStatus | '' = 'OPEN';
  protected readonly incidents = signal<StockIncidentDto[]>([]);
  protected readonly loading = signal(false);
  protected readonly loadError = signal<string | null>(null);
  protected readonly feedbackMessage = signal<string | null>(null);
  protected readonly actionError = signal<string | null>(null);
  protected readonly busyIncidentId = signal<string | null>(null);

  private readonly drafts = new Map<string, IncidentDraft>();

  constructor() {
    effect(() => {
      this.refreshToken();
      void this.loadIncidents();
    });
  }

  protected availableFor(productId: string): number {
    return this.balances().find((b) => b.product_id === productId)?.available_qty ?? 0;
  }

  protected draftFor(inc: StockIncidentDto): IncidentDraft {
    let draft = this.drafts.get(inc.id);
    if (!draft) {
      draft = { quantity: inc.remaining_qty, note: '' };
      this.drafts.set(inc.id, draft);
    }
    return draft;
  }

  protected updateDraftQuantity(inc: StockIncidentDto, value: number | string): void {
    const draft = this.draftFor(inc);
    draft.quantity = Number(value) || 1;
  }

  protected updateDraftNote(inc: StockIncidentDto, value: string): void {
    const draft = this.draftFor(inc);
    draft.note = value;
  }

  protected async loadIncidents(): Promise<void> {
    this.loading.set(true);
    this.loadError.set(null);
    try {
      const items = await this.inventoryService.listIncidents(this.statusFilter);
      this.incidents.set(items);
      for (const inc of items) {
        if (!this.drafts.has(inc.id)) {
          this.drafts.set(inc.id, { quantity: inc.remaining_qty, note: '' });
        }
      }
    } catch (error) {
      this.loadError.set(
        extractProblemDetail(error, 'Não foi possível carregar os incidentes de estoque.'),
      );
    } finally {
      this.loading.set(false);
    }
  }

  protected async resolveQuarantine(
    inc: StockIncidentDto,
    action: QuarantineResolutionAction,
  ): Promise<void> {
    this.feedbackMessage.set(null);
    this.actionError.set(null);

    const draft = this.draftFor(inc);
    if (!draft.note.trim()) {
      this.actionError.set('Informe uma nota de resolução para o incidente de quarentena.');
      return;
    }

    this.busyIncidentId.set(inc.id);
    try {
      await this.inventoryService.resolveQuarantine(inc.id, {
        quantity: Number(draft.quantity),
        action,
        note: draft.note.trim(),
      });
      this.drafts.delete(inc.id);
      this.feedbackMessage.set(
        action === 'RETURN_TO_STOCK'
          ? `Quarentena resolvida: ${draft.quantity} un. retornada(s) ao estoque apto.`
          : `Quarentena resolvida: ${draft.quantity} un. declarada(s) como perda definitiva.`,
      );
      await this.loadIncidents();
      this.incidentResolved.emit();
    } catch (error) {
      this.actionError.set(
        extractProblemDetail(error, 'Não foi possível resolver o incidente de quarentena.'),
      );
    } finally {
      this.busyIncidentId.set(null);
    }
  }

  protected async reallocateDeficit(inc: StockIncidentDto): Promise<void> {
    this.feedbackMessage.set(null);
    this.actionError.set(null);

    const draft = this.draftFor(inc);
    if (!draft.note.trim()) {
      this.actionError.set('Informe uma nota de realocação para o déficit.');
      return;
    }

    this.busyIncidentId.set(inc.id);
    try {
      await this.inventoryService.reallocateDeficit(inc.id, {
        quantity: Number(draft.quantity),
        note: draft.note.trim(),
      });
      this.drafts.delete(inc.id);
      this.feedbackMessage.set(
        `Realocação concluída: ${draft.quantity} un. disponível(is) aplicada(s) ao déficit de ${inc.product_sku}.`,
      );
      await this.loadIncidents();
      this.incidentResolved.emit();
    } catch (error) {
      this.actionError.set(
        extractProblemDetail(error, 'Não foi possível realocar saldo para o déficit.'),
      );
    } finally {
      this.busyIncidentId.set(null);
    }
  }
}
