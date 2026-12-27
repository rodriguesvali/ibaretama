import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ActivatedRoute, Router } from '@angular/router';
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
  styles: `
    .catalog-header {
      border-radius: 1rem;
      padding: clamp(1.4rem, 3.5vw, 3.5rem);
      background:
        linear-gradient(90deg, #f3efe4 30%, #f3efe4e6 45%, transparent 85%),
        url('/garden/echeveria.webp') center 47% / cover;
    }
    .catalog-header h1 {
      margin: 0.8rem 0 0.4rem;
    }
    .catalog-header p {
      max-width: 48%;
    }
    @media (max-width: 680px) {
      .catalog-header {
        background:
          linear-gradient(90deg, #f3efe4 20%, #f3efe4f2 56%, #f3efe433),
          url('/garden/echeveria-mobile.webp') center / cover;
      }
      .catalog-header h1,
      .catalog-header p {
        max-width: 72%;
      }
    }
  `,
  template: `
    <section class="space-y-6">
      <div class="catalog-header">
        <p class="iba-eyebrow text-[#5B7260] m-0">Coleção botânica</p>
        <h1 class="font-display text-3xl sm:text-4xl font-semibold text-[#1E2A22] m-0">
          Catálogo de suculentas
        </h1>
        <p class="text-sm text-[#526256] mt-1 mb-0">Enviamos em raiz nua, sem vaso ou substrato.</p>
      </div>

      <form
        class="iba-card p-4 sm:p-5 flex flex-wrap items-center gap-3 sm:gap-4"
        (ngSubmit)="applyFilters()"
      >
        <div class="basis-full grid grid-cols-1 sm:grid-cols-3 gap-3.5">
          <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40] sm:col-span-2">
            Buscar por nome, cultivar ou SKU
            <input
              type="search"
              id="busca"
              name="q"
              [(ngModel)]="q"
              placeholder="Ex.: Echeveria Lola"
              class="iba-input px-3.5 py-2.5 text-sm"
            />
          </label>

          <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40]">
            Modalidade
            <select name="modality" [(ngModel)]="modality" class="iba-input px-3 py-2.5 text-sm">
              <option value="">Todas</option>
              <option value="STANDARD">Avulsa</option>
              <option value="UNIQUE">Exemplar único</option>
              <option value="KIT">Kit</option>
            </select>
          </label>
        </div>

        <div class="flex items-center flex-wrap justify-between gap-x-2 sm:gap-x-6 grow sm:grow-0">
          <button
            type="button"
            class="inline-flex gap-2 items-center text-xs sm:text-sm font-semibold text-[#264332] min-h-11"
            aria-controls="botanical-filters"
            [attr.aria-expanded]="expanded()"
            (click)="expanded.set(!expanded())"
          >
            <span class="material-symbols-outlined text-[22px]" aria-hidden="true">tune</span>
            Filtros botânicos
            @if (familyId || genusId || speciesId || variegation || cristation) {
              (ativos)
            }
          </button>
          <label
            class="flex items-center gap-2 text-xs font-semibold text-[#1E2A22] py-2.5 cursor-pointer"
          >
            <input
              type="checkbox"
              name="available_only"
              [(ngModel)]="availableOnly"
              class="h-4 w-4 accent-[#264332]"
            />
            Só disponíveis
          </label>
        </div>
        <div
          id="botanical-filters"
          [hidden]="!expanded()"
          class="basis-full space-y-4 border-t border-[#e1e4d9] pt-4"
        >
          <div class="grid grid-cols-1 sm:grid-cols-3 gap-3.5">
            <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40]">
              Família
              <select
                name="family_id"
                [(ngModel)]="familyId"
                (change)="onFamilyChanged()"
                class="iba-input px-3 py-2.5 text-sm"
              >
                <option value="">Todas</option>
                @for (fam of families(); track fam.id) {
                  <option [value]="fam.id">{{ fam.name }}</option>
                }
              </select>
            </label>

            <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40]">
              Gênero
              <select
                name="genus_id"
                [(ngModel)]="genusId"
                (change)="onGenusChanged()"
                class="iba-input px-3 py-2.5 text-sm"
              >
                <option value="">Todos</option>
                @for (gen of genera(); track gen.id) {
                  <option [value]="gen.id">{{ gen.name }}</option>
                }
              </select>
            </label>

            <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40]">
              Espécie
              <select
                name="species_id"
                [(ngModel)]="speciesId"
                class="iba-input px-3 py-2.5 text-sm"
              >
                <option value="">Todas</option>
                @for (sp of species(); track sp.id) {
                  <option [value]="sp.id">{{ sp.name }}</option>
                }
              </select>
            </label>
          </div>

          <div class="grid grid-cols-2 gap-3.5 items-end pt-1">
            <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40]">
              Variegação
              <select
                name="variegation"
                [(ngModel)]="variegation"
                class="iba-input px-3 py-2.5 text-sm"
              >
                <option value="">Qualquer</option>
                <option value="YES">Sim</option>
                <option value="NO">Não</option>
              </select>
            </label>

            <label class="flex flex-col gap-1.5 text-xs font-semibold text-[#3B4B40]">
              Cristatação
              <select
                name="cristation"
                [(ngModel)]="cristation"
                class="iba-input px-3 py-2.5 text-sm"
              >
                <option value="">Qualquer</option>
                <option value="YES">Sim</option>
                <option value="NO">Não</option>
              </select>
            </label>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-2 w-full sm:w-auto sm:ml-auto">
          <button mat-stroked-button type="button" (click)="clearFilters()" class="min-h-11">
            Limpar
          </button>
          <button mat-flat-button type="submit" class="min-h-11">Filtrar</button>
        </div>
      </form>

      @if (loading()) {
        <div
          role="status"
          aria-busy="true"
          aria-label="Carregando catálogo"
          class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-5"
        >
          @for (item of [1, 2, 3, 4, 5, 6]; track item) {
            <div class="h-80 rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
          }
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-2xl border border-[#DFB6B2] bg-[#FAF0EE] p-5 text-sm text-[#7A2B24] space-y-3"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadProducts()">
            Tentar novamente
          </button>
        </div>
      } @else if (items().length === 0) {
        <div
          role="status"
          class="rounded-2xl border border-[#DDD3C3] bg-white px-6 py-12 text-center space-y-3 shadow-xs"
        >
          <div
            class="mx-auto w-14 h-14 rounded-full bg-[#EAF1EA] text-[#264332] flex items-center justify-center"
            aria-hidden="true"
          >
            <span class="material-symbols-outlined text-[28px]">{{
              filtered() ? 'search_off' : 'potted_plant'
            }}</span>
          </div>
          <p class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
            {{ filtered() ? 'Nenhuma suculenta encontrada' : 'O catálogo está em preparação' }}
          </p>
          <p class="text-sm text-[#526256] m-0 max-w-md mx-auto">
            {{
              filtered()
                ? 'Experimente limpar os filtros ou buscar por outro gênero ou cultivar.'
                : 'Volte em breve para conhecer as próximas plantas do jardim.'
            }}
          </p>
          @if (filtered()) {
            <div class="pt-1">
              <button
                mat-stroked-button
                type="button"
                (click)="clearFilters()"
                class="!rounded-full"
              >
                Limpar filtros
              </button>
            </div>
          }
        </div>
      } @else {
        <p role="status" class="text-sm font-medium text-[#526256]">
          {{ total() }} {{ total() === 1 ? 'produto' : 'produtos' }}
          @if (totalPages() > 1) {
            · Página {{ page() }} de {{ totalPages() }}
          }
        </p>

        <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-5">
          @for (product of items(); track product.id) {
            <app-product-card [product]="product" />
          }
        </div>

        @if (totalPages() > 1) {
          <nav
            aria-label="Paginação do catálogo"
            class="flex items-center justify-center gap-3 pt-3"
          >
            <button
              mat-stroked-button
              type="button"
              class="!rounded-full"
              [disabled]="page() <= 1"
              (click)="goToPage(page() - 1)"
            >
              Anterior
            </button>
            <span class="text-xs font-medium text-[#526256]">
              Página {{ page() }} / {{ totalPages() }}
            </span>
            <button
              mat-stroked-button
              type="button"
              class="!rounded-full"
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

  private latestRequest = 0;
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  protected readonly expanded = signal(false);
  protected readonly filtered = signal(false);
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

  constructor() {
    this.route.queryParamMap.pipe(takeUntilDestroyed()).subscribe((params) => {
      const value = params.get('modalidade');
      const next = value === 'STANDARD' || value === 'KIT' || value === 'UNIQUE' ? value : '';
      this.modality = next;
      this.page.set(1);
      void this.loadProducts();
    });
  }

  async ngOnInit(): Promise<void> {
    this.families.set(await this.catalogService.listPublicFamilies().catch(() => []));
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
      this.genusId ? await this.catalogService.listPublicSpecies(this.genusId).catch(() => []) : [],
    );
  }

  protected async applyFilters(): Promise<void> {
    const modality = this.modality || null;
    if (this.route.snapshot.queryParamMap.get('modalidade') !== modality) {
      // A change of category reloads the products via queryParamMap.
      await this.router.navigate([], {
        relativeTo: this.route,
        queryParams: { modalidade: modality },
        replaceUrl: true,
      });
      return;
    }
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
    await this.applyFilters();
  }

  protected async goToPage(next: number): Promise<void> {
    this.page.set(next);
    await this.loadProducts();
  }

  protected async loadProducts(): Promise<void> {
    const request = ++this.latestRequest;
    this.loading.set(true);
    this.errorMessage.set(null);
    const filters = {
      q: this.q.trim() || undefined,
      family_id: this.familyId || undefined,
      genus_id: this.genusId || undefined,
      species_id: this.speciesId || undefined,
      modality: this.modality || undefined,
      variegation: this.variegation || undefined,
      cristation: this.cristation || undefined,
      available_only: this.availableOnly || undefined,
    };
    try {
      const res = await this.catalogService.listPublicProducts({
        ...filters,
        page: this.page(),
        page_size: DEFAULT_PAGE_SIZE,
      });
      if (request !== this.latestRequest) return;
      this.filtered.set(Object.values(filters).some(Boolean));
      this.items.set(res.items);
      this.total.set(res.total);
    } catch (err) {
      if (request === this.latestRequest) this.errorMessage.set(extractProblemDetail(err));
    } finally {
      if (request === this.latestRequest) this.loading.set(false);
    }
  }
}
