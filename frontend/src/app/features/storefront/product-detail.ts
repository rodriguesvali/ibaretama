import { HttpErrorResponse } from '@angular/common/http';
import {
  Component,
  DestroyRef,
  ElementRef,
  OnInit,
  computed,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { distinctUntilChanged, map } from 'rxjs';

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
  selector: 'app-product-detail',
  imports: [RouterLink, MatButtonModule],
  template: `
    <section class="space-y-6">
      <a
        routerLink="/catalogo"
        class="inline-flex items-center gap-1 text-xs font-semibold text-[#264332] no-underline hover:underline"
      >
        ← Voltar para o catálogo
      </a>

      @if (loading()) {
        <div role="status" aria-busy="true" class="grid grid-cols-1 md:grid-cols-2 gap-6">
          <div class="aspect-square rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
          <div class="space-y-3">
            <div class="h-10 rounded-xl bg-[#EAE2D6] animate-pulse"></div>
            <div class="h-28 rounded-xl bg-[#EAE2D6] animate-pulse"></div>
          </div>
        </div>
      } @else if (notFound()) {
        <div role="status" class="iba-card p-10 text-center space-y-3">
          <h1 class="font-display text-3xl font-semibold m-0">Produto não encontrado</h1>
          <p class="text-sm text-[#526256] m-0">
            Este produto pode estar indisponível ou não faz mais parte do catálogo público.
          </p>
          <a mat-flat-button routerLink="/catalogo" class="!rounded-full">Ver catálogo</a>
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-2xl border border-[#DFB6B2] bg-[#FAF0EE] p-5 text-sm text-[#7A2B24] space-y-3"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadProduct()">
            Tentar novamente
          </button>
        </div>
      } @else if (product(); as p) {
        <div class="grid grid-cols-1 md:grid-cols-2 gap-7 items-start">
          <!-- Galeria 1-6 fotos + zoom acessivel -->
          <div class="space-y-3">
            @if (selectedImage(); as activeImg) {
              <div class="iba-card overflow-hidden">
                <button
                  type="button"
                  (click)="openZoom(activeImg, p.commercial_name)"
                  class="block w-full p-0 border-0 bg-[#EFE9DF] cursor-zoom-in focus:outline-none focus:ring-2 focus:ring-inset focus:ring-[#264332]"
                  aria-label="Ampliar fotografia do produto"
                >
                  <img
                    [src]="activeImg.url_800"
                    [attr.srcset]="
                      activeImg.url_300 + ' 300w, ' + activeImg.url_800 + ' 800w, ' + activeImg.url_1600 + ' 1600w'
                    "
                    sizes="(max-width: 767px) calc(100vw - 2.5rem), 560px"
                    [alt]="activeImg.alt_text || p.commercial_name"
                    fetchpriority="high"
                    decoding="async"
                    class="w-full aspect-square object-cover block"
                  />
                </button>
                <div
                  class="px-4 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs bg-[#F6F1E8] border-t border-[#E2D9CB]"
                >
                  <span data-testid="photo-representation-label" class="font-semibold text-[#1E2A22]">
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
                <ul class="grid grid-cols-6 gap-2 list-none p-0 m-0" aria-label="Miniaturas das fotos">
                  @for (img of p.images; track img.id; let idx = $index) {
                    <li class="m-0">
                      <button
                        type="button"
                        (click)="selectedIndex.set(idx)"
                        [attr.aria-current]="idx === selectedIndex() ? 'true' : null"
                        [attr.aria-label]="'Selecionar foto ' + (idx + 1)"
                        class="block w-full p-0 rounded-lg overflow-hidden border-2 cursor-pointer bg-[#EFE9DF] aspect-square"
                        [class.border-[#264332]]="idx === selectedIndex()"
                        [class.border-transparent]="idx !== selectedIndex()"
                      >
                        <img
                          [src]="img.url_300"
                          [alt]="img.alt_text || p.commercial_name"
                          loading="lazy"
                          decoding="async"
                          class="w-full h-full object-cover block"
                        />
                      </button>
                    </li>
                  }
                </ul>
              }
            }
          </div>

          <!-- Detalhes comerciais e botanicos -->
          <div class="space-y-4">
            <div class="space-y-2">
              <div class="flex flex-wrap items-center gap-2">
                <span
                  data-testid="product-availability-badge"
                  class="inline-block rounded-full px-3 py-0.5 text-xs font-semibold"
                  [class]="badge().cssClass"
                >
                  {{ badge().label }}
                </span>
                <span
                  class="rounded-full px-2.5 py-0.5 text-xs font-medium bg-[#F2ECE1] text-[#3B4B40]"
                >
                  {{ modalityText(p.modality) }}
                </span>
              </div>

              <h1 class="font-display text-3xl sm:text-4xl font-semibold text-[#1E2A22] m-0">
                {{ p.commercial_name }}
              </h1>
              <p class="text-xs text-[#6B7A6F] m-0">SKU: {{ p.sku }}</p>
            </div>

            <div class="iba-card p-5 space-y-3">
              <div class="flex flex-wrap items-baseline gap-2">
                @if (p.price_promo) {
                  <span class="text-sm text-[#857C71] line-through">
                    {{ formatPrice(p.price_regular) }}
                  </span>
                }
                <span data-testid="product-effective-price" class="text-3xl font-bold text-[#264332]">
                  {{ formatPrice(p.effective_price) }}
                </span>
              </div>

              <!-- Aviso obrigatorio raiz nua (LOG-01) -->
              <div
                data-testid="bare-root-notice"
                class="rounded-xl border border-[#C2D6C3] bg-[#EAF1EA] px-3.5 py-2.5 text-xs text-[#1E3B2A] font-medium flex items-start gap-2"
              >
                <span class="material-symbols-outlined text-[16px] shrink-0 mt-0.5" aria-hidden="true">
                  eco
                </span>
                <span>{{ p.shipping_notice }}</span>
              </div>

              <div class="pt-2 space-y-2">
                @if (p.availability === 'OUT_OF_STOCK') {
                  <p class="text-xs text-[#526256] m-0">
                    Produto esgotado no momento.
                  </p>
                } @else {
                  <div class="flex flex-wrap items-end gap-3">
                    @if (p.modality !== 'UNIQUE') {
                      <label class="grid gap-1 text-xs font-semibold text-[#3B4B40] w-20">
                        Quantidade
                        <input
                          id="product-qty-input"
                          type="number"
                          inputmode="numeric"
                          required
                          min="1"
                          max="20"
                          value="1"
                          [attr.aria-invalid]="quantity() === null"
                          [attr.aria-describedby]="quantity() === null ? 'quantity-error' : null"
                          (input)="onQuantityInput($event)"
                          class="iba-input px-2 py-2 text-sm text-center"
                        />
                      </label>
                    }
                    <button
                      mat-flat-button
                      type="button"
                      data-testid="add-to-cart-btn"
                      class="!rounded-full min-h-11 !px-3 grow sm:grow-0"
                      [disabled]="addingToCart() || quantity() === null"
                      (click)="addToCart(p)"
                    >
                      {{ addingToCart() ? 'Adicionando...' : 'Adicionar ao carrinho' }}
                    </button>
                  </div>

                  @if (quantity() === null) {
                    <p id="quantity-error" role="alert" class="text-sm text-[#843832] m-0">
                      Informe uma quantidade inteira de 1 a 20.
                    </p>
                  }
                  @if (cartFeedback()) {
                    <div
                      role="status"
                      data-testid="add-to-cart-feedback"
                      class="flex flex-wrap items-center gap-2 text-xs text-[#264332]"
                    >
                      <span>{{ cartFeedback() }}</span>
                      <a routerLink="/carrinho" class="font-semibold underline text-[#264332]">
                        Ver carrinho
                      </a>
                    </div>
                  }
                  @if (cartError()) {
                    <p role="alert" class="text-xs text-[#843832] m-0">{{ cartError() }}</p>
                  }
                }
              </div>
            </div>

            @if (p.description) {
              <div class="space-y-1.5">
                <h2 class="iba-eyebrow text-[#5B7260] m-0">Descrição</h2>
                <p class="text-sm text-[#3B4B40] m-0 whitespace-pre-line leading-relaxed">
                  {{ p.description }}
                </p>
              </div>
            }

            @if (p.modality === 'KIT' && p.kit_components.length > 0) {
              <div class="iba-card p-5 space-y-2">
                <h2 class="iba-eyebrow text-[#5B7260] m-0">Composição do kit</h2>
                <ul class="list-disc pl-5 m-0 text-sm text-[#3B4B40] space-y-1">
                  @for (comp of p.kit_components; track comp.component_id) {
                    <li>
                      {{ comp.quantity }}x {{ comp.component_name }}
                      <span class="text-xs text-[#6B7A6F]">({{ comp.component_sku }})</span>
                    </li>
                  }
                </ul>
              </div>
            }

            @if (p.modality !== 'KIT') {
              <dl
                class="iba-card p-5 grid grid-cols-2 gap-x-4 gap-y-2.5 text-xs m-0"
              >
                @if (p.family_name) {
                  <div>
                    <dt class="text-[#6B7A6F]">Família</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22]">{{ p.family_name }}</dd>
                  </div>
                }
                @if (p.genus_name) {
                  <div>
                    <dt class="text-[#6B7A6F]">Gênero</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22] italic">{{ p.genus_name }}</dd>
                  </div>
                }
                @if (p.species_name) {
                  <div>
                    <dt class="text-[#6B7A6F]">Espécie</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22] italic">{{ p.species_name }}</dd>
                  </div>
                }
                @if (p.cultivar) {
                  <div>
                    <dt class="text-[#6B7A6F]">Cultivar</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22]">'{{ p.cultivar }}'</dd>
                  </div>
                }
                @if (p.hybrid) {
                  <div>
                    <dt class="text-[#6B7A6F]">Híbrido</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22]">{{ p.hybrid }}</dd>
                  </div>
                }
                @if (p.variegation !== 'UNKNOWN') {
                  <div>
                    <dt class="text-[#6B7A6F]">Variegação</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22]">
                      {{ p.variegation === 'YES' ? 'Sim' : 'Não' }}
                    </dd>
                  </div>
                }
                @if (p.cristation !== 'UNKNOWN') {
                  <div>
                    <dt class="text-[#6B7A6F]">Cristatação</dt>
                    <dd class="m-0 font-semibold text-[#1E2A22]">
                      {{ p.cristation === 'YES' ? 'Sim' : 'Não' }}
                    </dd>
                  </div>
                }
                @if (p.light_care) {
                  <div class="col-span-2">
                    <dt class="text-[#6B7A6F]">Luminosidade</dt>
                    <dd class="m-0 text-[#1E2A22]">{{ p.light_care }}</dd>
                  </div>
                }
                @if (p.watering_care) {
                  <div class="col-span-2">
                    <dt class="text-[#6B7A6F]">Rega</dt>
                    <dd class="m-0 text-[#1E2A22]">{{ p.watering_care }}</dd>
                  </div>
                }
              </dl>
            }
          </div>
        </div>
      }
    </section>

    <dialog
      #zoomDialog
      aria-label="Ampliação da fotografia do produto"
      class="m-auto p-0 border-0 rounded-2xl shadow-2xl bg-[#FAF7F2] max-w-4xl w-[95vw] backdrop:bg-black/60"
      (click)="onZoomBackdropClick($event)"
      (close)="zoomState.set(null)"
    >
      @if (zoomState(); as z) {
        <div class="p-4 space-y-3">
          <div class="flex items-center justify-between gap-2">
            <span class="text-xs font-semibold text-[#3B4B40]">
              {{ repText(z.image.representation_kind) }}
            </span>
            <button
              mat-stroked-button
              type="button"
              (click)="closeZoom()"
              aria-label="Fechar ampliação"
            >
              Fechar
            </button>
          </div>
          <img
            [src]="z.image.url_1600"
            [alt]="z.image.alt_text || z.productName"
            class="w-full max-h-[80vh] object-contain rounded-xl bg-[#EFE9DF]"
          />
        </div>
      }
    </dialog>
  `,
})
export class ProductDetail implements OnInit {
  private readonly catalogService = inject(CatalogService);
  private readonly cartService = inject(CartService);
  private readonly route = inject(ActivatedRoute);
  private readonly destroyRef = inject(DestroyRef);
  private readonly zoomDialog = viewChild<ElementRef<HTMLDialogElement>>('zoomDialog');

  protected readonly product = signal<PublicProductDto | null>(null);
  protected readonly selectedIndex = signal(0);
  protected readonly loading = signal(true);
  protected readonly notFound = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly zoomState = signal<{ image: ProductImageDto; productName: string } | null>(
    null,
  );
  private currentSlug = '';

  protected readonly quantity = signal<number | null>(1);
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

  ngOnInit(): void {
    this.route.paramMap
      .pipe(
        map((params) => params.get('slug') ?? ''),
        distinctUntilChanged(),
        takeUntilDestroyed(this.destroyRef),
      )
      .subscribe((slug) => {
        this.currentSlug = slug;
        void this.loadProduct(slug);
      });
  }

  protected async loadProduct(slug = this.currentSlug): Promise<void> {
    this.loading.set(true);
    this.notFound.set(false);
    this.errorMessage.set(null);
    this.cartFeedback.set(null);
    this.cartError.set(null);
    try {
      const loaded = await this.catalogService.getPublicProductBySlug(slug);
      if (slug !== this.currentSlug) return;
      this.product.set(loaded);
      const primaryIdx = loaded.images.findIndex((img) => img.is_primary);
      this.selectedIndex.set(primaryIdx >= 0 ? primaryIdx : 0);
    } catch (err) {
      if (slug !== this.currentSlug) return;
      if (err instanceof HttpErrorResponse && err.status === 404) {
        this.notFound.set(true);
      } else {
        this.errorMessage.set(extractProblemDetail(err));
      }
    } finally {
      if (slug === this.currentSlug) {
        this.loading.set(false);
      }
    }
  }

  protected onQuantityInput(event: Event): void {
    const input = event.target as HTMLInputElement;
    this.quantity.set(input.validity.valid ? input.valueAsNumber : null);
    this.cartFeedback.set(null);
    this.cartError.set(null);
  }

  protected async addToCart(product: PublicProductDto): Promise<void> {
    const qty = product.modality === 'UNIQUE' ? 1 : this.quantity();
    if (qty === null) return;
    this.addingToCart.set(true);
    this.cartFeedback.set(null);
    this.cartError.set(null);
    const standId = this.route.snapshot.queryParamMap.get('stand_id');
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
    this.zoomState.set({ image, productName });
    const el = this.zoomDialog()?.nativeElement;
    if (el && !el.open) {
      el.showModal();
    }
  }

  protected closeZoom(): void {
    const el = this.zoomDialog()?.nativeElement;
    if (el?.open) {
      el.close();
    }
    this.zoomState.set(null);
  }

  protected onZoomBackdropClick(event: MouseEvent): void {
    const el = this.zoomDialog()?.nativeElement;
    if (el && event.target === el) {
      this.closeZoom();
    }
  }
}
