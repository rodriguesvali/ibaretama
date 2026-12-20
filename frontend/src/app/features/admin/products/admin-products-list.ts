import { Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import {
  extractProblemDetail,
  formatBrl,
  modalityLabel,
  productStatusLabel,
} from '../../../shared/format-brl';
import {
  AdminProductDto,
  ProductModality,
  ProductStatus,
} from '../../catalog/catalog.models';
import { CatalogService } from '../../catalog/catalog.service';

@Component({
  selector: 'app-admin-products-list',
  imports: [RouterLink, FormsModule, MatButtonModule],
  template: `
    <section class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-2xl font-semibold m-0">Produtos</h1>
          <p class="text-sm text-neutral-600 mt-1 mb-0">
            Cadastre plantas avulsas, exemplares únicos e kits, fotos e entrada inicial de estoque.
          </p>
        </div>

        <a mat-flat-button routerLink="/admin/produtos/novo">Novo produto</a>
      </div>

      <form
        class="grid grid-cols-1 sm:grid-cols-3 gap-3 rounded-lg border border-black/10 bg-white p-3"
        (ngSubmit)="loadProducts()"
      >
        <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
          Buscar por nome ou SKU
          <input
            type="search"
            name="q"
            [(ngModel)]="queryText"
            placeholder="Ex.: Echeveria, UNQ-..."
            class="rounded border border-neutral-300 px-3 py-2 text-sm"
          />
        </label>

        <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
          Status
          <select
            name="status"
            [(ngModel)]="statusFilter"
            (change)="loadProducts()"
            class="rounded border border-neutral-300 px-3 py-2 text-sm bg-white"
          >
            <option value="">Todos</option>
            <option value="DRAFT">Rascunho</option>
            <option value="ACTIVE">Ativo</option>
            <option value="INACTIVE">Inativo</option>
            <option value="ARCHIVED">Arquivado</option>
          </select>
        </label>

        <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
          Modalidade
          <select
            name="modality"
            [(ngModel)]="modalityFilter"
            (change)="loadProducts()"
            class="rounded border border-neutral-300 px-3 py-2 text-sm bg-white"
          >
            <option value="">Todas</option>
            <option value="STANDARD">Padrão</option>
            <option value="UNIQUE">Exemplar único</option>
            <option value="KIT">Kit</option>
          </select>
        </label>

        <div class="sm:col-span-3 flex justify-end">
          <button mat-stroked-button type="submit">Filtrar</button>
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
          <button mat-stroked-button type="button" (click)="loadProducts()">
            Tentar novamente
          </button>
        </div>
      } @else if (products().length === 0) {
        <div
          role="status"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-2"
        >
          <p class="text-sm font-medium m-0">Nenhum produto encontrado.</p>
          <p class="text-xs text-neutral-600 m-0">
            Comece cadastrando uma planta avulsa, exemplar único ou kit.
          </p>
        </div>
      } @else {
        <ul role="list" class="list-none p-0 m-0 grid grid-cols-1 md:grid-cols-2 gap-3">
          @for (product of products(); track product.id) {
            <li
              class="rounded-lg border border-black/10 bg-white p-3 flex gap-3 items-start justify-between"
            >
              <div class="flex gap-3 min-w-0">
                @if (primaryThumb(product); as thumb) {
                  <img
                    [src]="thumb"
                    [alt]="product.commercial_name"
                    class="w-16 h-16 rounded object-cover shrink-0 bg-neutral-100"
                    loading="lazy"
                  />
                } @else {
                  <div
                    class="w-16 h-16 rounded bg-neutral-100 border border-neutral-200 flex items-center justify-center text-[11px] text-neutral-500 shrink-0 text-center px-1"
                  >
                    Sem foto
                  </div>
                }

                <div class="min-w-0 space-y-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span
                      class="inline-block rounded px-2 py-0.5 text-xs font-medium bg-emerald-50 text-emerald-900 border border-emerald-200"
                    >
                      {{ statusLabel(product.status) }}
                    </span>
                    <span
                      class="inline-block rounded px-2 py-0.5 text-xs bg-neutral-100 text-neutral-800"
                    >
                      {{ modalityText(product.modality) }}
                    </span>
                  </div>

                  <h2 class="text-base font-medium m-0 truncate">{{ product.commercial_name }}</h2>
                  <p class="text-xs text-neutral-600 m-0">
                    SKU: {{ product.sku }} · Preço: {{ formatPrice(product.effective_price) }}
                  </p>
                  <p class="text-xs text-neutral-700 m-0">
                    @if (product.modality === 'KIT') {
                      Disponível derivado: <strong>{{ product.available_qty }}</strong> kit(s)
                    } @else if (product.stock_balance) {
                      Disponível: <strong>{{ product.available_qty }}</strong>
                      (Físico {{ product.stock_balance.physical }} · Reservado
                      {{ product.stock_balance.reserved }} · Vendido
                      {{ product.stock_balance.sold }})
                    } @else {
                      Sem entrada inicial de estoque (saldo 0)
                    }
                  </p>
                </div>
              </div>

              <a
                mat-stroked-button
                [routerLink]="['/admin/produtos', product.id]"
                class="shrink-0"
              >
                Abrir
              </a>
            </li>
          }
        </ul>
      }
    </section>
  `,
})
export class AdminProductsList implements OnInit {
  private readonly catalogService = inject(CatalogService);

  protected readonly products = signal<AdminProductDto[]>([]);
  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);

  protected queryText = '';
  protected statusFilter: '' | ProductStatus = '';
  protected modalityFilter: '' | ProductModality = '';

  protected readonly formatPrice = formatBrl;
  protected readonly modalityText = modalityLabel;
  protected readonly statusLabel = productStatusLabel;

  async ngOnInit(): Promise<void> {
    await this.loadProducts();
  }

  protected async loadProducts(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const res = await this.catalogService.listAdminProducts({
        q: this.queryText.trim() || undefined,
        status: this.statusFilter || undefined,
        modality: this.modalityFilter || undefined,
        page: 1,
        page_size: 50,
      });
      this.products.set(res.items);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }

  protected primaryThumb(product: AdminProductDto): string | null {
    const primary = product.images.find((img) => img.is_primary) ?? product.images[0];
    return primary?.url_300 ?? null;
  }
}
