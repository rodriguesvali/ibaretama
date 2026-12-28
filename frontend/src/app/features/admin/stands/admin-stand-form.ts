import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormBuilder, FormsModule, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';

import {
  extractProblemDetail,
  formatBrl,
  productStatusLabel,
  standStatusLabel,
} from '../../../shared/format-brl';
import { AdminProductDto } from '../../catalog/catalog.models';
import { AdminProductSearch } from '../admin-product-search';
import { AdminProductOptions } from '../admin-product-options';
import { CatalogService } from '../../catalog/catalog.service';
import { AdminStandDto } from '../../stands/stands.models';
import { StandsService } from '../../stands/stands.service';

@Component({
  selector: 'app-admin-stand-form',
  imports: [ReactiveFormsModule, FormsModule, RouterLink, MatButtonModule, AdminProductSearch],
  template: `
    <section class="space-y-6 max-w-3xl">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <a routerLink="/admin/stands" class="text-xs text-emerald-800 underline">
            ← Voltar para stands
          </a>
          <h1 class="text-2xl font-semibold mt-1 mb-0">
            @if (stand(); as s) {
              {{ s.title }}
            } @else {
              Novo stand virtual
            }
          </h1>
        </div>

        @if (stand(); as s) {
          <span
            class="rounded-full px-3 py-1 text-xs font-medium bg-emerald-100 text-emerald-900 border border-emerald-300"
          >
            {{ statusText(s.status) }}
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
        <form [formGroup]="form" (ngSubmit)="saveStand()" class="space-y-4">
          <fieldset class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <legend class="px-1 text-sm font-semibold">Informações do stand</legend>

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Título *
              <input
                type="text"
                formControlName="title"
                (blur)="suggestSlugIfEmpty()"
                class="rounded border border-neutral-300 px-3 py-2 text-sm"
                placeholder="Ex.: Stand Especiais da Semana"
              />
            </label>

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Slug da URL pública (/stands/...) *
              <input
                type="text"
                formControlName="slug"
                [readonly]="slugLocked()"
                class="rounded border border-neutral-300 px-3 py-2 text-sm read-only:bg-neutral-100"
                placeholder="stand-especiais-semana"
              />
            </label>
            @if (slugLocked()) {
              <p class="text-xs text-neutral-600 m-0">
                O slug fica imutável após a primeira publicação para preservar o link compartilhado.
              </p>
            }

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Descrição *
              <textarea
                rows="3"
                formControlName="description"
                class="rounded border border-neutral-300 px-3 py-2 text-sm"
                placeholder="Resumo da seleção de plantas deste stand"
              ></textarea>
            </label>

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Link do vídeo no YouTube (opcional)
              <input
                type="url"
                formControlName="youtube_url"
                class="rounded border border-neutral-300 px-3 py-2 text-sm"
                placeholder="https://youtu.be/..."
              />
            </label>
          </fieldset>

          <button
            mat-flat-button
            type="submit"
            [disabled]="saving() || form.invalid || stand()?.status === 'CLOSED'"
          >
            {{ saving() ? 'Salvando...' : stand() ? 'Salvar dados do stand' : 'Criar stand rascunho' }}
          </button>
        </form>

        @if (stand(); as s) {
          <!-- Link compartilhavel -->
          @if (s.status !== 'DRAFT') {
            <section class="rounded-lg border border-emerald-200 bg-emerald-50/60 p-4 space-y-2">
              <h2 class="text-sm font-semibold m-0">Link compartilhável do stand</h2>
              <div class="flex flex-wrap items-center gap-2">
                <code class="rounded bg-white border border-black/10 px-2.5 py-1.5 text-xs break-all">
                  {{ shareableUrl() }}
                </code>
                <button mat-stroked-button type="button" (click)="copyShareUrl()">
                  Copiar link
                </button>
                <a mat-button [routerLink]="['/stands', s.slug]">Ver página pública</a>
              </div>
            </section>
          }

          <!-- Capa do stand -->
          <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <h2 class="text-base font-semibold m-0">Fotografia de capa</h2>
            @if (s.cover_url_800; as cover) {
              <img
                [src]="cover"
                [alt]="'Capa do stand ' + s.title"
                class="w-full max-h-60 object-cover rounded border border-black/10"
              />
            } @else {
              <p class="text-xs text-neutral-600 m-0">
                Nenhuma capa enviada. A capa é obrigatória para publicar o stand.
              </p>
            }

            @if (s.status !== 'CLOSED') {
              <div class="flex flex-wrap gap-2">
                <label
                  class="inline-flex items-center justify-center rounded-full bg-emerald-700 text-white px-4 py-2 text-xs font-medium cursor-pointer hover:bg-emerald-800 focus-within:ring-2 focus-within:ring-emerald-600"
                >
                  <span>{{ saving() ? 'Enviando...' : 'Tirar foto de capa' }}</span>
                  <input
                    type="file"
                    accept="image/jpeg,image/png,image/webp"
                    capture="environment"
                    class="sr-only"
                    [disabled]="saving()"
                    (change)="onCoverSelected($event)"
                  />
                </label>

                <label
                  class="inline-flex items-center justify-center rounded-full border border-emerald-700 text-emerald-800 px-4 py-2 text-xs font-medium cursor-pointer hover:bg-emerald-50 focus-within:ring-2 focus-within:ring-emerald-600"
                >
                  <span>Escolher capa da galeria</span>
                  <input
                    type="file"
                    accept="image/jpeg,image/png,image/webp"
                    class="sr-only"
                    [disabled]="saving()"
                    (change)="onCoverSelected($event)"
                  />
                </label>
              </div>
            }
          </section>

          <!-- Produtos associados & ordenacao manual (DOM-05) -->
          <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <h2 class="text-base font-semibold m-0">Produtos no stand (ordem manual)</h2>

            @if (s.status !== 'CLOSED') {
              <app-admin-product-search
                [options]="productOptions"
                (failed)="errorMessage.set($event)"
                (pageLoaded)="selectedProductToAdd = ''"
              />
              <div class="flex flex-wrap gap-2">
                <select
                  [(ngModel)]="selectedProductToAdd"
                  aria-label="Selecionar produto para adicionar ao stand"
                  class="flex-1 min-w-[200px] rounded border border-neutral-300 px-2 py-2 text-sm bg-white"
                >
                  <option value="">Adicionar produto ao stand...</option>
                  @for (prod of availableToAdd(); track prod.id) {
                    <option [value]="prod.id">
                      {{ prod.commercial_name }} ({{ prod.sku }}) · {{ productStatusText(prod.status) }} · Saldo {{ prod.available_qty }}
                    </option>
                  }
                </select>
                <button
                  mat-stroked-button
                  type="button"
                  [disabled]="!selectedProductToAdd"
                  (click)="addProductItem()"
                >
                  Adicionar
                </button>
              </div>
            }

            @if (orderedProductIds().length === 0) {
              <p class="text-xs text-neutral-600 m-0">
                Nenhum produto associado ainda. Associe pelo menos 1 produto ativo com estoque
                disponível para publicar.
              </p>
            } @else {
              <ol class="list-none p-0 m-0 space-y-2">
                @for (pid of orderedProductIds(); track pid; let idx = $index) {
                  <li
                    class="rounded border border-black/10 p-2.5 flex flex-wrap items-center justify-between gap-2 text-sm"
                  >
                    <div class="min-w-0">
                      <span class="text-xs text-neutral-500 mr-2">#{{ idx + 1 }}</span>
                      @if (productById(pid); as prod) {
                        <span class="font-medium">{{ prod.commercial_name }}</span>
                        <span class="text-xs text-neutral-600 block">
                          {{ prod.sku }} · {{ formatPrice(prod.effective_price) }} ·
                          {{ productStatusText(prod.status) }} · Saldo: {{ prod.available_qty }}
                        </span>
                      } @else {
                        <span class="text-xs">{{ pid }}</span>
                      }
                    </div>

                    @if (s.status !== 'CLOSED') {
                      <div class="flex gap-1">
                        <button
                          mat-stroked-button
                          type="button"
                          [disabled]="idx === 0"
                          (click)="moveItem(idx, -1)"
                          [attr.aria-label]="'Subir item ' + (idx + 1)"
                        >
                          ↑
                        </button>
                        <button
                          mat-stroked-button
                          type="button"
                          [disabled]="idx === orderedProductIds().length - 1"
                          (click)="moveItem(idx, 1)"
                          [attr.aria-label]="'Descer item ' + (idx + 1)"
                        >
                          ↓
                        </button>
                        <button mat-stroked-button type="button" (click)="removeItem(idx)">
                          Remover
                        </button>
                      </div>
                    }
                  </li>
                }
              </ol>
            }

            @if (s.status !== 'CLOSED') {
              <button mat-flat-button type="button" [disabled]="saving()" (click)="saveItems()">
                Salvar ordem dos produtos
              </button>
            }
          </section>

          <!-- Ciclo de vida e duplicacao (DOM-06) -->
          <section class="rounded-lg border border-black/10 bg-white p-4 space-y-4">
            <h2 class="text-base font-semibold m-0">Publicação e ciclo de vida (DOM-06)</h2>

            <div class="flex flex-wrap gap-2">
              @if (s.status === 'DRAFT' || s.status === 'SUSPENDED') {
                <button mat-flat-button type="button" [disabled]="saving()" (click)="publish()">
                  {{ s.status === 'DRAFT' ? 'Publicar stand' : 'Reativar stand' }}
                </button>
              }

              @if (s.status === 'PUBLISHED') {
                <button mat-stroked-button type="button" [disabled]="saving()" (click)="suspend()">
                  Suspender vendas
                </button>
              }

              @if (s.status === 'PUBLISHED' || s.status === 'SUSPENDED') {
                <button
                  mat-stroked-button
                  type="button"
                  [disabled]="saving()"
                  (click)="confirmClose.set(true)"
                >
                  Encerrar definitivamente
                </button>
              }

              @if (s.status === 'DRAFT' && !s.has_ever_been_published) {
                <button mat-stroked-button type="button" [disabled]="saving()" (click)="deleteDraft()">
                  Excluir rascunho
                </button>
              }
            </div>

            @if (confirmClose()) {
              <div
                role="alertdialog"
                aria-label="Confirmar encerramento definitivo do stand"
                class="rounded border border-amber-400 bg-amber-50 p-3 text-sm space-y-2"
              >
                <p class="m-0 font-medium text-amber-950">
                  Encerrar este stand é definitivo e não pode ser revertido. A URL permanecerá
                  acessível informando o encerramento. Confirma?
                </p>
                <div class="flex gap-2">
                  <button mat-flat-button type="button" [disabled]="saving()" (click)="closeStand()">
                    Sim, encerrar stand
                  </button>
                  <button mat-stroked-button type="button" (click)="confirmClose.set(false)">
                    Cancelar
                  </button>
                </div>
              </div>
            }

            <div class="border-t border-black/10 pt-3 space-y-2">
              <h3 class="text-xs font-semibold uppercase tracking-wide text-neutral-600 m-0">
                Duplicar como novo rascunho
              </h3>
              <div class="flex flex-wrap gap-2">
                <input
                  type="text"
                  [(ngModel)]="duplicateSlug"
                  placeholder="Novo slug (ex.: stand-semana-02)"
                  aria-label="Slug para o stand duplicado"
                  class="flex-1 min-w-[200px] rounded border border-neutral-300 px-3 py-1.5 text-sm"
                />
                <button
                  mat-stroked-button
                  type="button"
                  [disabled]="saving() || !duplicateSlug.trim()"
                  (click)="duplicate()"
                >
                  Duplicar stand
                </button>
              </div>
            </div>
          </section>
        }
      }
    </section>
  `,
})
export class AdminStandForm implements OnInit {
  private readonly fb = inject(FormBuilder);
  private readonly standsService = inject(StandsService);
  private readonly catalogService = inject(CatalogService);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly stand = signal<AdminStandDto | null>(null);
  protected readonly productOptions = new AdminProductOptions(this.catalogService);
  protected readonly orderedProductIds = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected readonly saving = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly successMessage = signal<string | null>(null);
  protected readonly confirmClose = signal(false);

  protected selectedProductToAdd = '';
  protected duplicateSlug = '';

  protected readonly statusText = standStatusLabel;
  protected readonly productStatusText = productStatusLabel;
  protected readonly formatPrice = formatBrl;

  protected readonly form = this.fb.nonNullable.group({
    title: ['', [Validators.required]],
    slug: ['', [Validators.required]],
    description: [''],
    youtube_url: [''],
  });

  protected readonly slugLocked = computed(
    () => this.stand()?.has_ever_been_published === true,
  );

  protected readonly availableToAdd = computed(() => {
    const selected = new Set(this.orderedProductIds());
    return this.productOptions.products().filter(
      (p) => p.status !== 'ARCHIVED' && !selected.has(p.id),
    );
  });

  protected shareableUrl(): string {
    const slug = this.stand()?.slug ?? '';
    const origin = typeof window !== 'undefined' ? window.location.origin : '';
    return `${origin}/stands/${slug}`;
  }

  protected productById(id: string): AdminProductDto | undefined {
    return this.productOptions.product(id);
  }

  async ngOnInit(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const id = this.route.snapshot.paramMap.get('id');
      if (id) {
        const loaded = await this.standsService.getAdminStand(id);
        this.applyStand(loaded);
        await Promise.all([
          this.productOptions.load(''),
          this.productOptions.loadSelected(loaded.items.map((item) => item.product_id)),
        ]);
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }



  protected suggestSlugIfEmpty(): void {
    if (this.slugLocked() || this.form.controls.slug.value.trim()) return;
    const slug = this.form.controls.title.value
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '');
    if (slug) this.form.controls.slug.setValue(slug);
  }

  protected async saveStand(): Promise<void> {
    if (this.form.invalid) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      const raw = this.form.getRawValue();
      const payload = {
        title: raw.title.trim(),
        slug: raw.slug.trim(),
        description: raw.description.trim(),
        youtube_url: raw.youtube_url.trim() || null,
      };
      const existing = this.stand();
      if (existing) {
        const updated = await this.standsService.updateStand(existing.id, payload);
        this.applyStand(updated);
        this.successMessage.set('Stand atualizado com sucesso.');
      } else {
        const created = await this.standsService.createStand(payload);
        this.applyStand(created);
        await this.productOptions.load('');
        this.successMessage.set('Stand rascunho criado.');
        await this.router.navigate(['/admin/stands', created.id], { replaceUrl: true });
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async onCoverSelected(event: Event): Promise<void> {
    const inputEl = event.target as HTMLInputElement;
    const file = inputEl.files?.[0];
    inputEl.value = '';
    const current = this.stand();
    if (!file || !current) return;

    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      const updated = await this.standsService.uploadStandCover(current.id, file);
      this.applyStand(updated);
      this.successMessage.set('Capa enviada e processada em WebP.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected addProductItem(): void {
    if (!this.selectedProductToAdd) return;
    this.orderedProductIds.update((ids) => [...ids, this.selectedProductToAdd]);
    this.selectedProductToAdd = '';
  }

  protected moveItem(index: number, delta: -1 | 1): void {
    const list = [...this.orderedProductIds()];
    const next = index + delta;
    if (next < 0 || next >= list.length) return;
    [list[index], list[next]] = [list[next], list[index]];
    this.orderedProductIds.set(list);
  }

  protected removeItem(index: number): void {
    this.orderedProductIds.update((ids) => ids.filter((_, i) => i !== index));
  }

  protected async saveItems(): Promise<void> {
    const current = this.stand();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      const updated = await this.standsService.setStandItems(
        current.id,
        this.orderedProductIds(),
      );
      this.applyStand(updated);
      this.successMessage.set('Produtos e ordem do stand salvos.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async publish(): Promise<void> {
    const current = this.stand();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    this.successMessage.set(null);
    try {
      const updated = await this.standsService.publishStand(current.id);
      this.applyStand(updated);
      this.successMessage.set('Stand publicado e pronto para compartilhamento!');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async suspend(): Promise<void> {
    const current = this.stand();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      const updated = await this.standsService.suspendStand(current.id);
      this.applyStand(updated);
      this.successMessage.set('Stand suspenso. A URL continua ativa sem compras.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async closeStand(): Promise<void> {
    const current = this.stand();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      const updated = await this.standsService.closeStand(current.id);
      this.confirmClose.set(false);
      this.applyStand(updated);
      this.successMessage.set('Stand encerrado definitivamente.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async deleteDraft(): Promise<void> {
    const current = this.stand();
    if (!current) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      await this.standsService.deleteDraftStand(current.id);
      await this.router.navigateByUrl('/admin/stands');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
      this.saving.set(false);
    }
  }

  protected async duplicate(): Promise<void> {
    const current = this.stand();
    const slug = this.duplicateSlug.trim();
    if (!current || !slug) return;
    this.saving.set(true);
    this.errorMessage.set(null);
    try {
      const copy = await this.standsService.duplicateStand(current.id, slug);
      this.duplicateSlug = '';
      this.applyStand(copy);
      this.successMessage.set('Stand duplicado como novo rascunho.');
      await this.router.navigate(['/admin/stands', copy.id], { replaceUrl: true });
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.saving.set(false);
    }
  }

  protected async copyShareUrl(): Promise<void> {
    const url = this.shareableUrl();
    try {
      await navigator.clipboard.writeText(url);
      this.successMessage.set('Link do stand copiado para a área de transferência.');
    } catch {
      this.successMessage.set(`Link do stand: ${url}`);
    }
  }

  private applyStand(loaded: AdminStandDto): void {
    this.stand.set(loaded);
    this.orderedProductIds.set(loaded.items.map((i) => i.product_id));
    this.form.patchValue({
      title: loaded.title,
      slug: loaded.slug,
      description: loaded.description,
      youtube_url: loaded.youtube_url ?? '',
    });
  }
}
