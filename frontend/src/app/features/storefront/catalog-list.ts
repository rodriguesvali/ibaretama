import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { ProductCard } from './product-card';
import { extractProblemDetail } from '../../shared/format-brl';
import {
  FamilyDto,
  GenusDto,
  ProductModality,
  PublicProductDto,
  SpeciesDto,
  TriStateFlag,
} from '../catalog/catalog.models';
import { CatalogService } from '../catalog/catalog.service';

const DEFAULT_PAGE_SIZE = 24;

@Component({
  selector: 'app-catalog-list',
  imports: [FormsModule, MatButtonModule, ProductCard],
  template: `
    <section class="space-y-5">
      <div>
        <h1 class="text-2xl font-semibold m-0">Catálogo de Suculentas</h1>
        <p class="text-sm text-neutral-600 mt-1 mb-0">
          Filtre por botânica, modalidade ou disponibilidade. Todas as plantas são enviadas em
          raiz nua.
        </p>
      </div>

      <form
        class="rounded-lg border border-black/10 bg-white p-3 sm:p-4 space-y-3"
        (ngSubmit)="applyFilters()"
      >
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700 sm:col-span-2">
            Buscar por nome, cultivar ou SKU
            <input
              type="search"
              name="q"
              [(ngModel)]="q"
              placeholder="Ex.: Echeveria, Lola, Kit..."
              class="rounded border border-neutral-300 px-3 py-2 text-sm"
            />
          </label>

          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
            Modalidade
            <select
              name="modality"
              [(ngModel)]="modality"
              class="rounded border border-neutral-300 px-3 py-2 text-sm bg-white"
            >
              <option value="">Todas</option>
              <option value="STANDARD">Padrão</option>
              <option value="UNIQUE">Exemplar único</option>
              <option value="KIT">Kit</option>
            </select>
          </label>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
            Família
            <select
              name="family_id"
              [(ngModel)]="familyId"
              (change)="onFamilyChanged()"
              class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
            >
              <option value="">Todas</option>
              @for (fam of families(); track fam.id) {
                <option [value]="fam.id">{{ fam.name }}</option>
              }
            </select>
          </label>

          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
            Gênero
            <select
              name="genus_id"
              [(ngModel)]="genusId"
              (change)="onGenusChanged()"
              class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
            >
              <option value="">Todos</option>
              @for (gen of genera(); track gen.id) {
                <option [value]="gen.id">{{ gen.name }}</option>
              }
            </select>
          </label>

          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
            Espécie
            <select
              name="species_id"
              [(ngModel)]="speciesId"
              class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
            >
              <option value="">Todas</option>
              @for (sp of species(); track sp.id) {
                <option [value]="sp.id">{{ sp.name }}</option>
              }
            </select>
          </label>
        </div>

        <div class="grid grid-cols-2 sm:grid-cols-4 gap-3 items-end">
          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
            Variegação
            <select
              name="variegation"
              [(ngModel)]="variegation"
              class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
            >
              <option value="">Qualquer</option>
              <option value="YES">Sim</option>
              <option value="NO">Não</option>
            </select>
          </label>

          <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
            Cristatação
            <select
              name="cristation"
              [(ngModel)]="cristation"
              class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
            >
              <option value="">Qualquer</option>
              <option value="YES">Sim</option>
              <option value="NO">Não</option>
            </select>
          </label>

          <label class="flex items-center gap-2 text-xs font-medium text-neutral-800 py-2">
            <input
              type="checkbox"
              name="available_only"
              [(ngModel)]="availableOnly"
              class="h-4 w-4"
            />
            Somente disponíveis
          </label>

          <div class="flex gap-2 justify-end">
            <button mat-stroked-button type="button" (click)="clearFilters()">Limpar</button>
            <button mat-flat-button type="submit">Filtrar</button>
          </div>
        </div>
      </form>

      @if (loading()) {
        <div
          role="status"
          aria-busy="true"
          aria-label="Carregando catálogo"
          class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4"
        >
          @for (item of [1, 2, 3, 4, 5, 6]; track item) {
            <div class="h-72 rounded-lg bg-neutral-200 animate-pulse"></div>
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
      } @else if (items().length === 0) {
        <div
          role="status"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-2"
        >
          <p class="text-sm font-medium m-0">Nenhum produto encontrado para esses filtros.</p>
          <button mat-stroked-button type="button" (click)="clearFilters()">
            Limpar filtros
          </button>
        </div>
      } @else {
        <p class="text-xs text-neutral-600 m-0">
          Exibindo {{ items().length }} de {{ total() }} produto(s) — página {{ page() }} de
          {{ totalPages() }}
        </p>

        <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
          @for (product of items(); track product.id) {
            <app-product-card [product]="product" />
          }
        </div>

        @if (totalPages() > 1) {
          <nav
            aria-label="Paginação do catálogo"
            class="flex items-center justify-center gap-3 pt-2"
          >
            <button
              mat-stroked-button
              type="button"
              [disabled]="page() <= 1"
              (click)="goToPage(page() - 1)"
            >
              Anterior
            </button>
            <span class="text-xs text-neutral-700">
              Página {{ page() }} / {{ totalPages() }}
            </span>
            <button
              mat-stroked-button
              type="button"
              [disabled]="page() >= totalPages()"
              (click)="goToPage(page() + 1)"
            >
              Próxima
            </button>
          </nav>
        }
      }
    </section>
  `,
})
export class CatalogList implements OnInit {
  private readonly catalogService = inject(CatalogService);

  protected readonly items = signal<PublicProductDto[]>([]);
  protected readonly total = signal(0);
  protected readonly page = signal(1);
  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);

  protected readonly families = signal<FamilyDto[]>([]);
  protected readonly genera = signal<GenusDto[]>([]);
  protected readonly species = signal<SpeciesDto[]>([]);

  protected q = '';
  protected familyId = '';
  protected genusId = '';
  protected speciesId = '';
  protected modality: '' | ProductModality = '';
  protected variegation: '' | TriStateFlag = '';
  protected cristation: '' | TriStateFlag = '';
  protected availableOnly = false;

  protected readonly totalPages = computed(() =>
    Math.max(1, Math.ceil(this.total() / DEFAULT_PAGE_SIZE)),
  );

  async ngOnInit(): Promise<void> {
    const [families] = await Promise.all([
      this.catalogService.listPublicFamilies().catch(() => [] as FamilyDto[]),
      this.loadProducts(),
    ]);
    this.families.set(families);
  }

  protected async onFamilyChanged(): Promise<void> {
    this.genusId = '';
    this.speciesId = '';
    this.species.set([]);
    this.genera.set(
      this.familyId
        ? await this.catalogService.listPublicGenera(this.familyId).catch(() => [])
        : [],
    );
  }

  protected async onGenusChanged(): Promise<void> {
    this.speciesId = '';
    this.species.set(
      this.genusId
        ? await this.catalogService.listPublicSpecies(this.genusId).catch(() => [])
        : [],
    );
  }

  protected async applyFilters(): Promise<void> {
    this.page.set(1);
    await this.loadProducts();
  }

  protected async clearFilters(): Promise<void> {
    this.q = '';
    this.familyId = '';
    this.genusId = '';
    this.speciesId = '';
    this.modality = '';
    this.variegation = '';
    this.cristation = '';
    this.availableOnly = false;
    this.genera.set([]);
    this.species.set([]);
    this.page.set(1);
    await this.loadProducts();
  }

  protected async goToPage(next: number): Promise<void> {
    this.page.set(next);
    await this.loadProducts();
  }

  protected async loadProducts(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const res = await this.catalogService.listPublicProducts({
        q: this.q.trim() || undefined,
        family_id: this.familyId || undefined,
        genus_id: this.genusId || undefined,
        species_id: this.speciesId || undefined,
        modality: this.modality || undefined,
        variegation: this.variegation || undefined,
        cristation: this.cristation || undefined,
        available_only: this.availableOnly || undefined,
        page: this.page(),
        page_size: DEFAULT_PAGE_SIZE,
      });
      this.items.set(res.items);
      this.total.set(res.total);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
