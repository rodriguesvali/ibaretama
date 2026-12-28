import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { AuthService } from '../../../core/auth/auth.service';
import {
  extractProblemDetail,
  modalityLabel,
  productStatusLabel,
} from '../../../shared/format-brl';
import {
  AdminInventoryBalanceDto,
  AdminManualMovementType,
  CommittedPool,
  InventorySettingsDto,
  RegisterMovementPayload,
  formatPtBrDateTime,
} from '../../inventory/inventory.models';
import { InventoryAdminService } from '../../inventory/inventory.service';
import { AdminInventoryHistory } from './admin-inventory-history';
import { AdminInventoryIncidents } from './admin-inventory-incidents';

export type InventoryTab = 'operations' | 'incidents' | 'history';

@Component({
  selector: 'app-admin-inventory-page',
  imports: [
    FormsModule,
    MatButtonModule,
    AdminInventoryHistory,
    AdminInventoryIncidents,
  ],
  template: `
    <section class="space-y-6">
      <header class="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 class="text-2xl font-semibold m-0">Estoque e Exceções</h1>
          <p class="text-sm text-neutral-600 mt-1 mb-0">
            Saldos reais por SKU, movimentações auditadas, quarentena, déficits comprometidos
            (LOG-06) e transferências entre SKUs livres.
          </p>
        </div>

        <button
          mat-stroked-button
          type="button"
          class="min-h-11"
          (click)="reloadAll()"
          [disabled]="loadingBalances()"
        >
          Atualizar dados
        </button>
      </header>

      <!-- KPI Summary Strip (mobile 2-col -> desktop 4-col) -->
      <div class="grid grid-cols-2 lg:grid-cols-4 gap-3" aria-label="Resumo operacional de estoque">
        <div class="rounded-lg border border-black/10 bg-white p-3">
          <p class="text-xs font-medium text-neutral-600 m-0">SKUs monitorados</p>
          <p class="text-2xl font-semibold tabular-nums mt-1 mb-0">{{ balances().length }}</p>
        </div>

        <div class="rounded-lg border border-black/10 bg-white p-3">
          <p class="text-xs font-medium text-neutral-600 m-0">Unidades disponíveis</p>
          <p class="text-2xl font-semibold tabular-nums text-emerald-800 mt-1 mb-0">
            {{ totalAvailable() }}
          </p>
        </div>

        <div
          class="rounded-lg border p-3"
          [class]="
            totalDeficits() > 0
              ? 'border-red-300 bg-red-50'
              : 'border-black/10 bg-white'
          "
        >
          <p class="text-xs font-medium text-neutral-700 m-0">Déficits comprometidos</p>
          <p
            class="text-2xl font-semibold tabular-nums mt-1 mb-0"
            [class]="totalDeficits() > 0 ? 'text-red-800' : 'text-neutral-900'"
          >
            {{ totalDeficits() }}
          </p>
        </div>

        <div
          class="rounded-lg border p-3"
          [class]="
            totalOpenIncidents() > 0
              ? 'border-amber-300 bg-amber-50'
              : 'border-black/10 bg-white'
          "
        >
          <p class="text-xs font-medium text-neutral-700 m-0">Incidentes abertos</p>
          <p
            class="text-2xl font-semibold tabular-nums mt-1 mb-0"
            [class]="totalOpenIncidents() > 0 ? 'text-amber-900' : 'text-neutral-900'"
          >
            {{ totalOpenIncidents() }}
          </p>
        </div>
      </div>

      <!-- Reservation TTL Setting (DOM-08 — visible to staff, editable strictly by ADMIN) -->
      <section
        aria-labelledby="reservation-ttl-heading"
        class="rounded-lg border border-black/10 bg-white p-4 space-y-3"
      >
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 id="reservation-ttl-heading" class="text-base font-medium m-0">
              Prazo inicial de reserva de checkout (DOM-08)
            </h2>
            <p class="text-xs text-neutral-600 mt-0.5 mb-0">
              @if (settings(); as cfg) {
                Prazo atual:
                <strong class="tabular-nums">{{ cfg.reservation_ttl_minutes }} minutos</strong>
                · atualizado em {{ formatPtBrDateTime(cfg.updated_at) }}
              } @else if (loadingSettings()) {
                Carregando configuração de reserva...
              } @else {
                Configuração indisponível no momento.
              }
            </p>
          </div>

          @if (auth.isAdmin()) {
            <form
              data-testid="reservation-ttl-editor"
              class="flex flex-wrap items-center gap-2"
              (ngSubmit)="saveReservationTtl()"
            >
              <label class="sr-only" for="reservation-ttl-input">
                Prazo inicial de reserva em minutos
              </label>
              <input
                id="reservation-ttl-input"
                type="number"
                name="reservationTtlDraft"
                [(ngModel)]="reservationTtlDraft"
                min="5"
                max="120"
                step="1"
                required
                class="min-h-11 w-24 rounded border border-neutral-300 px-3 py-2 text-sm tabular-nums"
              />
              <span class="text-xs text-neutral-600">min (5–120)</span>
              <button
                mat-flat-button
                type="submit"
                class="min-h-11"
                [disabled]="savingSettings()"
              >
                {{ savingSettings() ? 'Salvando...' : 'Salvar prazo' }}
              </button>
            </form>
          } @else {
            <p
              data-testid="reservation-ttl-readonly"
              class="text-xs text-neutral-600 bg-neutral-100 rounded px-3 py-2 m-0"
            >
              Visualização somente leitura — apenas administradores podem alterar o prazo global.
            </p>
          }
        </div>

        @if (settingsFeedback()) {
          <p
            role="status"
            class="rounded border border-emerald-300 bg-emerald-50 px-3 py-2 text-xs text-emerald-950 m-0"
          >
            {{ settingsFeedback() }}
          </p>
        }

        @if (settingsError()) {
          <p
            role="alert"
            class="rounded border border-red-300 bg-red-50 px-3 py-2 text-xs text-red-900 m-0"
          >
            {{ settingsError() }}
          </p>
        }
      </section>

      <!-- Accessible Mobile-First Tab Bar -->
      <div
        role="tablist"
        aria-label="Seções da gestão de estoque"
        class="flex flex-wrap gap-2 border-b border-black/10 pb-2"
        (keydown)="onTabKeydown($event)"
      >
        <button
          id="inv-tab-operations"
          type="button"
          role="tab"
          aria-controls="inv-panel-operations"
          [attr.aria-selected]="activeTab() === 'operations'"
          [attr.tabindex]="activeTab() === 'operations' ? 0 : -1"
          class="min-h-11 rounded-md px-4 py-2 text-sm font-medium transition-colors"
          [class]="
            activeTab() === 'operations'
              ? 'bg-emerald-900 text-white'
              : 'bg-white border border-black/15 text-neutral-800 hover:bg-neutral-50'
          "
          (click)="activeTab.set('operations')"
        >
          Saldos e Operações
        </button>

        <button
          id="inv-tab-incidents"
          type="button"
          role="tab"
          aria-controls="inv-panel-incidents"
          [attr.aria-selected]="activeTab() === 'incidents'"
          [attr.tabindex]="activeTab() === 'incidents' ? 0 : -1"
          class="min-h-11 rounded-md px-4 py-2 text-sm font-medium transition-colors"
          [class]="
            activeTab() === 'incidents'
              ? 'bg-emerald-900 text-white'
              : 'bg-white border border-black/15 text-neutral-800 hover:bg-neutral-50'
          "
          (click)="activeTab.set('incidents')"
        >
          Incidentes ({{ totalOpenIncidents() }})
        </button>

        <button
          id="inv-tab-history"
          type="button"
          role="tab"
          aria-controls="inv-panel-history"
          [attr.aria-selected]="activeTab() === 'history'"
          [attr.tabindex]="activeTab() === 'history' ? 0 : -1"
          class="min-h-11 rounded-md px-4 py-2 text-sm font-medium transition-colors"
          [class]="
            activeTab() === 'history'
              ? 'bg-emerald-900 text-white'
              : 'bg-white border border-black/15 text-neutral-800 hover:bg-neutral-50'
          "
          (click)="activeTab.set('history')"
        >
          Histórico Imutável
        </button>
      </div>

      @if (activeTab() === 'operations') {
        <!-- Operational Forms: Movement + SKU Transfer -->
        <div
          id="inv-panel-operations"
          role="tabpanel"
          aria-labelledby="inv-tab-operations"
          class="grid grid-cols-1 lg:grid-cols-2 gap-4"
        >
          <!-- Register Movement Form -->
          <section
            aria-labelledby="movement-form-heading"
            class="rounded-lg border border-black/10 bg-white p-4 space-y-4"
          >
            <div>
              <h2 id="movement-form-heading" class="text-lg font-medium m-0">
                Registrar Movimentação
              </h2>
              <p class="text-xs text-neutral-600 mt-1 mb-0">
                Toda movimentação grava histórico imutável e auditoria de negócio.
              </p>
            </div>

            @if (movementFeedback()) {
              <div
                role="status"
                class="rounded-md border border-emerald-300 bg-emerald-50 p-3 text-sm text-emerald-950"
              >
                {{ movementFeedback() }}
              </div>
            }

            @if (movementError()) {
              <div
                role="alert"
                class="rounded-md border border-red-300 bg-red-50 p-3 text-sm text-red-900"
              >
                {{ movementError() }}
              </div>
            }

            <form class="space-y-3" (ngSubmit)="submitMovement()" data-testid="movement-form">
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Produto (SKU avulso)
                <select
                  name="movementProductId"
                  [(ngModel)]="movementProductId"
                  required
                  class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                >
                  <option value="">Selecione um produto...</option>
                  @for (item of balances(); track item.product_id) {
                    <option [value]="item.product_id">
                      {{ item.sku }} — {{ item.commercial_name }} ({{ modalityLabel(item.modality) }} · disp. {{ item.available_qty }})
                    </option>
                  }
                </select>
              </label>

              <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Tipo de movimentação
                  <select
                    name="movementType"
                    [(ngModel)]="movementType"
                    required
                    class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                  >
                    <option value="RESTOCK">Reposição (RESTOCK)</option>
                    <option value="LOSS">Perda livre (LOSS)</option>
                    <option value="RETURN">Retorno comercializável (RETURN)</option>
                    <option value="ADJUSTMENT_IN">Ajuste positivo (ADJUSTMENT_IN)</option>
                    <option value="ADJUSTMENT_OUT">Ajuste negativo (ADJUSTMENT_OUT)</option>
                    <option value="QUARANTINE_OUT">Enviar para quarentena</option>
                    <option value="COMMITTED_LOSS">Perda comprometida (LOG-06)</option>
                  </select>
                </label>

                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Quantidade
                  <input
                    type="number"
                    name="movementQuantity"
                    [(ngModel)]="movementQuantity"
                    min="1"
                    step="1"
                    required
                    class="min-h-11 rounded border border-neutral-300 px-3 py-2 text-sm tabular-nums"
                  />
                </label>
              </div>

              @if (selectedMovementProduct()?.modality === 'UNIQUE' && movementType === 'RESTOCK') {
                <p
                  role="note"
                  class="rounded border border-amber-300 bg-amber-50 px-3 py-2 text-xs text-amber-950 m-0"
                >
                  Atenção (DOM-07): produtos de modalidade Exemplar Único não aceitam reposição com
                  outro exemplar.
                </p>
              }

              @if (movementType === 'COMMITTED_LOSS') {
                <div class="rounded-md border border-red-200 bg-red-50/70 p-3 space-y-3">
                  <p class="text-xs font-medium text-red-900 m-0">
                    Perda de unidade comprometida (LOG-06): gera déficit explícito e ocorrência
                    bloqueante sem criar saldo disponível fictício.
                  </p>

                  <label class="flex flex-col gap-1 text-xs font-medium text-neutral-800">
                    Origem comprometida
                    <select
                      name="committedPool"
                      [(ngModel)]="committedPool"
                      class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                    >
                      <option value="RESERVED">Unidade reservada (RESERVED)</option>
                      <option value="SOLD">Unidade vendida (SOLD)</option>
                    </select>
                  </label>

                  <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    <label class="flex flex-col gap-1 text-xs font-medium text-neutral-800">
                      ID da reserva (opcional, UUID)
                      <input
                        type="text"
                        name="committedReservationId"
                        [(ngModel)]="committedReservationId"
                        placeholder="Opcional"
                        class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-xs font-mono"
                      />
                    </label>

                    <label class="flex flex-col gap-1 text-xs font-medium text-neutral-800">
                      ID do pedido (opcional, UUID)
                      <input
                        type="text"
                        name="committedOrderId"
                        [(ngModel)]="committedOrderId"
                        placeholder="Opcional"
                        class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-xs font-mono"
                      />
                    </label>
                  </div>
                </div>
              }

              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Motivo operacional (obrigatório)
                <input
                  type="text"
                  name="movementReason"
                  [(ngModel)]="movementReason"
                  required
                  placeholder="Ex.: Reposição lote estufa B, fungo observado na triagem..."
                  class="min-h-11 rounded border border-neutral-300 px-3 py-2 text-sm"
                />
              </label>

              <div class="flex justify-end">
                <button
                  mat-flat-button
                  type="submit"
                  class="min-h-11"
                  [disabled]="submittingMovement()"
                >
                  {{ submittingMovement() ? 'Registrando...' : 'Registrar movimentação' }}
                </button>
              </div>
            </form>
          </section>

          <!-- Transfer Between SKUs Form -->
          <section
            aria-labelledby="transfer-form-heading"
            class="rounded-lg border border-black/10 bg-white p-4 space-y-4"
          >
            <div>
              <h2 id="transfer-form-heading" class="text-lg font-medium m-0">
                Transferência entre SKUs livres
              </h2>
              <p class="text-xs text-neutral-600 mt-1 mb-0">
                Operação atômica que registra saída e entrada correlacionadas pelo mesmo ID,
                movendo apenas saldo disponível livre.
              </p>
            </div>

            @if (transferFeedback()) {
              <div
                role="status"
                class="rounded-md border border-emerald-300 bg-emerald-50 p-3 text-sm text-emerald-950"
              >
                {{ transferFeedback() }}
              </div>
            }

            @if (transferError()) {
              <div
                role="alert"
                class="rounded-md border border-red-300 bg-red-50 p-3 text-sm text-red-900"
              >
                {{ transferError() }}
              </div>
            }

            <form class="space-y-3" (ngSubmit)="submitTransfer()" data-testid="transfer-form">
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                SKU de origem
                <select
                  name="transferSourceId"
                  [(ngModel)]="transferSourceId"
                  required
                  class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                >
                  <option value="">Selecione a origem...</option>
                  @for (item of balances(); track item.product_id) {
                    <option [value]="item.product_id">
                      {{ item.sku }} — {{ item.commercial_name }} (disp. {{ item.available_qty }})
                    </option>
                  }
                </select>
              </label>

              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                SKU de destino
                <select
                  name="transferTargetId"
                  [(ngModel)]="transferTargetId"
                  required
                  class="min-h-11 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
                >
                  <option value="">Selecione o destino...</option>
                  @for (item of balances(); track item.product_id) {
                    <option [value]="item.product_id">
                      {{ item.sku }} — {{ item.commercial_name }} ({{ modalityLabel(item.modality) }})
                    </option>
                  }
                </select>
              </label>

              <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Quantidade
                  <input
                    type="number"
                    name="transferQuantity"
                    [(ngModel)]="transferQuantity"
                    min="1"
                    step="1"
                    required
                    class="min-h-11 rounded border border-neutral-300 px-3 py-2 text-sm tabular-nums"
                  />
                </label>

                <label class="sm:col-span-2 flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Motivo da transferência (obrigatório)
                  <input
                    type="text"
                    name="transferReason"
                    [(ngModel)]="transferReason"
                    required
                    placeholder="Ex.: Reclassificação de pote 6 para pote 11"
                    class="min-h-11 rounded border border-neutral-300 px-3 py-2 text-sm"
                  />
                </label>
              </div>

              <div class="flex justify-end">
                <button
                  mat-flat-button
                  type="submit"
                  class="min-h-11"
                  [disabled]="submittingTransfer()"
                >
                  {{ submittingTransfer() ? 'Transferindo...' : 'Transferir saldo livre' }}
                </button>
              </div>
            </form>
          </section>
        </div>

        <!-- Real-Time Balances List -->
        <section aria-labelledby="balances-heading" class="space-y-3">
          <div class="flex flex-wrap items-end justify-between gap-3">
            <h2 id="balances-heading" class="text-lg font-medium m-0">Saldos por SKU</h2>

            <form class="flex flex-wrap gap-2 w-full sm:w-auto" (ngSubmit)="loadBalances()">
              <label class="sr-only" for="balance-search">Buscar SKU ou produto</label>
              <input
                id="balance-search"
                type="search"
                name="balanceQuery"
                [(ngModel)]="balanceQuery"
                placeholder="Buscar nome ou SKU..."
                class="min-h-11 flex-1 sm:w-64 rounded border border-neutral-300 bg-white px-3 py-2 text-sm"
              />
              <button mat-stroked-button type="submit" class="min-h-11">Filtrar</button>
            </form>
          </div>

          @if (loadingBalances()) {
            <div role="status" aria-busy="true" class="grid grid-cols-1 md:grid-cols-2 gap-3">
              @for (item of [1, 2, 3, 4]; track item) {
                <div class="h-32 rounded-lg bg-neutral-200 animate-pulse"></div>
              }
            </div>
          } @else if (balancesError()) {
            <div
              role="alert"
              class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
            >
              <p class="m-0">{{ balancesError() }}</p>
              <button mat-stroked-button type="button" (click)="loadBalances()">
                Tentar novamente
              </button>
            </div>
          } @else if (balances().length === 0) {
            <div
              role="status"
              class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center"
            >
              <p class="text-sm font-medium m-0">Nenhum SKU encontrado.</p>
              <p class="text-xs text-neutral-600 mt-1 mb-0">
                Cadastre produtos avulsos e faça a entrada inicial em Produtos para operar estoque.
              </p>
            </div>
          } @else {
            <ul role="list" class="list-none p-0 m-0 grid grid-cols-1 md:grid-cols-2 gap-3">
              @for (item of balances(); track item.product_id) {
                <li
                  class="rounded-lg border bg-white p-4 space-y-3"
                  [class]="
                    item.balances.reserved_deficit > 0 || item.balances.sold_deficit > 0
                      ? 'border-red-400'
                      : 'border-black/10'
                  "
                >
                  <div class="flex items-start justify-between gap-2">
                    <div class="min-w-0">
                      <p class="text-sm font-semibold m-0 truncate">{{ item.commercial_name }}</p>
                      <p class="text-xs text-neutral-600 font-mono m-0">{{ item.sku }}</p>
                    </div>

                    <div class="flex flex-wrap gap-1 justify-end">
                      <span
                        class="rounded bg-neutral-100 px-2 py-0.5 text-xs font-medium text-neutral-800"
                      >
                        {{ modalityLabel(item.modality) }}
                      </span>
                      <span
                        class="rounded bg-neutral-100 px-2 py-0.5 text-xs font-medium text-neutral-700"
                      >
                        {{ productStatusLabel(item.status) }}
                      </span>
                    </div>
                  </div>

                  <dl class="grid grid-cols-4 gap-2 m-0 text-center">
                    <div class="rounded bg-emerald-50 p-2">
                      <dt class="text-[11px] text-emerald-900">Disponível</dt>
                      <dd class="m-0 text-base font-semibold tabular-nums text-emerald-900">
                        {{ item.available_qty }}
                      </dd>
                    </div>
                    <div class="rounded bg-neutral-50 p-2">
                      <dt class="text-[11px] text-neutral-600">Físico</dt>
                      <dd class="m-0 text-base font-semibold tabular-nums">
                        {{ item.balances.physical }}
                      </dd>
                    </div>
                    <div class="rounded bg-neutral-50 p-2">
                      <dt class="text-[11px] text-neutral-600">Reservado</dt>
                      <dd class="m-0 text-base font-semibold tabular-nums">
                        {{ item.balances.reserved }}
                      </dd>
                    </div>
                    <div class="rounded bg-neutral-50 p-2">
                      <dt class="text-[11px] text-neutral-600">Vendido</dt>
                      <dd class="m-0 text-base font-semibold tabular-nums">
                        {{ item.balances.sold }}
                      </dd>
                    </div>
                  </dl>

                  @if (
                    item.balances.reserved_deficit > 0 ||
                    item.balances.sold_deficit > 0 ||
                    item.open_incidents_count > 0
                  ) {
                    <div
                      class="rounded border border-red-200 bg-red-50 px-3 py-2 text-xs text-red-900 flex flex-wrap items-center justify-between gap-2"
                    >
                      <span>
                        @if (item.balances.reserved_deficit > 0 || item.balances.sold_deficit > 0) {
                          <strong>Déficit comprometido:</strong>
                          {{ item.balances.reserved_deficit }} reservado(s) ·
                          {{ item.balances.sold_deficit }} vendido(s)
                        } @else {
                          {{ item.open_incidents_count }} incidente(s) aberto(s)
                        }
                      </span>

                      <button
                        type="button"
                        class="underline font-medium text-red-900"
                        (click)="activeTab.set('incidents')"
                      >
                        Ver incidentes
                      </button>
                    </div>
                  }

                  <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
                    @if (!item.has_initial_entry) {
                      <span class="text-xs text-amber-800">Sem entrada inicial</span>
                    } @else {
                      <span class="text-xs text-neutral-500">Entrada inicial OK</span>
                    }

                    <button
                      mat-stroked-button
                      type="button"
                      class="min-h-10"
                      (click)="selectForMovement(item.product_id)"
                    >
                      Movimentar
                    </button>
                  </div>
                </li>
              }
            </ul>
          }
        </section>
      }

      @if (activeTab() === 'incidents') {
        <div id="inv-panel-incidents" role="tabpanel" aria-labelledby="inv-tab-incidents">
          <app-admin-inventory-incidents
            [balances]="balances()"
            [refreshToken]="childRefreshToken()"
            (incidentResolved)="onIncidentResolved()"
          />
        </div>
      }

      @if (activeTab() === 'history') {
        <div id="inv-panel-history" role="tabpanel" aria-labelledby="inv-tab-history">
          <app-admin-inventory-history
            [products]="balances()"
            [refreshToken]="childRefreshToken()"
          />
        </div>
      }
    </section>
  `,
})
export class AdminInventoryPage implements OnInit {
  protected readonly auth = inject(AuthService);
  private readonly inventoryService = inject(InventoryAdminService);

  protected readonly modalityLabel = modalityLabel;
  protected readonly productStatusLabel = productStatusLabel;
  protected readonly formatPtBrDateTime = formatPtBrDateTime;

  protected readonly activeTab = signal<InventoryTab>('operations');
  protected readonly childRefreshToken = signal(0);

  protected onTabKeydown(event: KeyboardEvent): void {
    const order: InventoryTab[] = ['operations', 'incidents', 'history'];
    const idx = order.indexOf(this.activeTab());
    let nextIdx = -1;
    if (event.key === 'ArrowRight') nextIdx = (idx + 1) % order.length;
    else if (event.key === 'ArrowLeft') nextIdx = (idx - 1 + order.length) % order.length;
    else if (event.key === 'Home') nextIdx = 0;
    else if (event.key === 'End') nextIdx = order.length - 1;
    if (nextIdx === -1) return;
    event.preventDefault();
    const nextTab = order[nextIdx];
    this.activeTab.set(nextTab);
    const btn = document.getElementById(`inv-tab-${nextTab}`);
    btn?.focus();
  }

  protected readonly settings = signal<InventorySettingsDto | null>(null);
  protected readonly loadingSettings = signal(false);
  protected readonly savingSettings = signal(false);
  protected readonly settingsFeedback = signal<string | null>(null);
  protected readonly settingsError = signal<string | null>(null);
  protected reservationTtlDraft = 30;

  protected readonly balances = signal<AdminInventoryBalanceDto[]>([]);
  protected readonly loadingBalances = signal(false);
  protected readonly balancesError = signal<string | null>(null);
  protected balanceQuery = '';

  protected readonly totalAvailable = computed(() =>
    this.balances().reduce((sum, item) => sum + item.available_qty, 0),
  );
  protected readonly totalDeficits = computed(() =>
    this.balances().reduce(
      (sum, item) => sum + item.balances.reserved_deficit + item.balances.sold_deficit,
      0,
    ),
  );
  protected readonly totalOpenIncidents = computed(() =>
    this.balances().reduce((sum, item) => sum + item.open_incidents_count, 0),
  );

  // Movement form state
  protected movementProductId = '';
  protected movementType: AdminManualMovementType = 'RESTOCK';
  protected movementQuantity = 1;
  protected movementReason = '';
  protected committedPool: CommittedPool = 'RESERVED';
  protected committedReservationId = '';
  protected committedOrderId = '';
  protected readonly submittingMovement = signal(false);
  protected readonly movementFeedback = signal<string | null>(null);
  protected readonly movementError = signal<string | null>(null);

  // Transfer form state
  protected transferSourceId = '';
  protected transferTargetId = '';
  protected transferQuantity = 1;
  protected transferReason = '';
  protected readonly submittingTransfer = signal(false);
  protected readonly transferFeedback = signal<string | null>(null);
  protected readonly transferError = signal<string | null>(null);

  async ngOnInit(): Promise<void> {
    await Promise.all([this.loadBalances(), this.loadSettings()]);
  }

  protected selectedMovementProduct(): AdminInventoryBalanceDto | undefined {
    return this.balances().find((item) => item.product_id === this.movementProductId);
  }

  protected selectForMovement(productId: string): void {
    this.movementProductId = productId;
    this.movementFeedback.set(null);
    this.movementError.set(null);
  }

  protected async reloadAll(): Promise<void> {
    await Promise.all([this.loadBalances(), this.loadSettings()]);
    this.childRefreshToken.update((v) => v + 1);
  }

  protected async onIncidentResolved(): Promise<void> {
    await this.loadBalances();
    this.childRefreshToken.update((v) => v + 1);
  }

  protected async loadSettings(): Promise<void> {
    this.loadingSettings.set(true);
    this.settingsError.set(null);
    try {
      const cfg = await this.inventoryService.getSettings();
      this.settings.set(cfg);
      this.reservationTtlDraft = cfg.reservation_ttl_minutes;
    } catch (error) {
      this.settingsError.set(
        extractProblemDetail(error, 'Não foi possível carregar o prazo de reserva.'),
      );
    } finally {
      this.loadingSettings.set(false);
    }
  }

  protected async saveReservationTtl(): Promise<void> {
    if (!this.auth.isAdmin()) {
      return;
    }
    this.settingsFeedback.set(null);
    this.settingsError.set(null);

    this.savingSettings.set(true);
    try {
      const updated = await this.inventoryService.updateSettings(
        Number(this.reservationTtlDraft),
      );
      this.settings.set(updated);
      this.reservationTtlDraft = updated.reservation_ttl_minutes;
      this.settingsFeedback.set(
        `Prazo inicial de reserva atualizado para ${updated.reservation_ttl_minutes} minutos.`,
      );
    } catch (error) {
      this.settingsError.set(
        extractProblemDetail(error, 'Não foi possível atualizar o prazo de reserva.'),
      );
    } finally {
      this.savingSettings.set(false);
    }
  }

  protected async loadBalances(): Promise<void> {
    this.loadingBalances.set(true);
    this.balancesError.set(null);
    try {
      const items = await this.inventoryService.listBalances(this.balanceQuery);
      this.balances.set(items);
    } catch (error) {
      this.balancesError.set(
        extractProblemDetail(error, 'Não foi possível carregar os saldos de estoque.'),
      );
    } finally {
      this.loadingBalances.set(false);
    }
  }

  protected async submitMovement(): Promise<void> {
    this.movementFeedback.set(null);
    this.movementError.set(null);

    if (!this.movementProductId) {
      this.movementError.set('Selecione um produto antes de registrar a movimentação.');
      return;
    }
    if (!this.movementReason.trim()) {
      this.movementError.set('Informe o motivo operacional da movimentação.');
      return;
    }

    const payload: RegisterMovementPayload = {
      product_id: this.movementProductId,
      movement_type: this.movementType,
      quantity: Number(this.movementQuantity),
      reason: this.movementReason.trim(),
    };

    if (this.movementType === 'COMMITTED_LOSS') {
      payload.committed_pool = this.committedPool;
      if (this.committedReservationId.trim()) {
        payload.reservation_id = this.committedReservationId.trim();
      }
      if (this.committedOrderId.trim()) {
        payload.order_id = this.committedOrderId.trim();
      }
    }

    this.submittingMovement.set(true);
    try {
      const outcome = await this.inventoryService.registerMovement(payload);
      this.movementReason = '';
      this.committedReservationId = '';
      this.committedOrderId = '';
      this.movementFeedback.set(
        `Movimentação registrada (disponível atual: ${outcome.available_qty}, físico: ${outcome.balances.physical}).`,
      );
      await this.loadBalances();
      this.childRefreshToken.update((v) => v + 1);
    } catch (error) {
      this.movementError.set(
        extractProblemDetail(error, 'Não foi possível registrar a movimentação.'),
      );
    } finally {
      this.submittingMovement.set(false);
    }
  }

  protected async submitTransfer(): Promise<void> {
    this.transferFeedback.set(null);
    this.transferError.set(null);

    if (!this.transferSourceId || !this.transferTargetId) {
      this.transferError.set('Selecione os SKUs de origem e destino.');
      return;
    }
    if (this.transferSourceId === this.transferTargetId) {
      this.transferError.set('Os SKUs de origem e destino devem ser diferentes.');
      return;
    }
    if (!this.transferReason.trim()) {
      this.transferError.set('Informe o motivo operacional da transferência.');
      return;
    }

    this.submittingTransfer.set(true);
    try {
      const result = await this.inventoryService.transferBetweenSkus({
        source_product_id: this.transferSourceId,
        target_product_id: this.transferTargetId,
        quantity: Number(this.transferQuantity),
        reason: this.transferReason.trim(),
      });
      this.transferReason = '';
      this.transferFeedback.set(
        `Transferência concluída (${result.quantity} un.) — correlação ${result.correlation_id.slice(0, 8)}.`,
      );
      await this.loadBalances();
      this.childRefreshToken.update((v) => v + 1);
    } catch (error) {
      this.transferError.set(
        extractProblemDetail(error, 'Não foi possível concluir a transferência entre SKUs.'),
      );
    } finally {
      this.submittingTransfer.set(false);
    }
  }
}
