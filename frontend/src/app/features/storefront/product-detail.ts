import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialog, MatDialogModule } from '@angular/material/dialog';
import { ActivatedRoute, RouterLink } from '@angular/router';

import {
  availabilityBadge,
  extractProblemDetail,
  formatBrl,
  modalityLabel,
  representationLabel,
} from '../../shared/format-brl';
import { ProductImageDto, PublicProductDto } from '../catalog/catalog.models';
import { CatalogService } from '../catalog/catalog.service';
import { CartService } from '../checkout/cart.service';

@Component({
  selector: 'app-image-zoom-dialog',
  imports: [MatDialogModule, MatButtonModule],
  template: `
    <div class="p-3 sm:p-4 space-y-3 max-w-4xl">
      <div class="flex items-center justify-between gap-2">
        <span class="text-xs font-medium text-neutral-700">
          {{ repText(data.image.representation_kind) }}
        </span>
        <button mat-stroked-button type="button" mat-dialog-close aria-label="Fechar ampliação">
          Fechar
        </button>
      </div>
      <img
        [src]="data.image.url_1600"
        [alt]="data.image.alt_text || data.productName"
        class="w-full max-h-[80vh] object-contain rounded bg-neutral-100"
      />
    </div>
  `,
})
export class ImageZoomDialog {
  protected readonly data = inject<{ image: ProductImageDto; productName: string }>(
    MAT_DIALOG_DATA,
  );
  protected readonly repText = representationLabel;
}

@Component({
  selector: 'app-product-detail',
  imports: [RouterLink, MatButtonModule, MatDialogModule],
  template: `
    <section class="space-y-6">
      <a routerLink="/catalogo" class="text-xs text-emerald-800 underline">
        ← Voltar para o catálogo
      </a>

      @if (loading()) {
        <div role="status" aria-busy="true" class="grid grid-cols-1 md:grid-cols-2 gap-6">
          <div class="aspect-square rounded-lg bg-neutral-200 animate-pulse"></div>
          <div class="space-y-3">
            <div class="h-8 rounded bg-neutral-200 animate-pulse"></div>
            <div class="h-24 rounded bg-neutral-200 animate-pulse"></div>
          </div>
        </div>
      } @else if (notFound()) {
        <div
          role="status"
          class="rounded-lg border border-neutral-300 bg-white p-8 text-center space-y-3"
        >
          <h1 class="text-xl font-semibold m-0">Produto não encontrado</h1>
          <p class="text-sm text-neutral-600 m-0">
            Este produto pode estar indisponível ou não faz mais parte do catálogo público.
          </p>
          <a mat-flat-button routerLink="/catalogo">Ver catálogo</a>
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadProduct()">
            Tentar novamente
          </button>
        </div>
      } @else if (product(); as p) {
        <div class="grid grid-cols-1 md:grid-cols-2 gap-6 items-start">
          <!-- Galeria 1-6 fotos + zoom acessivel -->
          <div class="space-y-3">
            @if (selectedImage(); as activeImg) {
              <div class="rounded-lg border border-black/10 bg-white overflow-hidden">
                <button
                  type="button"
                  (click)="openZoom(activeImg, p.commercial_name)"
                  class="block w-full p-0 border-0 bg-neutral-100 cursor-zoom-in focus:outline-none focus:ring-2 focus:ring-inset focus:ring-emerald-700"
                  aria-label="Ampliar fotografia do produto"
                >
                  <img
                    [src]="activeImg.url_800"
                    [alt]="activeImg.alt_text || p.commercial_name"
                    class="w-full aspect-square object-cover block"
                  />
                </button>
                <div
                  class="px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs bg-neutral-50 border-t border-black/5"
                >
                  <span data-testid="photo-representation-label" class="font-medium text-neutral-800">
                    {{ repText(activeImg.representation_kind) }}
                  </span>
                  <button
                    mat-button
                    type="button"
                    (click)="openZoom(activeImg, p.commercial_name)"
                  >
                    Ampliar
                  </button>
                </div>
              </div>

              @if (p.images.length > 1) {
                <div class="grid grid-cols-6 gap-2" role="list" aria-label="Miniaturas das fotos">
                  @for (img of p.images; track img.id; let idx = $index) {
                    <button
                      type="button"
                      (click)="selectedIndex.set(idx)"
                      [attr.aria-current]="idx === selectedIndex() ? 'true' : null"
                      [attr.aria-label]="'Selecionar foto ' + (idx + 1)"
                      class="p-0 rounded overflow-hidden border-2 cursor-pointer bg-neutral-100 aspect-square"
                      [class.border-emerald-700]="idx === selectedIndex()"
                      [class.border-transparent]="idx !== selectedIndex()"
                    >
                      <img
                        [src]="img.url_300"
                        [alt]="img.alt_text || p.commercial_name"
                        class="w-full h-full object-cover block"
                      />
                    </button>
                  }
                </div>
              }
            }
          </div>

          <!-- Detalhes comerciais e botanicos -->
          <div class="space-y-4">
            <div class="space-y-2">
              <div class="flex flex-wrap items-center gap-2">
                <span
                  data-testid="product-availability-badge"
                  class="inline-block rounded-full px-3 py-0.5 text-xs font-medium"
                  [class]="badge().cssClass"
                >
                  {{ badge().label }}
                </span>
                <span class="rounded-full px-2.5 py-0.5 text-xs bg-neutral-100 text-neutral-700">
                  {{ modalityText(p.modality) }}
                </span>
              </div>

              <h1 class="text-2xl font-semibold m-0">{{ p.commercial_name }}</h1>
              <p class="text-xs text-neutral-500 m-0">SKU: {{ p.sku }}</p>
            </div>

            <div class="rounded-lg border border-black/10 bg-white p-4 space-y-2">
              <div class="flex flex-wrap items-baseline gap-2">
                @if (p.price_promo) {
                  <span class="text-sm text-neutral-500 line-through">
                    {{ formatPrice(p.price_regular) }}
                  </span>
                }
                <span data-testid="product-effective-price" class="text-2xl font-bold text-emerald-950">
                  {{ formatPrice(p.effective_price) }}
                </span>
              </div>

              <!-- Aviso obrigatorio raiz nua (LOG-01) -->
              <div
                data-testid="bare-root-notice"
                class="rounded border border-emerald-300 bg-emerald-50 px-3 py-2 text-xs text-emerald-950 font-medium"
              >
                {{ p.shipping_notice }}
              </div>

              <div class="pt-2 space-y-2">
                @if (p.availability === 'OUT_OF_STOCK') {
                  <p class="text-xs text-neutral-600 m-0">
                    Produto esgotado no momento.
                  </p>
                } @else {
                  <div class="flex flex-wrap items-center gap-2">
                    @if (p.modality !== 'UNIQUE') {
                      <label class="sr-only" for="product-qty-input">Quantidade</label>
                      <input
                        id="product-qty-input"
                        type="number"
                        min="1"
                        max="20"
                        [value]="quantity()"
                        (input)="onQuantityInput($event)"
                        class="w-20 rounded border border-neutral-300 px-2.5 py-2 text-sm text-center"
                      />
                    }
                    <button
                      mat-flat-button
                      type="button"
                      data-testid="add-to-cart-btn"
                      [disabled]="addingToCart()"
                      (click)="addToCart(p)"
                    >
                      {{ addingToCart() ? 'Adicionando...' : 'Adicionar ao carrinho' }}
                    </button>
                  </div>

                  @if (cartFeedback()) {
                    <div
                      role="status"
                      data-testid="add-to-cart-feedback"
                      class="flex flex-wrap items-center gap-2 text-xs text-emerald-900"
                    >
                      <span>{{ cartFeedback() }}</span>
                      <a routerLink="/carrinho" class="font-semibold underline text-emerald-900">
                        Ver carrinho
                      </a>
                    </div>
                  }
                  @if (cartError()) {
                    <p role="alert" class="text-xs text-red-800 m-0">{{ cartError() }}</p>
                  }
                }
              </div>
            </div>

            @if (p.description) {
              <div class="space-y-1">
                <h2 class="text-sm font-semibold m-0">Descrição</h2>
                <p class="text-sm text-neutral-700 m-0 whitespace-pre-line">{{ p.description }}</p>
              </div>
            }

            @if (p.modality === 'KIT' && p.kit_components.length > 0) {
              <div class="rounded-lg border border-black/10 bg-white p-4 space-y-2">
                <h2 class="text-sm font-semibold m-0">Composição do kit</h2>
                <ul class="list-disc pl-5 m-0 text-sm text-neutral-700 space-y-1">
                  @for (comp of p.kit_components; track comp.component_id) {
                    <li>
                      {{ comp.quantity }}x {{ comp.component_name }}
                      <span class="text-xs text-neutral-500">({{ comp.component_sku }})</span>
                    </li>
                  }
                </ul>
              </div>
            }

            @if (p.modality !== 'KIT') {
              <dl
                class="rounded-lg border border-black/10 bg-white p-4 grid grid-cols-2 gap-x-4 gap-y-2 text-xs m-0"
              >
                @if (p.family_name) {
                  <div>
                    <dt class="text-neutral-500">Família</dt>
                    <dd class="m-0 font-medium text-neutral-900">{{ p.family_name }}</dd>
                  </div>
                }
                @if (p.genus_name) {
                  <div>
                    <dt class="text-neutral-500">Gênero</dt>
                    <dd class="m-0 font-medium text-neutral-900 italic">{{ p.genus_name }}</dd>
                  </div>
                }
                @if (p.species_name) {
                  <div>
                    <dt class="text-neutral-500">Espécie</dt>
                    <dd class="m-0 font-medium text-neutral-900 italic">{{ p.species_name }}</dd>
                  </div>
                }
                @if (p.cultivar) {
                  <div>
                    <dt class="text-neutral-500">Cultivar</dt>
                    <dd class="m-0 font-medium text-neutral-900">'{{ p.cultivar }}'</dd>
                  </div>
                }
                @if (p.hybrid) {
                  <div>
                    <dt class="text-neutral-500">Híbrido</dt>
                    <dd class="m-0 font-medium text-neutral-900">{{ p.hybrid }}</dd>
                  </div>
                }
                @if (p.variegation !== 'UNKNOWN') {
                  <div>
                    <dt class="text-neutral-500">Variegação</dt>
                    <dd class="m-0 font-medium text-neutral-900">
                      {{ p.variegation === 'YES' ? 'Sim' : 'Não' }}
                    </dd>
                  </div>
                }
                @if (p.cristation !== 'UNKNOWN') {
                  <div>
                    <dt class="text-neutral-500">Cristatação</dt>
                    <dd class="m-0 font-medium text-neutral-900">
                      {{ p.cristation === 'YES' ? 'Sim' : 'Não' }}
                    </dd>
                  </div>
                }
                @if (p.light_care) {
                  <div class="col-span-2">
                    <dt class="text-neutral-500">Luminosidade</dt>
                    <dd class="m-0 text-neutral-900">{{ p.light_care }}</dd>
                  </div>
                }
                @if (p.watering_care) {
                  <div class="col-span-2">
                    <dt class="text-neutral-500">Rega</dt>
                    <dd class="m-0 text-neutral-900">{{ p.watering_care }}</dd>
                  </div>
                }
              </dl>
            }
          </div>
        </div>
      }
    </section>
  `,
})
export class ProductDetail implements OnInit {
  private readonly catalogService = inject(CatalogService);
  private readonly cartService = inject(CartService);
  private readonly route = inject(ActivatedRoute);
  private readonly dialog = inject(MatDialog);

  protected readonly product = signal<PublicProductDto | null>(null);
  protected readonly selectedIndex = signal(0);
  protected readonly loading = signal(true);
  protected readonly notFound = signal(false);
  protected readonly errorMessage = signal<string | null>(null);

  protected readonly quantity = signal(1);
  protected readonly addingToCart = signal(false);
  protected readonly cartFeedback = signal<string | null>(null);
  protected readonly cartError = signal<string | null>(null);

  protected readonly formatPrice = formatBrl;
  protected readonly modalityText = modalityLabel;
  protected readonly repText = representationLabel;

  protected readonly selectedImage = computed(() => {
    const imgs = this.product()?.images ?? [];
    return imgs[this.selectedIndex()] ?? imgs[0] ?? null;
  });

  protected readonly badge = computed(() => {
    const p = this.product();
    return availabilityBadge(p?.availability ?? 'OUT_OF_STOCK');
  });

  async ngOnInit(): Promise<void> {
    await this.loadProduct();
  }

  protected async loadProduct(): Promise<void> {
    const slug = this.route.snapshot.paramMap.get('slug') ?? '';
    this.loading.set(true);
    this.notFound.set(false);
    this.errorMessage.set(null);
    try {
      const loaded = await this.catalogService.getPublicProductBySlug(slug);
      this.product.set(loaded);
      const primaryIdx = loaded.images.findIndex((img) => img.is_primary);
      this.selectedIndex.set(primaryIdx >= 0 ? primaryIdx : 0);
    } catch (err) {
      if (err instanceof HttpErrorResponse && err.status === 404) {
        this.notFound.set(true);
      } else {
        this.errorMessage.set(extractProblemDetail(err));
      }
    } finally {
      this.loading.set(false);
    }
  }

  protected onQuantityInput(event: Event): void {
    const val = Number.parseInt((event.target as HTMLInputElement).value, 10);
    this.quantity.set(Number.isFinite(val) && val > 0 ? Math.min(val, 20) : 1);
  }

  protected async addToCart(product: PublicProductDto): Promise<void> {
    this.addingToCart.set(true);
    this.cartFeedback.set(null);
    this.cartError.set(null);
    const standId = this.route.snapshot.queryParamMap.get('stand_id');
    const qty = product.modality === 'UNIQUE' ? 1 : this.quantity();
    try {
      await this.cartService.addItem({
        product_id: product.id,
        quantity: qty,
        origin_stand_id: standId || null,
      });
      this.cartFeedback.set('Item adicionado ao carrinho.');
    } catch (err) {
      this.cartError.set(extractProblemDetail(err));
    } finally {
      this.addingToCart.set(false);
    }
  }

  protected openZoom(image: ProductImageDto, productName: string): void {
    this.dialog.open(ImageZoomDialog, {
      data: { image, productName },
      maxWidth: '95vw',
    });
  }
}
