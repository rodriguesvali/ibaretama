import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { Router, RouterLink } from '@angular/router';

import { extractProblemDetail, formatBrl, modalityLabel } from '../../shared/format-brl';
import { CartService } from './cart.service';
import {
  AddressDto,
  CheckoutQuoteResponseDto,
  ShippingQuoteResponseDto,
} from './checkout.models';
import { CheckoutService, generateIdempotencyKey } from './checkout.service';
import { EXTERNAL_REDIRECTOR } from './external-redirector';
import { isRestrictedInAppWebView } from './webview-detect';

const CURRENT_TERMS_VERSION = '2026-v1';

@Component({
  selector: 'app-checkout-page',
  imports: [RouterLink, FormsModule, MatButtonModule],
  template: `
    <section class="space-y-6">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 class="text-2xl font-semibold m-0">Checkout</h1>
          <p class="text-xs text-neutral-600 m-0 mt-1">
            Ibaretama — Loja única · Envio exclusivamente em raiz nua · Pagamento seguro via Mercado Pago Checkout Pro.
          </p>
        </div>
        <a routerLink="/carrinho" class="text-xs text-emerald-800 underline">
          ← Voltar para o carrinho
        </a>
      </div>

      @if (inRestrictedWebView()) {
        <div
          role="alert"
          data-testid="checkout-webview-warning"
          class="rounded-lg border border-amber-400 bg-amber-50 p-4 text-xs text-amber-950"
        >
          Para evitar bloqueios no redirecionamento do pagamento, recomendamos abrir esta página no navegador externo (Chrome ou Safari).
        </div>
      }

      @if (errorMessage()) {
        <div
          role="alert"
          data-testid="checkout-error-banner"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          @if (offerChangedConflict()) {
            <a mat-stroked-button routerLink="/carrinho">Revisar carrinho e aceitar alterações</a>
          }
        </div>
      }

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          <div class="h-32 rounded-lg bg-neutral-200 animate-pulse"></div>
          <div class="h-44 rounded-lg bg-neutral-200 animate-pulse"></div>
        </div>
      } @else if (cartItems().length === 0) {
        <div role="status" class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-3">
          <p class="text-base font-medium m-0">Nenhum item ativo no carrinho para fechar pedido.</p>
          <a mat-flat-button routerLink="/catalogo">Ir para o catálogo</a>
        </div>
      } @else if (hasCartDivergences()) {
        <div
          role="alert"
          data-testid="checkout-cart-blocked"
          class="rounded-lg border border-amber-400 bg-amber-50 p-5 space-y-3"
        >
          <h2 class="text-base font-semibold text-amber-950 m-0">
            Revise seu carrinho antes de finalizar
          </h2>
          <p class="text-sm text-amber-900 m-0">
            Existem divergências de preço, composição de kit ou estoque pendentes de aceite no carrinho.
          </p>
          <a mat-flat-button routerLink="/carrinho">Voltar ao carrinho para revisar</a>
        </div>
      } @else {
        <div class="grid grid-cols-1 lg:grid-cols-3 gap-6 items-start">
          <div class="lg:col-span-2 space-y-5">
            <!-- Passo 1: Endereco de entrega -->
            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-4">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="text-base font-semibold m-0">1. Endereço de entrega</h2>
                <button
                  mat-stroked-button
                  type="button"
                  (click)="showAddressForm.set(!showAddressForm())"
                >
                  {{ showAddressForm() ? 'Cancelar novo endereço' : '+ Novo endereço' }}
                </button>
              </div>

              @if (addresses().length === 0 && !showAddressForm()) {
                <p class="text-sm text-neutral-600 m-0">
                  Cadastre um endereço para calcular o frete definitivo em raiz nua.
                </p>
              }

              @if (addresses().length > 0) {
                <div class="space-y-2" role="radiogroup" aria-label="Endereços salvos">
                  @for (addr of addresses(); track addr.id) {
                    <label
                      class="block rounded border p-3 cursor-pointer text-sm transition-colors"
                      [class.border-emerald-700]="selectedAddressId() === addr.id"
                      [class.bg-emerald-50]="selectedAddressId() === addr.id"
                      [class.border-black/15]="selectedAddressId() !== addr.id"
                    >
                      <div class="flex items-start gap-2.5">
                        <input
                          type="radio"
                          name="selectedAddress"
                          [disabled]="confirming()"
                          [value]="addr.id"
                          [checked]="selectedAddressId() === addr.id"
                          (change)="selectAddress(addr.id)"
                          class="mt-1"
                        />
                        <div>
                          <div class="font-medium">{{ addr.recipient_name }}</div>
                          <div class="text-xs text-neutral-700">
                            {{ addr.street }}, {{ addr.number }}
                            @if (addr.complement) {
                              — {{ addr.complement }}
                            }
                            · {{ addr.neighborhood }}
                          </div>
                          <div class="text-xs text-neutral-600">
                            {{ addr.city }}/{{ addr.state }} — CEP {{ addr.postal_code }}
                          </div>
                        </div>
                      </div>
                    </label>
                  }
                </div>
              }

              @if (showAddressForm()) {
                <form
                  (ngSubmit)="saveNewAddress()"
                  data-testid="new-address-form"
                  class="rounded border border-black/10 bg-neutral-50 p-3 grid grid-cols-1 sm:grid-cols-2 gap-3 text-sm"
                >
                  <div class="sm:col-span-2">
                    <label class="block text-xs font-medium mb-1" for="addr-recipient">Destinatário</label>
                    <input
                      id="addr-recipient"
                      name="recipient"
                      required
                      [ngModel]="addrRecipient()"
                      (ngModelChange)="addrRecipient.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div>
                    <label class="block text-xs font-medium mb-1" for="addr-cep">CEP (8 dígitos)</label>
                    <input
                      id="addr-cep"
                      name="cep"
                      required
                      maxlength="9"
                      inputmode="numeric"
                      [ngModel]="addrPostalCode()"
                      (ngModelChange)="addrPostalCode.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div>
                    <label class="block text-xs font-medium mb-1" for="addr-state">UF (ex.: MG)</label>
                    <input
                      id="addr-state"
                      name="state"
                      required
                      maxlength="2"
                      [ngModel]="addrState()"
                      (ngModelChange)="addrState.set($event.toUpperCase())"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5 uppercase"
                    />
                  </div>
                  <div class="sm:col-span-2">
                    <label class="block text-xs font-medium mb-1" for="addr-street">Rua / Logradouro</label>
                    <input
                      id="addr-street"
                      name="street"
                      required
                      [ngModel]="addrStreet()"
                      (ngModelChange)="addrStreet.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div>
                    <label class="block text-xs font-medium mb-1" for="addr-number">Número</label>
                    <input
                      id="addr-number"
                      name="number"
                      required
                      [ngModel]="addrNumber()"
                      (ngModelChange)="addrNumber.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div>
                    <label class="block text-xs font-medium mb-1" for="addr-comp">Complemento</label>
                    <input
                      id="addr-comp"
                      name="complement"
                      [ngModel]="addrComplement()"
                      (ngModelChange)="addrComplement.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div>
                    <label class="block text-xs font-medium mb-1" for="addr-neigh">Bairro</label>
                    <input
                      id="addr-neigh"
                      name="neighborhood"
                      required
                      [ngModel]="addrNeighborhood()"
                      (ngModelChange)="addrNeighborhood.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div>
                    <label class="block text-xs font-medium mb-1" for="addr-city">Cidade</label>
                    <input
                      id="addr-city"
                      name="city"
                      required
                      [ngModel]="addrCity()"
                      (ngModelChange)="addrCity.set($event)"
                      class="w-full rounded border border-neutral-300 bg-white px-2.5 py-1.5"
                    />
                  </div>
                  <div class="sm:col-span-2 flex justify-end">
                    <button mat-flat-button type="submit" [disabled]="savingAddress()">
                      {{ savingAddress() ? 'Salvando...' : 'Salvar endereço' }}
                    </button>
                  </div>
                </form>
              }
            </section>

            <!-- Passo 2: Modalidade de frete homologada -->
            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="text-base font-semibold m-0">2. Frete homologado (raiz nua)</h2>
                @if (selectedAddress(); as addr) {
                  <button
                    mat-stroked-button
                    type="button"
                    [disabled]="quotingShipping() || confirming()"
                    (click)="quoteForAddress(addr)"
                  >
                    {{ quotingShipping() ? 'Cotando...' : 'Recotar frete' }}
                  </button>
                }
              </div>

              @if (!selectedAddress()) {
                <p class="text-xs text-neutral-600 m-0">
                  Selecione ou cadastre um endereço para visualizar as modalidades elegíveis.
                </p>
              } @else if (quotingShipping()) {
                <p role="status" class="text-xs text-neutral-600 m-0">
                  Consultando opções homologadas para envio em raiz nua...
                </p>
              } @else if (shippingError()) {
                <div role="alert" class="rounded border border-amber-300 bg-amber-50 p-3 text-xs text-amber-950">
                  {{ shippingError() }}
                </div>
              } @else if (shippingQuote(); as sq) {
                <div class="space-y-2" role="radiogroup" aria-label="Opções de frete">
                  @for (opt of sq.options; track opt.service_code) {
                    <label
                      class="block rounded border p-3 cursor-pointer text-sm"
                      [class.border-emerald-700]="selectedServiceCode() === opt.service_code"
                      [class.bg-emerald-50]="selectedServiceCode() === opt.service_code"
                      [class.border-black/15]="selectedServiceCode() !== opt.service_code"
                    >
                      <div class="flex items-center justify-between gap-2">
                        <div class="flex items-center gap-2.5">
                          <input
                            type="radio"
                            name="shippingService"
                            [disabled]="confirming()"
                            [value]="opt.service_code"
                            [checked]="selectedServiceCode() === opt.service_code"
                            (change)="selectShippingService(opt.service_code)"
                          />
                          <div>
                            <div class="font-medium">{{ opt.service_name }} ({{ opt.carrier }})</div>
                            <div class="text-xs text-neutral-600">
                              Prazo estimado: {{ opt.delivery_days }} dia(s) útil(eis)
                            </div>
                          </div>
                        </div>
                        <span class="font-semibold text-emerald-950">{{ formatPrice(opt.price) }}</span>
                      </div>
                    </label>
                  }
                </div>
              }
            </section>

            <!-- Passo 3: Revisao dos itens e termos -->
            <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
              <h2 class="text-base font-semibold m-0">3. Revisão dos itens</h2>
              <ul class="divide-y divide-black/10 list-none p-0 m-0 text-sm">
                @for (item of cartItems(); track item.product_id) {
                  <li class="py-2.5 flex items-start justify-between gap-3">
                    <div class="space-y-0.5">
                      <div class="font-medium">{{ item.quantity }}x {{ item.commercial_name }}</div>
                      <div class="text-xs text-neutral-500">
                        SKU: {{ item.sku }} · {{ modalityText(item.modality) }}
                      </div>
                      @if (item.modality === 'KIT' && item.kit_components.length > 0) {
                        <div class="text-xs text-neutral-600">
                          Composição:
                          @for (comp of item.kit_components; track comp.component_id; let last = $last) {
                            <span>{{ comp.quantity }}x {{ comp.commercial_name }}{{ last ? '' : ', ' }}</span>
                          }
                        </div>
                      }
                    </div>
                    <span class="font-medium text-emerald-950">
                      {{ formatPrice(item.line_subtotal) }}
                    </span>
                  </li>
                }
              </ul>
            </section>
          </div>

          <!-- Resumo definitivo + Confirmacao -->
          <aside class="rounded-lg border border-black/10 bg-white p-4 space-y-4">
            <h2 class="text-base font-semibold m-0">Resumo do pedido</h2>

            <div class="space-y-1.5 text-sm">
              <div class="flex justify-between">
                <span>Itens</span>
                <span>{{ formatPrice(checkoutQuote()?.items_subtotal ?? cart()?.subtotal) }}</span>
              </div>
              <div class="flex justify-between">
                <span>Frete</span>
                <span>
                  {{ checkoutQuote() ? formatPrice(checkoutQuote()!.shipping_amount) : 'Selecione acima' }}
                </span>
              </div>
              <div class="flex justify-between pt-2 border-t border-black/10 text-base font-bold text-emerald-950">
                <span>Total</span>
                <span data-testid="checkout-total">
                  {{ formatPrice(checkoutQuote()?.total_amount ?? cart()?.subtotal) }}
                </span>
              </div>
            </div>

            <div class="rounded border border-emerald-300 bg-emerald-50 p-3 text-xs text-emerald-950 space-y-1">
              <p class="font-semibold m-0">Aviso obrigatório — Envio em raiz nua (LOG-01)</p>
              <p class="m-0">
                {{
                  checkoutQuote()?.bare_root_notice ??
                    'Suculentas enviadas exclusivamente em raiz nua, sem vaso e sem substrato.'
                }}
              </p>
            </div>

            <div class="space-y-2.5 text-xs">
              <label class="flex items-start gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  data-testid="bare-root-checkbox"
                  [checked]="bareRootAcknowledged()"
                  (change)="bareRootAcknowledged.set($any($event.target).checked)"
                  class="mt-0.5"
                />
                <span>
                  Estou ciente de que todas as plantas são enviadas exclusivamente em <strong>raiz nua</strong>.
                </span>
              </label>

              <label class="flex items-start gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  data-testid="terms-checkbox"
                  [checked]="termsAccepted()"
                  (change)="termsAccepted.set($any($event.target).checked)"
                  class="mt-0.5"
                />
                <span>
                  Li e aceito os termos comerciais, política de atendimento e validade da reserva de estoque da loja Ibaretama ({{ termsVersion }}).
                </span>
              </label>
            </div>

            <p class="text-[11px] text-neutral-600 m-0">
              Você será redirecionado ao ambiente seguro do <strong>Mercado Pago (Checkout Pro)</strong> (PIX ou cartão em até 3x). Nenhum dado de cartão é coletado neste site.
            </p>

            <button
              mat-flat-button
              type="button"
              data-testid="confirm-checkout-btn"
              class="w-full"
              [disabled]="!canConfirm() || confirming()"
              (click)="confirmOrder()"
            >
              {{ confirming() ? 'Reservando e preparando pagamento...' : 'Confirmar pedido e ir para o pagamento' }}
            </button>
          </aside>
        </div>
      }
    </section>
  `,
})
export class CheckoutPage implements OnInit {
  private readonly cartService = inject(CartService);
  private readonly checkoutService = inject(CheckoutService);
  private readonly router = inject(Router);
  private readonly redirectExternal = inject(EXTERNAL_REDIRECTOR);

  protected readonly termsVersion = CURRENT_TERMS_VERSION;
  protected readonly inRestrictedWebView = signal(isRestrictedInAppWebView());

  protected readonly cart = this.cartService.cart;
  protected readonly cartItems = this.cartService.items;
  protected readonly hasCartDivergences = computed(
    () =>
      this.cartService.hasBlockingDivergences() || this.cartService.requiresAcceptance(),
  );

  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly offerChangedConflict = signal(false);

  protected readonly addresses = signal<AddressDto[]>([]);
  protected readonly selectedAddressId = signal<string | null>(null);
  protected readonly showAddressForm = signal(false);
  protected readonly savingAddress = signal(false);

  // New address fields
  protected readonly addrRecipient = signal('');
  protected readonly addrPostalCode = signal('');
  protected readonly addrStreet = signal('');
  protected readonly addrNumber = signal('');
  protected readonly addrComplement = signal('');
  protected readonly addrNeighborhood = signal('');
  protected readonly addrCity = signal('');
  protected readonly addrState = signal('');

  protected readonly quotingShipping = signal(false);
  protected readonly shippingError = signal<string | null>(null);
  protected readonly shippingQuote = signal<ShippingQuoteResponseDto | null>(null);
  protected readonly selectedServiceCode = signal<string | null>(null);
  protected readonly checkoutQuote = signal<CheckoutQuoteResponseDto | null>(null);

  protected readonly bareRootAcknowledged = signal(false);
  protected readonly termsAccepted = signal(false);
  protected readonly confirming = signal(false);

  // Single idempotency key per confirmed CheckoutQuote attempt (COM-03)
  private currentAttemptIdempotencyKey: string | null = null;
  private currentAttemptQuoteId: string | null = null;

  protected readonly formatPrice = formatBrl;
  protected readonly modalityText = modalityLabel;

  protected readonly selectedAddress = computed(
    () => this.addresses().find((a) => a.id === this.selectedAddressId()) ?? null,
  );

  protected readonly canConfirm = computed(
    () =>
      !this.loading() &&
      !this.confirming() &&
      !this.quotingShipping() &&
      this.checkoutQuote() !== null &&
      this.bareRootAcknowledged() &&
      this.termsAccepted() &&
      !this.hasCartDivergences(),
  );

  async ngOnInit(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const [loadedCart, loadedAddresses] = await Promise.all([
        this.cartService.loadCart(),
        this.checkoutService.listAddresses(),
      ]);
      this.addresses.set(loadedAddresses);

      if (loadedCart.items.length > 0 && !loadedCart.has_blocking_divergences && !loadedCart.requires_acceptance) {
        const defaultAddr =
          loadedAddresses.find((a) => a.is_default) ?? loadedAddresses[0] ?? null;
        if (defaultAddr) {
          this.selectedAddressId.set(defaultAddr.id);
          await this.quoteForAddress(defaultAddr);
        } else {
          this.showAddressForm.set(true);
        }
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }

  protected async selectAddress(addressId: string): Promise<void> {
    if (this.confirming()) return;
    this.selectedAddressId.set(addressId);
    const addr = this.addresses().find((a) => a.id === addressId);
    if (addr) {
      await this.quoteForAddress(addr);
    }
  }

  protected async saveNewAddress(): Promise<void> {
    const cep = this.addrPostalCode().replace(/\D/g, '');
    if (cep.length !== 8) {
      this.errorMessage.set('Informe um CEP válido com 8 dígitos.');
      return;
    }

    this.savingAddress.set(true);
    this.errorMessage.set(null);
    try {
      const created = await this.checkoutService.createAddress({
        recipient_name: this.addrRecipient().trim(),
        postal_code: cep,
        street: this.addrStreet().trim(),
        number: this.addrNumber().trim(),
        complement: this.addrComplement().trim() || null,
        neighborhood: this.addrNeighborhood().trim(),
        city: this.addrCity().trim(),
        state: this.addrState().trim().toUpperCase(),
        is_default: this.addresses().length === 0,
      });
      this.addresses.update((prev) => [...prev, created]);
      this.showAddressForm.set(false);
      await this.selectAddress(created.id);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.savingAddress.set(false);
    }
  }

  private shippingRequest = 0;
  private checkoutQuoteRequest = 0;

  protected async quoteForAddress(addr: AddressDto): Promise<void> {
    const request = ++this.shippingRequest;
    ++this.checkoutQuoteRequest;
    this.shippingQuote.set(null);
    this.quotingShipping.set(true);
    this.shippingError.set(null);
    this.checkoutQuote.set(null);
    this.selectedServiceCode.set(null);
    this.resetAttemptKey();
    try {
      const sq = await this.checkoutService.estimateShipping(addr.postal_code);
      if (request !== this.shippingRequest) return;
      this.shippingQuote.set(sq);
      if (sq.options.length > 0) {
        await this.selectShippingService(sq.options[0].service_code);
      }
    } catch (err) {
      if (request === this.shippingRequest) {
        this.shippingError.set(extractProblemDetail(err));
      }
    } finally {
      if (request === this.shippingRequest) this.quotingShipping.set(false);
    }
  }

  protected async selectShippingService(serviceCode: string): Promise<void> {
    const addrId = this.selectedAddressId();
    const shippingQuoteId = this.shippingQuote()?.quote_id;
    if (!addrId || !shippingQuoteId || this.confirming()) return;

    const request = ++this.checkoutQuoteRequest;
    this.checkoutQuote.set(null);
    this.selectedServiceCode.set(serviceCode);
    this.errorMessage.set(null);
    this.offerChangedConflict.set(false);
    this.resetAttemptKey();
    try {
      const cq = await this.checkoutService.createCheckoutQuote({
        address_id: addrId,
        selected_service_code: serviceCode,
        shipping_quote_id: shippingQuoteId,
      });
      if (request === this.checkoutQuoteRequest) this.checkoutQuote.set(cq);
    } catch (err) {
      if (request !== this.checkoutQuoteRequest) return;
      if (err instanceof HttpErrorResponse && err.status === 409) {
        this.offerChangedConflict.set(true);
        await this.cartService.loadCart().catch(() => undefined);
      }
      if (request === this.checkoutQuoteRequest) {
        this.errorMessage.set(extractProblemDetail(err));
      }
    }
  }

  protected async confirmOrder(): Promise<void> {
    const quote = this.checkoutQuote();
    if (!quote || !this.canConfirm()) {
      return;
    }

    this.confirming.set(true);
    this.errorMessage.set(null);
    this.offerChangedConflict.set(false);

    if (
      !this.currentAttemptIdempotencyKey ||
      this.currentAttemptQuoteId !== quote.checkout_quote_id
    ) {
      this.currentAttemptIdempotencyKey = generateIdempotencyKey();
      this.currentAttemptQuoteId = quote.checkout_quote_id;
    }

    try {
      const response = await this.checkoutService.confirmCheckout(
        {
          checkout_quote_id: quote.checkout_quote_id,
          quote_hash: quote.quote_hash,
          terms_version: CURRENT_TERMS_VERSION,
          terms_accepted: this.termsAccepted(),
          bare_root_acknowledged: this.bareRootAcknowledged(),
        },
        this.currentAttemptIdempotencyKey,
      );

      this.cartService.resetLocalState();

      if (response.payment.checkout_url && !response.existing_open_reservation) {
        this.redirectExternal(response.payment.checkout_url);
        return;
      }

      await this.router.navigate(['/meus-pedidos', response.order.order_id], {
        queryParams: response.existing_open_reservation
          ? { open_reservation: '1' }
          : undefined,
      });
    } catch (err) {
      if (err instanceof HttpErrorResponse && err.status === 409) {
        this.offerChangedConflict.set(true);
        this.checkoutQuote.set(null);
        this.resetAttemptKey();
        await this.cartService.loadCart().catch(() => undefined);
      }
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.confirming.set(false);
    }
  }

  private resetAttemptKey(): void {
    this.currentAttemptIdempotencyKey = null;
    this.currentAttemptQuoteId = null;
  }
}
