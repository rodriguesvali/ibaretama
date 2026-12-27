import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormBuilder, FormsModule, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';

import { AdminProductSearch } from '../admin-product-search';
import { AdminProductOptions } from '../admin-product-options';
import { AdminProductGallery } from './admin-product-gallery';
import { AuthService } from '../../../core/auth/auth.service';
import {
  extractProblemDetail,
  formatBrl,
  modalityLabel,
  productStatusLabel,
} from '../../../shared/format-brl';
import {
  AdminProductDto,
  CreateProductPayload,
  FamilyDto,
  GenusDto,
  ProductModality,
  SpeciesDto,
  TriStateFlag,
} from '../../catalog/catalog.models';
import { CatalogService } from '../../catalog/catalog.service';

interface KitComponentRow {
  component_id: string;
  quantity: number;
}

@Component({
  selector: 'app-admin-product-form',
  imports: [ReactiveFormsModule, FormsModule, RouterLink, MatButtonModule, AdminProductGallery, AdminProductSearch],
  template: `
    <section class="space-y-6 max-w-3xl">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <a
            routerLink="/admin/produtos"
            class="group inline-flex min-h-11 items-center gap-2 text-sm font-semibold text-emerald-800 no-underline hover:text-emerald-950"
          >
            <svg
              aria-hidden="true"
              class="size-3.5 shrink-0"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M21 12H3m7-7-7 7 7 7" />
            </svg>
            <span class="underline-offset-4 group-hover:underline">Voltar para produtos</span>
          </a>
          <h1 class="text-2xl font-semibold mt-2 mb-0">
            @if (product(); as p) {
              {{ p.commercial_name }}
            } @else {
              Novo produto
            }
          </h1>
        </div>

        @if (product(); as p) {
          <span
            class="rounded-full px-3 py-1 text-xs font-medium bg-emerald-100 text-emerald-900 border border-emerald-300"
          >
            {{ statusText(p.status) }} · {{ modalityText(p.modality) }}
          </span>
        }
      </div>

      @if (errorMessage()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-3 text-sm text-red-900"
        >
          {{ errorMessage() }}
        </div>
      }

      @if (successMessage()) {
        <div
          role="status"
          class="rounded-lg border border-emerald-300 bg-emerald-50 p-3 text-sm text-emerald-900"
        >
          {{ successMessage() }}
        </div>
      }

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          <div class="h-14 rounded bg-neutral-200 animate-pulse"></div>
          <div class="h-40 rounded bg-neutral-200 animate-pulse"></div>
        </div>
      } @else {
        <form [formGroup]="form" (ngSubmit)="saveProduct()" class="space-y-6">
          <!-- Identificacao -->
          <fieldset class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <legend class="px-1 text-sm font-semibold">Identificação comercial</legend>

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Nome comercial *
              <input
                type="text"
                formControlName="commercial_name"
                (blur)="suggestSlugIfEmpty()"
                class="rounded border border-neutral-300 px-3 py-2 text-sm"
                placeholder="Ex.: Echeveria Lola Exemplar Único"
              />
            </label>

            <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                SKU *
                <input
                  type="text"
                  formControlName="sku"
                  [readonly]="identityLocked()"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm read-only:bg-neutral-100"
                  placeholder="UNQ-LOLA-01"
                />
              </label>

              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Slug da URL *
                <input
                  type="text"
                  formControlName="slug"
                  [readonly]="identityLocked()"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm read-only:bg-neutral-100"
                  placeholder="echeveria-lola-01"
                />
              </label>

              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Modalidade *
                <select
                  formControlName="modality"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm bg-white disabled:bg-neutral-100"
                >
                  <option value="STANDARD">Padrão</option>
                  <option value="UNIQUE">Exemplar único</option>
                  <option value="KIT">Kit</option>
                </select>
              </label>
            </div>

            @if (identityLocked()) {
              <p class="text-xs text-neutral-600 m-0">
                SKU, slug e modalidade ficam travados após a primeira ativação do produto.
              </p>
            }

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Descrição comercial
              <textarea
                rows="3"
                formControlName="description"
                class="rounded border border-neutral-300 px-3 py-2 text-sm"
                placeholder="Detalhes da planta, porte e observações de envio em raiz nua"
              ></textarea>
            </label>
          </fieldset>

          <!-- Botanica manual (DOM-02) -->
          @if (selectedModality() !== 'KIT') {
            <fieldset class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
              <legend class="px-1 text-sm font-semibold">Botânica manual (DOM-02)</legend>

              <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
                <div class="space-y-1">
                  <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                    Família
                    <select
                      formControlName="family_id"
                      (change)="onFamilyChanged()"
                      class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
                    >
                      <option value="">Selecionar...</option>
                      @for (fam of families(); track fam.id) {
                        <option [value]="fam.id">{{ fam.name }}</option>
                      }
                    </select>
                  </label>
                  <div class="flex gap-1">
                    <input
                      type="text"
                      [(ngModel)]="newFamilyName"
                      [ngModelOptions]="{ standalone: true }"
                      placeholder="Nova família"
                      aria-label="Nome da nova família"
                      class="flex-1 min-w-0 rounded border border-neutral-300 px-2 py-1 text-xs"
                    />
                    <button
                      mat-stroked-button
                      type="button"
                      (click)="addFamily()"
                      [disabled]="!newFamilyName.trim()"
                    >
                      +
                    </button>
                  </div>
                </div>

                <div class="space-y-1">
                  <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                    Gênero
                    <select
                      formControlName="genus_id"
                      (change)="onGenusChanged()"
                      class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
                    >
                      <option value="">Selecionar...</option>
                      @for (gen of genera(); track gen.id) {
                        <option [value]="gen.id">{{ gen.name }}</option>
                      }
                    </select>
                  </label>
                  <div class="flex gap-1">
                    <input
                      type="text"
                      [(ngModel)]="newGenusName"
                      [ngModelOptions]="{ standalone: true }"
                      placeholder="Novo gênero"
                      aria-label="Nome do novo gênero"
                      class="flex-1 min-w-0 rounded border border-neutral-300 px-2 py-1 text-xs"
                    />
                    <button
                      mat-stroked-button
                      type="button"
                      (click)="addGenus()"
                      [disabled]="!newGenusName.trim() || !form.controls.family_id.value"
                    >
                      +
                    </button>
                  </div>
                </div>

                <div class="space-y-1">
                  <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                    Espécie
                    <select
                      formControlName="species_id"
                      class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
                    >
                      <option value="">Opcional se cultivar/híbrido</option>
                      @for (sp of species(); track sp.id) {
                        <option [value]="sp.id">{{ sp.name }}</option>
                      }
                    </select>
                  </label>
                  <div class="flex gap-1">
                    <input
                      type="text"
                      [(ngModel)]="newSpeciesName"
                      [ngModelOptions]="{ standalone: true }"
                      placeholder="Nova espécie"
                      aria-label="Nome da nova espécie"
                      class="flex-1 min-w-0 rounded border border-neutral-300 px-2 py-1 text-xs"
                    />
                    <button
                      mat-stroked-button
                      type="button"
                      (click)="addSpecies()"
                      [disabled]="!newSpeciesName.trim() || !form.controls.genus_id.value"
                    >
                      +
                    </button>
                  </div>
                </div>
              </div>

              <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Cultivar
                  <input
                    type="text"
                    formControlName="cultivar"
                    class="rounded border border-neutral-300 px-3 py-2 text-sm"
                    placeholder="Ex.: Lola"
                  />
                </label>

                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Híbrido
                  <input
                    type="text"
                    formControlName="hybrid"
                    class="rounded border border-neutral-300 px-3 py-2 text-sm"
                  />
                </label>

                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Variegação
                  <select
                    formControlName="variegation"
                    class="rounded border border-neutral-300 px-3 py-2 text-sm bg-white"
                  >
                    <option value="UNKNOWN">Não informado</option>
                    <option value="YES">Sim</option>
                    <option value="NO">Não</option>
                  </select>
                </label>

                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Cristatação
                  <select
                    formControlName="cristation"
                    class="rounded border border-neutral-300 px-3 py-2 text-sm bg-white"
                  >
                    <option value="UNKNOWN">Não informado</option>
                    <option value="YES">Sim</option>
                    <option value="NO">Não</option>
                  </select>
                </label>

                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Cuidados de luminosidade
                  <input
                    type="text"
                    formControlName="light_care"
                    class="rounded border border-neutral-300 px-3 py-2 text-sm"
                    placeholder="Ex.: Sol pleno ou meia-sombra bem iluminada"
                  />
                </label>

                <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                  Cuidados de rega
                  <input
                    type="text"
                    formControlName="watering_care"
                    class="rounded border border-neutral-300 px-3 py-2 text-sm"
                    placeholder="Ex.: Regar apenas com substrato totalmente seco"
                  />
                </label>
              </div>
            </fieldset>
          }

          <!-- Precos e dimensoes -->
          <fieldset class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <legend class="px-1 text-sm font-semibold">Preços (BRL) e dimensões de envio</legend>

            <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Preço regular (BRL)
                <input
                  type="text"
                  inputmode="decimal"
                  formControlName="price_regular"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm"
                  placeholder="89.90"
                />
              </label>

              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Preço promocional (opcional)
                <input
                  type="text"
                  inputmode="decimal"
                  formControlName="price_promo"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm"
                  placeholder="74.90"
                />
              </label>

              @if (auth.isAdmin()) {
                <label
                  data-testid="admin-cost-price-field"
                  class="flex flex-col gap-1 text-xs font-medium text-amber-900"
                >
                  Custo interno (somente ADMIN)
                  <input
                    type="text"
                    inputmode="decimal"
                    formControlName="cost_price"
                    class="rounded border border-amber-400 bg-amber-50/40 px-3 py-2 text-sm"
                    placeholder="25.00"
                  />
                </label>
              }
            </div>

            <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Peso (g)
                <input
                  type="number"
                  min="1"
                  formControlName="weight_grams"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm"
                />
              </label>
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Comprimento (cm)
                <input
                  type="text"
                  inputmode="decimal"
                  formControlName="length_cm"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm"
                />
              </label>
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Largura (cm)
                <input
                  type="text"
                  inputmode="decimal"
                  formControlName="width_cm"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm"
                />
              </label>
              <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                Altura (cm)
                <input
                  type="text"
                  inputmode="decimal"
                  formControlName="height_cm"
                  class="rounded border border-neutral-300 px-3 py-2 text-sm"
                />
              </label>
            </div>
          </fieldset>

          <div class="flex flex-wrap gap-2">
            <button
              mat-flat-button
              type="submit"
              [disabled]="saving() || form.invalid || product()?.status === 'ARCHIVED'"
            >
              {{ saving() ? 'Salvando...' : product() ? 'Salvar alterações' : 'Criar rascunho' }}
            </button>
          </div>
        </form>

        <!-- Composicao do KIT (DOM-04) -->
        @if (product(); as p) {
          <app-admin-product-gallery
            [productId]="p.id"
            [modality]="p.modality"
            [status]="p.status"
            [images]="p.images"
            (changed)="reloadCurrentProduct()"
          />

          @if (p.modality === 'KIT' && p.status !== 'ARCHIVED') {
            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
              <h2 class="text-base font-semibold m-0">Composição fixa do kit (DOM-04)</h2>
              <p class="text-xs text-neutral-600 m-0">
                Associe plantas avulsas (sem outros kits). Mínimo de 2 unidades totais; exemplares
                únicos permitem quantidade 1.
              </p>

              <app-admin-product-search
                [options]="productOptions"
                (failed)="errorMessage.set($event)"
              />
              <div class="space-y-2">
                @for (row of kitRows(); track $index) {
                  <div class="flex flex-wrap items-center gap-2">
                    <select
                      [(ngModel)]="row.component_id"
                      aria-label="Produto componente do kit"
                      class="flex-1 min-w-[180px] rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
                    >
                      <option value="">Selecionar produto...</option>
                      @if (row.component_id && !hasProductOption(row.component_id)) {
                        @if (selectedComponent(row.component_id); as selected) {
                          <option [value]="selected.id">{{ selected.commercial_name }} ({{ selected.sku }})</option>
                        } @else {
                          <option [value]="row.component_id">Componente atual</option>
                        }
                      }
                      @for (opt of singleProducts(); track opt.id) {
                        <option [value]="opt.id">
                          {{ opt.commercial_name }} ({{ opt.sku }}) — {{ formatPrice(opt.effective_price) }}
                        </option>
                      }
                    </select>

                    <input
                      type="number"
                      min="1"
                      [(ngModel)]="row.quantity"
                      aria-label="Quantidade do componente"
                      class="w-20 rounded border border-neutral-300 px-2 py-2 text-sm"
                    />

                    <button
                      mat-stroked-button
                      type="button"
                      (click)="removeKitRow($index)"
                    >
                      Remover
                    </button>
                  </div>
                }
              </div>

              <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
                <button mat-stroked-button type="button" (click)="addKitRow()">
                  + Adicionar componente
                </button>
                <span class="text-xs text-neutral-700">
                  Soma auxiliar dos avulsos: <strong>{{ kitComponentsSumBrl() }}</strong>
                </span>
              </div>

              <button mat-flat-button type="button" (click)="saveKitComponents()" [disabled]="saving()">
                Salvar composição do kit
              </button>
            </section>
          }

          <!-- Entrada inicial de estoque (Onda 2: INITIAL_ENTRY) -->
          @if (p.modality !== 'KIT') {
            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
              <h2 class="text-base font-semibold m-0">Estoque (Entrada inicial auditada)</h2>

              @if (p.stock_balance; as bal) {
                <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-center">
                  <div class="rounded bg-neutral-50 border border-neutral-200 p-2">
                    <div class="text-xs text-neutral-600">Físico</div>
                    <div class="text-lg font-semibold">{{ bal.physical }}</div>
                  </div>
                  <div class="rounded bg-neutral-50 border border-neutral-200 p-2">
                    <div class="text-xs text-neutral-600">Reservado</div>
                    <div class="text-lg font-semibold">{{ bal.reserved }}</div>
                  </div>
                  <div class="rounded bg-neutral-50 border border-neutral-200 p-2">
                    <div class="text-xs text-neutral-600">Vendido</div>
                    <div class="text-lg font-semibold">{{ bal.sold }}</div>
                  </div>
                  <div class="rounded bg-emerald-50 border border-emerald-200 p-2">
                    <div class="text-xs text-emerald-800">Disponível</div>
                    <div class="text-lg font-semibold text-emerald-950">{{ p.available_qty }}</div>
                  </div>
                </div>
              } @else {
                <p class="text-xs text-neutral-600 m-0">
                  Saldo atual: <strong>0</strong>. Registre a entrada inicial para liberar vendas e
                  publicação em stands.
                </p>

                <div class="grid grid-cols-1 sm:grid-cols-3 gap-3 items-end">
                  <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
                    Quantidade inicial
                    <input
                      type="number"
                      min="1"
                      [max]="p.modality === 'UNIQUE' ? 1 : 9999"
                      [(ngModel)]="initialEntryQty"
                      class="rounded border border-neutral-300 px-3 py-2 text-sm"
                    />
                  </label>

                  <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700 sm:col-span-2">
                    Motivo auditado
                    <input
                      type="text"
                      [(ngModel)]="initialEntryReason"
                      class="rounded border border-neutral-300 px-3 py-2 text-sm"
                      placeholder="Ex.: Entrada inicial de produção"
                    />
                  </label>
                </div>

                <button
                  mat-flat-button
                  type="button"
                  (click)="registerInitialStock()"
                  [disabled]="saving()"
                >
                  Registrar entrada inicial
                </button>
              }
            </section>
          }

          <!-- Acoes de ciclo de vida (DOM-01) -->
          <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <h2 class="text-base font-semibold m-0">Ciclo de vida do produto</h2>

            <div class="flex flex-wrap gap-2">
              @if (p.status === 'DRAFT' || p.status === 'INACTIVE') {
                <button mat-flat-button type="button" (click)="activate()" [disabled]="saving()">
                  Ativar produto
                </button>
              }

              @if (p.status === 'ACTIVE') {
                <button mat-stroked-button type="button" (click)="deactivate()" [disabled]="saving()">
                  Inativar produto
                </button>
              }

              @if (p.status !== 'ARCHIVED') {
                <button
                  mat-stroked-button
                  type="button"
                  (click)="confirmArchive.set(true)"
                  [disabled]="saving()"
                >
                  Arquivar (irreversível)
                </button>
              }

              @if (p.status === 'DRAFT' && !p.has_ever_been_activated) {
                <button
                  mat-stroked-button
                  type="button"
                  (click)="deleteDraft()"
                  [disabled]="saving()"
                >
                  Excluir rascunho
                </button>
              }
            </div>

            @if (confirmArchive()) {
              <div
                role="alertdialog"
                aria-label="Confirmar arquivamento irreversível"
                class="rounded border border-amber-400 bg-amber-50 p-3 text-sm space-y-2"
              >
                <p class="m-0 font-medium text-amber-950">
                  Arquivar é definitivo e impede reativar este produto no futuro. Confirma?
                </p>
                <div class="flex gap-2">
                  <button mat-flat-button type="button" (click)="archive()" [disabled]="saving()">
                    Sim, arquivar definitivamente
                  </button>
                  <button mat-stroked-button type="button" (click)="confirmArchive.set(false)">
                    Cancelar
                  </button>
                </div>
              </div>
            }
          </section>
        }
      }
    </section>
  `,
})
export class AdminProductForm implements OnInit {
  protected readonly auth = inject(AuthService);
  private readonly fb = inject(FormBuilder);
  private readonly catalogService = inject(CatalogService);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly product = signal<AdminProductDto | null>(null);
  protected readonly families = signal<FamilyDto[]>([]);
  protected readonly genera = signal<GenusDto[]>([]);
  protected readonly species = signal<SpeciesDto[]>([]);
  protected readonly productOptions = new AdminProductOptions(this.catalogService);
  protected readonly singleProducts = computed(() =>
    this.productOptions.products().filter((p) => p.modality !== 'KIT' && p.status !== 'ARCHIVED'),
  );
  protected readonly kitRows = signal<KitComponentRow[]>([]);

  protected readonly loading = signal(true);
  protected readonly saving = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly successMessage = signal<string | null>(null);
  protected readonly confirmArchive = signal(false);

  protected newFamilyName = '';
  protected newGenusName = '';
  protected newSpeciesName = '';
  protected initialEntryQty = 1;
  protected initialEntryReason = 'Entrada inicial de estoque';

  protected readonly formatPrice = formatBrl;
  protected readonly statusText = productStatusLabel;
  protected readonly modalityText = modalityLabel;

  protected readonly form = this.fb.nonNullable.group({
    commercial_name: ['', [Validators.required]],
    sku: ['', [Validators.required]],
    slug: ['', [Validators.required]],
    description: [''],
    modality: ['STANDARD' as ProductModality, [Validators.required]],
    family_id: [''],
    genus_id: [''],
    species_id: [''],
    cultivar: [''],
    hybrid: [''],
    variegation: ['UNKNOWN' as TriStateFlag],
    cristation: ['UNKNOWN' as TriStateFlag],
    light_care: [''],
    watering_care: [''],
    price_regular: [''],
    price_promo: [''],
    cost_price: [''],
    weight_grams: [null as number | null],
    length_cm: [''],
    width_cm: [''],
    height_cm: [''],
  });

  protected readonly identityLocked = computed(
    () => this.product()?.has_ever_been_activated === true,
  );

  protected selectedModality(): ProductModality {
    return this.form.controls.modality.value;
  }

  protected kitComponentsSumBrl(): string {
    let totalCents = 0;
    for (const row of this.kitRows()) {
      if (!row.component_id || !row.quantity || row.quantity <= 0) continue;
      const comp = this.productOptions.product(row.component_id);
      if (!comp?.effective_price) return 'Indisponível';
      const m = /^(\d+)(?:\.(\d{1,2}))?$/.exec(comp.effective_price.trim());
      if (!m) continue;
      const cents =
        Number.parseInt(m[1], 10) * 100 +
        Number.parseInt((m[2] ?? '00').padEnd(2, '0'), 10);
      totalCents += cents * row.quantity;
    }
    const whole = Math.floor(totalCents / 100);
    const frac = String(totalCents % 100).padStart(2, '0');
    return formatBrl(`${whole}.${frac}`);
  }

  async ngOnInit(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const id = this.route.snapshot.paramMap.get('id');
      const [families, loaded] = await Promise.all([
        this.catalogService.listAdminFamilies(),
        id ? this.catalogService.getAdminProduct(id) : Promise.resolve(null),
      ]);
      this.families.set(families);
      if (loaded) {
        await this.applyLoadedProduct(loaded);
        if (loaded.modality === 'KIT') {
          await Promise.all([
            this.productOptions.load(''),
            this.productOptions.loadSelected(loaded.kit_components.map((item) => item.component_id)),
          ]);
        }
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }



  protected selectedComponent(id: string): AdminProductDto | undefined {
    return this.productOptions.product(id);
  }

  protected hasProductOption(id: string): boolean {
    return this.singleProducts().some((product) => product.id === id);
  }

  protected suggestSlugIfEmpty(): void {
    if (this.identityLocked() || this.form.controls.slug.value.trim()) {
      return;
    }
    const name = this.form.controls.commercial_name.value
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '');
    if (name) {
      this.form.controls.slug.setValue(name);
    }
  }

  protected async onFamilyChanged(): Promise<void> {
    const familyId = this.form.controls.family_id.value;
    this.form.controls.genus_id.setValue('');
    this.form.controls.species_id.setValue('');
    this.species.set([]);
    if (!familyId) {
      this.genera.set([]);
      return;
    }
    this.genera.set(await this.catalogService.listAdminGenera(familyId));
  }

  protected async onGenusChanged(): Promise<void> {
    const genusId = this.form.controls.genus_id.value;
    this.form.controls.species_id.setValue('');
    if (!genusId) {
      this.species.set([]);
      return;
    }
    this.species.set(await this.catalogService.listAdminSpecies(genusId));
  }

  protected async addFamily(): Promise<void> {
    const name = this.newFamilyName.trim();
    if (!name) return;
    try {
      const created = await this.catalogService.upsertFamily(name);
      this.newFamilyName = '';
      this.families.set(await this.catalogService.listAdminFamilies());
      this.form.controls.family_id.setValue(created.id);
      await this.onFamilyChanged();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected async addGenus(): Promise<void> {
    const name = this.newGenusName.trim();
    const familyId = this.form.controls.family_id.value;
    if (!name || !familyId) return;
    try {
      const created = await this.catalogService.upsertGenus(familyId, name);
      this.newGenusName = '';
      this.genera.set(await this.catalogService.listAdminGenera(familyId));
      this.form.controls.genus_id.setValue(created.id);
      await this.onGenusChanged();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected async addSpecies(): Promise<void> {
    const name = this.newSpeciesName.trim();
    const genusId = this.form.controls.genus_id.value;
    if (!name || !genusId) return;
    try {
      const created = await this.catalogService.upsertSpecies(genusId, name);
      this.newSpeciesName = '';
      this.species.set(await this.catalogService.listAdminSpecies(genusId));
      this.form.controls.species_id.setValue(created.id);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected async saveProduct(): Promise<void> {
    if (this.form.invalid) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);

    try {
      const raw = this.form.getRawValue();
      const isKit = raw.modality === 'KIT';
      const payload: CreateProductPayload = {
        sku: raw.sku.trim(),
        slug: raw.slug.trim(),
        commercial_name: raw.commercial_name.trim(),
        description: raw.description.trim(),
        modality: raw.modality,
        family_id: isKit ? null : raw.family_id || null,
        genus_id: isKit ? null : raw.genus_id || null,
        species_id: isKit ? null : raw.species_id || null,
        cultivar: isKit ? null : raw.cultivar.trim() || null,
        hybrid: isKit ? null : raw.hybrid.trim() || null,
        variegation: raw.variegation,
        cristation: raw.cristation,
        light_care: raw.light_care.trim() || null,
        watering_care: raw.watering_care.trim() || null,
        price_regular: raw.price_regular.trim() || null,
        price_promo: raw.price_promo.trim() || null,
        weight_grams: raw.weight_grams ? Number(raw.weight_grams) : null,
        length_cm: raw.length_cm.trim() || null,
        width_cm: raw.width_cm.trim() || null,
        height_cm: raw.height_cm.trim() || null,
      };

      // ADR-006 / LOG-09: NEVER transmit cost_price unless logged in as ADMIN.
      if (this.auth.isAdmin()) {
        payload.cost_price = raw.cost_price.trim() || null;
      }

      const existing = this.product();
      if (existing) {
        const updated = await this.catalogService.updateProduct(existing.id, payload);
        await this.applyLoadedProduct(updated);
        this.successMessage.set('Produto atualizado com sucesso.');
      } else {
        const created = await this.catalogService.createProduct(payload);
        this.successMessage.set('Rascunho criado com sucesso.');
        await this.router.navigate(['/admin/produtos', created.id], { replaceUrl: true });
        await this.applyLoadedProduct(created);
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected addKitRow(): void {
    this.kitRows.update((rows) => [...rows, { component_id: '', quantity: 1 }]);
  }

  protected removeKitRow(index: number): void {
    this.kitRows.update((rows) => rows.filter((_, i) => i !== index));
  }

  protected async saveKitComponents(): Promise<void> {
    const current = this.product();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      const cleaned = this.kitRows()
        .filter((r) => r.component_id)
        .map((r) => ({ component_id: r.component_id, quantity: Number(r.quantity) }));
      const updated = await this.catalogService.setKitComponents(current.id, cleaned);
      await this.applyLoadedProduct(updated);
      this.successMessage.set('Composição do kit atualizada.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async registerInitialStock(): Promise<void> {
    const current = this.product();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      await this.catalogService.registerInitialEntry({
        product_id: current.id,
        quantity: Number(this.initialEntryQty),
        reason: this.initialEntryReason.trim(),
      });
      const reloaded = await this.catalogService.getAdminProduct(current.id);
      await this.applyLoadedProduct(reloaded);
      this.successMessage.set('Entrada inicial de estoque registrada e auditada.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async activate(): Promise<void> {
    const current = this.product();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      const updated = await this.catalogService.activateProduct(current.id);
      await this.applyLoadedProduct(updated);
      this.successMessage.set('Produto ativado com sucesso.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async deactivate(): Promise<void> {
    const current = this.product();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      const updated = await this.catalogService.deactivateProduct(current.id);
      await this.applyLoadedProduct(updated);
      this.successMessage.set('Produto inativado.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async archive(): Promise<void> {
    const current = this.product();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      const updated = await this.catalogService.archiveProduct(current.id);
      this.confirmArchive.set(false);
      await this.applyLoadedProduct(updated);
      this.successMessage.set('Produto arquivado definitivamente.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async deleteDraft(): Promise<void> {
    const current = this.product();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      await this.catalogService.deleteDraftProduct(current.id);
      await this.router.navigateByUrl('/admin/produtos');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
      this.saving.set(false);
    }
  }

  protected async reloadCurrentProduct(): Promise<void> {
    const current = this.product();
    if (!current) return;
    try {
      const reloaded = await this.catalogService.getAdminProduct(current.id);
      await this.applyLoadedProduct(reloaded);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected async applyLoadedProduct(loaded: AdminProductDto): Promise<void> {
    this.product.set(loaded);

    if (loaded.family_id) {
      this.genera.set(await this.catalogService.listAdminGenera(loaded.family_id));
    } else {
      this.genera.set([]);
    }
    if (loaded.genus_id) {
      this.species.set(await this.catalogService.listAdminSpecies(loaded.genus_id));
    } else {
      this.species.set([]);
    }

    this.form.patchValue({
      commercial_name: loaded.commercial_name,
      sku: loaded.sku,
      slug: loaded.slug,
      description: loaded.description,
      modality: loaded.modality,
      family_id: loaded.family_id ?? '',
      genus_id: loaded.genus_id ?? '',
      species_id: loaded.species_id ?? '',
      cultivar: loaded.cultivar ?? '',
      hybrid: loaded.hybrid ?? '',
      variegation: loaded.variegation,
      cristation: loaded.cristation,
      light_care: loaded.light_care ?? '',
      watering_care: loaded.watering_care ?? '',
      price_regular: loaded.price_regular ?? '',
      price_promo: loaded.price_promo ?? '',
      cost_price: this.auth.isAdmin() ? (loaded.cost_price ?? '') : '',
      weight_grams: loaded.weight_grams,
      length_cm: loaded.length_cm ?? '',
      width_cm: loaded.width_cm ?? '',
      height_cm: loaded.height_cm ?? '',
    });

    if (loaded.has_ever_been_activated) {
      this.form.controls.modality.disable();
    } else {
      this.form.controls.modality.enable();
    }

    this.kitRows.set(
      loaded.kit_components.map((c) => ({
        component_id: c.component_id,
        quantity: c.quantity,
      })),
    );
    this.initialEntryQty = loaded.modality === 'UNIQUE' ? 1 : 5;
  }
}
