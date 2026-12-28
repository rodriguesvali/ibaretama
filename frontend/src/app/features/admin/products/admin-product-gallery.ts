import { Component, effect, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { extractProblemDetail, representationLabel } from '../../../shared/format-brl';
import {
  ImageRepresentationKind,
  ProductImageDto,
  ProductModality,
  ProductStatus,
} from '../../catalog/catalog.models';
import { CatalogService } from '../../catalog/catalog.service';

@Component({
  selector: 'app-admin-product-gallery',
  imports: [FormsModule, MatButtonModule],
  template: `
    <section class="rounded-lg border border-black/10 bg-white p-4 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 class="text-base font-semibold m-0">Galeria de fotos ({{ images().length }} / 6)</h2>
          <p class="text-xs text-neutral-600 m-0">
            JPEG, PNG ou WebP até 15 MB. Processadas automaticamente em WebP sem metadados EXIF.
          </p>
        </div>

        @if (modality() === 'UNIQUE') {
          <span
            class="rounded px-2 py-0.5 text-xs font-medium bg-amber-100 text-amber-900 border border-amber-300"
          >
            Exemplar único exige foto real
          </span>
        }
      </div>

      @if (errorMessage()) {
        <div
          role="alert"
          class="rounded border border-red-300 bg-red-50 p-3 text-xs text-red-900"
        >
          {{ errorMessage() }}
        </div>
      }

      @if (status() !== 'ARCHIVED' && images().length < 6) {
        <div class="rounded border border-neutral-200 bg-neutral-50 p-3 space-y-3">
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Tipo de apresentação (DOM-03)
              <select
                [(ngModel)]="representationKind"
                [disabled]="modality() === 'UNIQUE'"
                class="rounded border border-neutral-300 px-2 py-2 text-sm bg-white disabled:bg-neutral-100"
              >
                <option value="REAL">Foto real do exemplar</option>
                @if (modality() !== 'UNIQUE') {
                  <option value="REPRESENTATIVE">Imagem representativa</option>
                }
              </select>
            </label>

            <label class="flex flex-col gap-1 text-xs font-medium text-neutral-700">
              Texto alternativo (acessibilidade)
              <input
                type="text"
                [(ngModel)]="altText"
                placeholder="Ex.: Vista superior da roseta em luz natural"
                class="rounded border border-neutral-300 px-3 py-2 text-sm"
              />
            </label>
          </div>

          <div class="flex flex-wrap gap-2">
            <label
              class="inline-flex items-center justify-center rounded-full bg-emerald-700 text-white px-4 py-2 text-xs font-medium cursor-pointer hover:bg-emerald-800 focus-within:ring-2 focus-within:ring-emerald-600"
            >
              <span>{{ uploading() ? 'Enviando...' : 'Tirar foto (câmera)' }}</span>
              <input
                type="file"
                accept="image/jpeg,image/png,image/webp"
                capture="environment"
                class="sr-only"
                [disabled]="uploading()"
                (change)="onFileSelected($event)"
              />
            </label>

            <label
              class="inline-flex items-center justify-center rounded-full border border-emerald-700 text-emerald-800 px-4 py-2 text-xs font-medium cursor-pointer hover:bg-emerald-50 focus-within:ring-2 focus-within:ring-emerald-600"
            >
              <span>Escolher da galeria</span>
              <input
                type="file"
                accept="image/jpeg,image/png,image/webp"
                class="sr-only"
                [disabled]="uploading()"
                (change)="onFileSelected($event)"
              />
            </label>
          </div>
        </div>
      }

      @if (images().length === 0) {
        <p class="text-xs text-neutral-600 m-0">
          Nenhuma foto enviada ainda. Envie pelo menos 1 foto para poder ativar este produto.
        </p>
      } @else {
        <ul role="list" class="list-none p-0 m-0 grid grid-cols-1 sm:grid-cols-2 gap-3">
          @for (img of images(); track img.id; let idx = $index) {
            <li class="rounded-lg border border-black/10 p-2.5 flex flex-col gap-2 bg-white">
              <div class="flex gap-3 items-start">
                <img
                  [src]="img.url_300"
                  [alt]="img.alt_text || 'Foto do produto'"
                  class="w-20 h-20 rounded object-cover shrink-0 bg-neutral-100"
                />
                <div class="min-w-0 space-y-1 text-xs">
                  <div class="flex flex-wrap gap-1">
                    @if (img.is_primary) {
                      <span
                        class="rounded px-2 py-0.5 font-medium bg-emerald-100 text-emerald-900"
                      >
                        Principal
                      </span>
                    }
                    <span class="rounded px-2 py-0.5 bg-neutral-100 text-neutral-700">
                      #{{ idx + 1 }}
                    </span>
                  </div>
                  <p class="m-0 text-neutral-700">{{ kindLabel(img.representation_kind) }}</p>
                  @if (img.alt_text) {
                    <p class="m-0 text-neutral-500 truncate">{{ img.alt_text }}</p>
                  }
                </div>
              </div>

              @if (status() !== 'ARCHIVED') {
                <div class="flex flex-wrap gap-1.5 pt-1 border-t border-black/5">
                  @if (!img.is_primary) {
                    <button
                      mat-stroked-button
                      type="button"
                      [disabled]="uploading()"
                      (click)="setPrimary(img.id)"
                    >
                      Principal
                    </button>
                  }
                  <button
                    mat-stroked-button
                    type="button"
                    [disabled]="uploading() || idx === 0"
                    (click)="move(idx, -1)"
                    [attr.aria-label]="'Mover foto ' + (idx + 1) + ' para cima'"
                  >
                    ↑
                  </button>
                  <button
                    mat-stroked-button
                    type="button"
                    [disabled]="uploading() || idx === images().length - 1"
                    (click)="move(idx, 1)"
                    [attr.aria-label]="'Mover foto ' + (idx + 1) + ' para baixo'"
                  >
                    ↓
                  </button>
                  <label
                    class="inline-flex items-center rounded border border-neutral-300 px-2.5 py-1 text-xs cursor-pointer hover:bg-neutral-50 focus-within:ring-2 focus-within:ring-emerald-600"
                  >
                    Substituir
                    <input
                      type="file"
                      accept="image/jpeg,image/png,image/webp"
                      class="sr-only"
                      [disabled]="uploading()"
                      (change)="onReplaceSelected($event, img)"
                    />
                  </label>
                  <button
                    mat-stroked-button
                    type="button"
                    [disabled]="uploading() || (status() === 'ACTIVE' && images().length <= 1)"
                    (click)="removeImage(img.id)"
                  >
                    Remover
                  </button>
                </div>
              }
            </li>
          }
        </ul>
      }
    </section>
  `,
})
export class AdminProductGallery {
  private readonly catalogService = inject(CatalogService);

  readonly productId = input.required<string>();
  readonly modality = input.required<ProductModality>();
  readonly status = input.required<ProductStatus>();
  readonly images = input.required<ProductImageDto[]>();

  readonly changed = output<void>();

  protected readonly uploading = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected representationKind: ImageRepresentationKind = 'REAL';
  protected altText = '';

  protected readonly kindLabel = representationLabel;

  constructor() {
    effect(() => {
      if (this.modality() === 'UNIQUE') {
        this.representationKind = 'REAL';
      }
    });
  }

  protected async onFileSelected(event: Event): Promise<void> {
    const inputEl = event.target as HTMLInputElement;
    const file = inputEl.files?.[0];
    inputEl.value = '';
    if (!file) return;

    this.uploading.set(true);
    this.errorMessage.set(null);
    try {
      const kind: ImageRepresentationKind =
        this.modality() === 'UNIQUE' ? 'REAL' : this.representationKind;
      await this.catalogService.uploadProductImage(
        this.productId(),
        file,
        kind,
        this.altText.trim(),
        this.images().length === 0,
      );
      this.altText = '';
      this.changed.emit();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.uploading.set(false);
    }
  }

  protected async onReplaceSelected(event: Event, img: ProductImageDto): Promise<void> {
    const inputEl = event.target as HTMLInputElement;
    const file = inputEl.files?.[0];
    inputEl.value = '';
    if (!file) return;

    this.uploading.set(true);
    this.errorMessage.set(null);
    try {
      const kind: ImageRepresentationKind =
        this.modality() === 'UNIQUE' ? 'REAL' : img.representation_kind;
      await this.catalogService.replaceProductImage(
        this.productId(),
        img.id,
        file,
        kind,
        img.alt_text,
      );
      this.changed.emit();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.uploading.set(false);
    }
  }

  protected async setPrimary(imageId: string): Promise<void> {
    this.uploading.set(true);
    this.errorMessage.set(null);
    try {
      const ids = this.images().map((i) => i.id);
      await this.catalogService.reorderProductImages(this.productId(), ids, imageId);
      this.changed.emit();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.uploading.set(false);
    }
  }

  protected async move(index: number, delta: -1 | 1): Promise<void> {
    const list = [...this.images()];
    const nextIndex = index + delta;
    if (nextIndex < 0 || nextIndex >= list.length) return;
    [list[index], list[nextIndex]] = [list[nextIndex], list[index]];

    this.uploading.set(true);
    this.errorMessage.set(null);
    try {
      await this.catalogService.reorderProductImages(
        this.productId(),
        list.map((i) => i.id),
      );
      this.changed.emit();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.uploading.set(false);
    }
  }

  protected async removeImage(imageId: string): Promise<void> {
    this.uploading.set(true);
    this.errorMessage.set(null);
    try {
      await this.catalogService.deleteProductImage(this.productId(), imageId);
      this.changed.emit();
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.uploading.set(false);
    }
  }
}
