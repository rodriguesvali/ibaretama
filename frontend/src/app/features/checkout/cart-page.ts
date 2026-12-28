import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { Router, RouterLink } from '@angular/router';

import { extractProblemDetail, formatBrl, modalityLabel } from '../../shared/format-brl';
import { CartDivergenceDto, CartItemDto } from './cart.models';
import { CartService } from './cart.service';
import { ShippingQuoteResponseDto } from './checkout.models';
import { CheckoutService } from './checkout.service';
import { isRestrictedInAppWebView } from './webview-detect';

@Component({
  selector: 'app-cart-page',
  imports: [RouterLink, FormsModule, MatButtonModule],
  template: `
    <section class="space-y-6">
      <div class="flex flex-wrap items-end justify-between gap-2">
        <div class="space-y-1">
          <p class="iba-eyebrow text-[#5B7260] m-0">Sua seleção</p>
          <h1 class="font-display text-3xl sm:text-4xl font-semibold text-[#1E2A22] m-0">
            Meu carrinho
          </h1>
          <p class="text-xs text-[#526256] m-0 mt-1">
            Plantas enviadas exclusivamente em raiz nua. O estoque é reservado apenas na confirmação do pedido.
          </p>
        </div>
        <a
          routerLink="/catalogo"
          class="text-xs font-semibold text-[#264332] no-underline hover:underline"
        >
          ← Continuar explorando
        </a>
      </div>

      @if (inRestrictedWebView()) {
        <div
          role="alert"
          data-testid="webview-warning"
          class="rounded-2xl border border-[#E7CFA3] bg-[#FCF5E8] p-4 text-sm text-[#6B430C] space-y-1"
        >
          <p class="font-semibold m-0">
            Você está em um navegador interno de aplicativo (ex.: YouTube)
          </p>
          <p class="m-0 text-xs">
            Para fazer login com Google e concluir o pagamento sem bloqueios, toque no menu do aplicativo e selecione
            <strong>“Abrir no navegador”</strong> (Chrome ou Safari). Seu carrinho continuará salvo neste navegador.
          </p>
        </div>
      }

      @if (errorMessage()) {
        <div
          role="alert"
          data-testid="cart-error-banner"
          class="rounded-2xl border border-[#DFB6B2] bg-[#FAF0EE] p-4 text-sm text-[#7A2B24] flex flex-wrap items-center justify-between gap-2"
        >
          <span>{{ errorMessage() }}</span>
          <button mat-stroked-button type="button" (click)="reloadCart()">Atualizar carrinho</button>
        </div>
      }

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          <div class="h-24 rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
          <div class="h-24 rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
        </div>
      } @else if (cart() && items().length === 0) {
        <div
          role="status"
          data-testid="empty-cart-state"
          class="rounded-2xl border border-[#DDD3C3] bg-white px-6 py-12 text-center space-y-3 shadow-xs"
        >
          <div
            class="mx-auto w-14 h-14 rounded-full bg-[#EAF1EA] text-[#264332] flex items-center justify-center"
            aria-hidden="true"
          >
            <span class="material-symbols-outlined text-[28px]">shopping_bag</span>
          </div>
          <p class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
            Seu carrinho está vazio
          </p>
          <p class="text-sm text-[#526256] m-0 max-w-md mx-auto">
            Escolha uma suculenta no catálogo ou conheça os stands do jardim.
          </p>
          <div class="flex flex-wrap justify-center gap-2.5 pt-2">
            <a mat-flat-button routerLink="/" fragment="stands" class="!rounded-full !px-6">Ver stands</a>
            <a mat-stroked-button routerLink="/catalogo" class="!rounded-full !px-6">
              Explorar catálogo
            </a>
          </div>
        </div>
      } @else if (cart()) {
        @if (hasDivergences()) {
          <div
            role="alert"
            data-testid="cart-divergences-banner"
            class="rounded-2xl border border-[#E7CFA3] bg-[#FCF5E8] p-4 space-y-3"
          >
            <div class="space-y-1">
              <h2 class="text-sm font-semibold text-[#6B430C] m-0">
                Confira o que mudou no carrinho
              </h2>
              <p class="text-xs text-[#7A4F12] m-0">
                Nenhum item foi removido ou alterado silenciosamente. Revise as alterações abaixo antes de seguir para o checkout.
              </p>
            </div>

            <ul class="list-disc pl-5 m-0 text-xs text-[#6B430C] space-y-1">
              @for (div of divergences(); track div.product_id + div.kind) {
                <li>
                  {{ div.message }}
                  @if (div.previous_unit_price && div.current_unit_price) {
                    <span class="font-semibold">
                      ({{ formatPrice(div.previous_unit_price) }} → {{ formatPrice(div.current_unit_price) }})
                    </span>
                  }
                </li>
              }
            </ul>

            @if (requiresAcceptance() && !hasBlockingDivergences()) {
              <button
                mat-flat-button
                type="button"
                data-testid="accept-divergences-btn"
                class="!rounded-full"
                [disabled]="busy()"
                (click)="acceptDivergences()"
              >
                Aceitar novos valores e composição
              </button>
            }
          </div>
        }

        <div class="grid grid-cols-1 lg:grid-cols-3 gap-6 items-start">
          <!-- Lista de itens -->
          <div class="lg:col-span-2 space-y-3">
            @for (item of items(); track item.product_id) {
              <article
                class="iba-card p-4 flex flex-col sm:flex-row gap-4"
                [attr.data-testid]="'cart-item-' + item.sku"
              >
                <a
                  [routerLink]="['/produtos', item.slug]"
                  class="w-20 h-20 shrink-0 rounded-xl overflow-hidden bg-[#EFE9DF] border border-[#E2D9CB] block"
                >
                  @if (item.primary_image_url) {
                    <img
                      [src]="item.primary_image_url"
                      [alt]="item.commercial_name"
                      class="w-full h-full object-cover"
                    />
                  } @else {
                    <div class="w-full h-full flex items-center justify-center text-[11px] text-[#6B7A6F]">
                      Sem foto
                    </div>
                  }
                </a>

                <div class="flex-1 min-w-0 space-y-2">
                  <div class="flex flex-wrap items-start justify-between gap-2">
                    <div>
                      <a
                        [routerLink]="['/produtos', item.slug]"
                        class="font-display text-xl font-semibold text-[#1E2A22] no-underline hover:underline"
                      >
                        {{ item.commercial_name }}
                      </a>
                      <p class="text-xs text-[#6B7A6F] m-0">
                        SKU: {{ item.sku }} · {{ modalityText(item.modality) }}
                      </p>
                    </div>

                    <div class="text-right">
                      <p class="text-base font-bold text-[#264332] m-0">
                        {{ formatPrice(item.line_subtotal) }}
                      </p>
                      <p class="text-xs text-[#526256] m-0">
                        {{ formatPrice(item.current_unit_price ?? item.seen_unit_price) }} / un.
                      </p>
                    </div>
                  </div>

                  @if (item.modality === 'KIT' && item.kit_components.length > 0) {
                    <div class="rounded-xl bg-[#F6F1E8] border border-[#E2D9CB] px-3 py-1.5 text-xs text-[#3B4B40]">
                      <span class="font-semibold">Composição do kit:</span>
                      @for (comp of item.kit_components; track comp.component_id; let last = $last) {
                        <span>{{ comp.quantity }}x {{ comp.commercial_name }}{{ last ? '' : ', ' }}</span>
                      }
                    </div>
                  }

                  @if (item.divergences.length > 0) {
                    <ul class="list-disc pl-4 m-0 text-xs text-[#7A4F12] space-y-0.5">
                      @for (div of item.divergences; track div.kind) {
                        <li>{{ div.message }}</li>
                      }
                    </ul>
                  }

                  <div class="flex flex-wrap items-center justify-between gap-3 pt-1">
                    <div class="flex items-center gap-2">
                      <button
                        mat-stroked-button
                        type="button"
                        class="!rounded-full !min-w-11 !min-h-11"
                        [disabled]="busy() || item.quantity <= 1"
                        [attr.aria-label]="'Diminuir quantidade de ' + item.commercial_name"
                        (click)="changeQuantity(item, item.quantity - 1)"
                      >
                        −
                      </button>
                      <span
                        class="min-w-8 text-center text-sm font-semibold"
                        [attr.aria-label]="'Quantidade: ' + item.quantity"
                      >
                        {{ item.quantity }}
                      </span>
                      <button
                        mat-stroked-button
                        type="button"
                        class="!rounded-full !min-w-11 !min-h-11"
                        [disabled]="
                          busy() ||
                          item.modality === 'UNIQUE' ||
                          item.quantity >= item.available_qty
                        "
                        [attr.aria-label]="'Aumentar quantidade de ' + item.commercial_name"
                        (click)="changeQuantity(item, item.quantity + 1)"
                      >
                        +
                      </button>
                      @if (item.modality === 'UNIQUE') {
                        <span class="text-[11px] text-[#6B7A6F]">Limite: 1 (exemplar único)</span>
                      }
                    </div>

                    <button
                      mat-button
                      type="button"
                      [disabled]="busy()"
                      (click)="removeItem(item)"
                    >
                      Remover
                    </button>
                  </div>
                </div>
              </article>
            }

            <div class="flex justify-end">
              <button
                mat-button
                type="button"
                [disabled]="busy()"
                (click)="clearAll()"
              >
                Esvaziar carrinho
              </button>
            </div>
          </div>

          <!-- Resumo + Simulador de frete por CEP -->
          <aside class="space-y-4">
            <div class="iba-card p-5 space-y-3">
              <h2 class="font-display text-xl font-semibold text-[#1E2A22] m-0">
                Simular frete (raiz nua)
              </h2>

              <form (ngSubmit)="simulateShipping()" class="flex gap-2">
                <label class="sr-only" for="cart-cep-input">CEP de destino</label>
                <input
                  id="cart-cep-input"
                  name="postalCode"
                  type="text"
                  inputmode="numeric"
                  maxlength="9"
                  placeholder="00000-000"
                  [ngModel]="postalCode()"
                  (ngModelChange)="postalCode.set($event)"
                  class="iba-input flex-1 min-w-0 px-3 py-2 text-sm"
                />
                <button
                  mat-stroked-button
                  type="submit"
                  class="!rounded-full"
                  [disabled]="shippingLoading()"
                >
                  {{ shippingLoading() ? 'Cotando...' : 'Calcular' }}
                </button>
              </form>

              @if (shippingError()) {
                <div
                  role="alert"
                  data-testid="shipping-quote-error"
                  class="rounded-xl border border-[#E7CFA3] bg-[#FCF5E8] p-2.5 text-xs text-[#6B430C]"
                >
                  {{ shippingError() }}
                </div>
              }

              @if (shippingQuote(); as sq) {
                <div data-testid="shipping-quote-result" class="space-y-2 text-xs">
                  <p class="text-[#1E3B2A] bg-[#EAF1EA] border border-[#C2D6C3] rounded-xl p-2.5 m-0">
                    {{ sq.bare_root_notice }}
                  </p>
                  <p class="text-[#526256] m-0">
                    Embalagem estimada: <strong>{{ sq.package.box_name }}</strong>
                    ({{ sq.package.gross_weight_grams }} g · {{ sq.package.outer_length_cm }}×{{ sq.package.outer_width_cm }}×{{ sq.package.outer_height_cm }} cm)
                  </p>
                  <ul class="space-y-1.5 list-none p-0 m-0">
                    @for (opt of sq.options; track opt.service_code) {
                      <li class="rounded-xl border border-[#E2D9CB] bg-[#FAF7F2] p-2.5 flex items-center justify-between gap-2">
                        <div>
                          <span class="font-semibold text-[#1E2A22]">{{ opt.service_name }}</span>
                          <span class="text-[#526256]"> ({{ opt.carrier }})</span>
                          <div class="text-[11px] text-[#6B7A6F]">
                            Prazo estimado: {{ opt.delivery_days }} dia(s) útil(eis)
                          </div>
                        </div>
                        <span class="font-bold text-[#264332]">
                          {{ formatPrice(opt.price) }}
                        </span>
                      </li>
                    }
                  </ul>
                </div>
              }
            </div>

            <div class="iba-card p-5 space-y-3 bg-[#F6F1E8]">
              <h2 class="font-display text-xl font-semibold text-[#1E2A22] m-0">
                Resumo do carrinho
              </h2>
              <div class="flex items-center justify-between text-sm">
                <span class="text-[#3B4B40]">Subtotal ({{ cart()?.total_units ?? 0 }} un.)</span>
                <span data-testid="cart-subtotal" class="text-lg font-bold text-[#264332]">
                  {{ formatPrice(cart()?.subtotal) }}
                </span>
              </div>
              <p class="text-xs text-[#526256] m-0">
                O valor definitivo do frete é confirmado na próxima etapa após selecionar seu endereço.
              </p>

              <button
                mat-flat-button
                type="button"
                data-testid="proceed-checkout-btn"
                class="w-full !rounded-full"
                [disabled]="busy() || cannotProceedToCheckout()"
                (click)="goToCheckout()"
              >
                Ir para o checkout
              </button>

              @if (cannotProceedToCheckout()) {
                <p class="text-xs text-[#7A4F12] m-0">
                  Resolva ou aceite as alterações acima para continuar ao checkout.
                </p>
              }
            </div>
          </aside>
        </div>
      }
    </section>
  `,
})
export class CartPage implements OnInit {
  private readonly cartService = inject(CartService);
  private readonly checkoutService = inject(CheckoutService);
  private readonly router = inject(Router);

  protected readonly cart = this.cartService.cart;
  protected readonly items = this.cartService.items;
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);

  protected readonly postalCode = signal('');
  protected readonly shippingLoading = signal(false);
  protected readonly shippingError = signal<string | null>(null);
  protected readonly shippingQuote = signal<ShippingQuoteResponseDto | null>(null);

  protected readonly inRestrictedWebView = signal(isRestrictedInAppWebView());

  protected readonly formatPrice = formatBrl;
  protected readonly modalityText = modalityLabel;

  protected readonly divergences = computed<CartDivergenceDto[]>(
    () => this.cart()?.divergences ?? [],
  );
  protected readonly hasBlockingDivergences = this.cartService.hasBlockingDivergences;
  protected readonly requiresAcceptance = this.cartService.requiresAcceptance;
  protected readonly hasDivergences = computed(
    () =>
      this.divergences().length > 0 ||
      this.hasBlockingDivergences() ||
      this.requiresAcceptance(),
  );
  protected readonly cannotProceedToCheckout = computed(
    () =>
      this.items().length === 0 ||
      this.hasBlockingDivergences() ||
      this.requiresAcceptance(),
  );

  async ngOnInit(): Promise<void> {
    await this.reloadCart();
  }

  protected async reloadCart(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      await this.cartService.loadCart();
    } catch (err) {
      this.errorMessage.set(
        extractProblemDetail(err, 'Não foi possível carregar o carrinho. Tente novamente.'),
      );
    } finally {
      this.loading.set(false);
    }
  }

  protected async changeQuantity(item: CartItemDto, nextQty: number): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      await this.cartService.updateItemQuantity(item.product_id, {
        quantity: nextQty,
        expected_version: this.cart()?.version ?? null,
      });
      this.shippingQuote.set(null);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
      await this.safeRefresh();
    } finally {
      this.busy.set(false);
    }
  }

  protected async removeItem(item: CartItemDto): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      await this.cartService.removeItem(item.product_id, this.cart()?.version);
      this.shippingQuote.set(null);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
      await this.safeRefresh();
    } finally {
      this.busy.set(false);
    }
  }

  protected async clearAll(): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      await this.cartService.clearCart(this.cart()?.version);
      this.shippingQuote.set(null);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }

  protected async acceptDivergences(): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      await this.cartService.acceptDivergences(this.cart()?.version);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
      await this.safeRefresh();
    } finally {
      this.busy.set(false);
    }
  }

  protected async simulateShipping(): Promise<void> {
    const cleaned = this.postalCode().replace(/\D/g, '');
    if (cleaned.length !== 8) {
      this.shippingError.set('Informe um CEP válido com 8 dígitos.');
      return;
    }

    this.shippingLoading.set(true);
    this.shippingError.set(null);
    try {
      const quote = await this.checkoutService.estimateShipping(cleaned);
      this.shippingQuote.set(quote);
    } catch (err) {
      this.shippingQuote.set(null);
      this.shippingError.set(extractProblemDetail(err));
    } finally {
      this.shippingLoading.set(false);
    }
  }

  protected async goToCheckout(): Promise<void> {
    await this.router.navigateByUrl('/checkout');
  }

  private async safeRefresh(): Promise<void> {
    try {
      await this.cartService.loadCart();
    } catch {
      // Keep original error banner visible
    }
  }
}
