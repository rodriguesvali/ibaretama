import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { CartResponseDto } from './cart.models';
import { CartPage } from './cart-page';
import { isRestrictedInAppWebView } from './webview-detect';

function sampleCart(overrides: Partial<CartResponseDto> = {}): CartResponseDto {
  return {
    cart_id: '11111111-1111-1111-1111-111111111111',
    status: 'ACTIVE',
    version: 3,
    expires_at: '2027-01-20T12:00:00Z',
    currency: 'BRL',
    subtotal: '95.00',
    total_units: 1,
    has_blocking_divergences: false,
    requires_acceptance: false,
    items: [
      {
        product_id: '22222222-2222-2222-2222-222222222222',
        sku: 'ECHE-LOLA-01',
        slug: 'echeveria-lola',
        commercial_name: 'Echeveria Lola',
        modality: 'STANDARD',
        quantity: 1,
        seen_unit_price: '80.00',
        current_unit_price: '95.00',
        line_subtotal: '95.00',
        promo_applied: false,
        promo_ends_at: null,
        kit_components: [],
        primary_image_url: null,
        origin_stand_id: null,
        available_qty: 4,
        divergences: [],
      },
    ],
    divergences: [],
    ...overrides,
  };
}

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

describe('CartPage and WebView detection (COM-01 / LOG-03 / UX-03)', () => {
  let httpMock: HttpTestingController;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [CartPage],
      providers: [provideRouter([]), provideHttpClient(), provideHttpClientTesting()],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('detects restricted YouTube / Instagram / Android WebView user agents', () => {
    expect(isRestrictedInAppWebView('Mozilla/5.0 YouTube/19.20')).toBe(true);
    expect(isRestrictedInAppWebView('Mozilla/5.0 Instagram 302.0')).toBe(true);
    expect(isRestrictedInAppWebView('Mozilla/5.0 (Linux; Android 14; wv) Chrome/120')).toBe(true);
    expect(
      isRestrictedInAppWebView('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/125.0'),
    ).toBe(false);
  });

  it('blocks checkout progression on unaccepted price divergence until explicit acceptance (COM-01)', async () => {
    const fixture = TestBed.createComponent(CartPage);
    fixture.detectChanges();

    const getReq = httpMock.expectOne('/api/v1/cart');
    getReq.flush(
      sampleCart({
        requires_acceptance: true,
        divergences: [
          {
            product_id: '22222222-2222-2222-2222-222222222222',
            kind: 'PRICE_CHANGED',
            message: 'O preço unitário foi atualizado.',
            previous_unit_price: '80.00',
            current_unit_price: '95.00',
            available_qty: null,
          },
        ],
      }),
    );
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="cart-divergences-banner"]')).toBeTruthy();
    const proceedBtn = el.querySelector(
      '[data-testid="proceed-checkout-btn"]',
    ) as HTMLButtonElement;
    expect(proceedBtn.disabled).toBe(true);

    const acceptBtn = el.querySelector(
      '[data-testid="accept-divergences-btn"]',
    ) as HTMLButtonElement;
    acceptBtn.click();

    const acceptReq = httpMock.expectOne('/api/v1/cart/accept-divergences');
    expect(acceptReq.request.method).toBe('POST');
    expect(acceptReq.request.body).toEqual({ expected_version: 3 });
    acceptReq.flush(sampleCart({ version: 4, requires_acceptance: false, divergences: [] }));

    await flushAsync(fixture);

    expect(el.querySelector('[data-testid="cart-divergences-banner"]')).toBeNull();
    expect(proceedBtn.disabled).toBe(false);
  });

  it('simulates bare-root shipping by CEP and renders eligible carrier options', async () => {
    const fixture = TestBed.createComponent(CartPage);
    fixture.detectChanges();

    httpMock.expectOne('/api/v1/cart').flush(sampleCart());
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    const cepInput = el.querySelector('#cart-cep-input') as HTMLInputElement;
    cepInput.value = '30140-071';
    cepInput.dispatchEvent(new Event('input'));
    fixture.detectChanges();

    const form = el.querySelector('form') as HTMLFormElement;
    form.dispatchEvent(new Event('submit'));

    const shipReq = httpMock.expectOne('/api/v1/shipping/quotes');
    expect(shipReq.request.method).toBe('POST');
    expect(shipReq.request.body).toEqual({ postal_code: '30140071' });
    shipReq.flush({
      quote_id: '33333333-3333-3333-3333-333333333333',
      origin_postal_code: '30140071',
      destination_postal_code: '30140071',
      destination_state: 'MG',
      provider_code: 'MELHOR_ENVIO',
      bare_root_notice: 'Todas as plantas sao enviadas exclusivamente em raiz nua.',
      package: {
        box_profile_id: '00000000-0000-4000-8000-00000000b001',
        box_code: 'BOX-P-V1',
        box_name: 'Caixa Pequena Raiz Nua (P)',
        rule_version: 1,
        plant_count: 1,
        net_plants_weight_grams: 150,
        protection_weight_grams: 25,
        tare_grams: 140,
        gross_weight_grams: 315,
        outer_length_cm: '20.00',
        outer_width_cm: '16.00',
        outer_height_cm: '12.00',
        used_volume_cm3: '800.00',
        usable_volume_cm3: '1890.00',
      },
      options: [
        {
          service_code: '2',
          service_name: 'SEDEX',
          carrier: 'Correios',
          price: '24.90',
          delivery_days: 3,
        },
      ],
      expires_at: '2026-12-27T16:10:00Z',
      created_at: '2026-12-27T16:00:00Z',
    });

    await flushAsync(fixture);

    const quoteBox = el.querySelector('[data-testid="shipping-quote-result"]');
    expect(quoteBox?.textContent).toContain('SEDEX');
    expect(quoteBox?.textContent).toContain('R$ 24,90');
    expect(quoteBox?.textContent).toContain('raiz nua');
  });
});
