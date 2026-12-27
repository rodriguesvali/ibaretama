import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';

import { CheckoutPage } from './checkout-page';
import { CheckoutReturnPage } from './checkout-return-page';
import { EXTERNAL_REDIRECTOR } from './external-redirector';

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

describe('CheckoutPage (COM-03 / COM-06)', () => {
  let httpMock: HttpTestingController;
  let redirectedUrls: string[];

  beforeEach(async () => {
    redirectedUrls = [];
    await TestBed.configureTestingModule({
      imports: [CheckoutPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        {
          provide: EXTERNAL_REDIRECTOR,
          useValue: (url: string) => redirectedUrls.push(url),
        },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('collects zero card inputs, sends Idempotency-Key once, and redirects to Mercado Pago Checkout Pro', async () => {
    const fixture = TestBed.createComponent(CheckoutPage);
    fixture.detectChanges();

    httpMock.expectOne('/api/v1/cart').flush({
      cart_id: '11111111-1111-1111-1111-111111111111',
      status: 'ACTIVE',
      version: 2,
      expires_at: '2027-01-20T12:00:00Z',
      currency: 'BRL',
      subtotal: '100.00',
      total_units: 1,
      has_blocking_divergences: false,
      requires_acceptance: false,
      items: [
        {
          product_id: '22222222-2222-2222-2222-222222222222',
          sku: 'UNQ-01',
          slug: 'unq-01',
          commercial_name: 'Echeveria Unica',
          modality: 'UNIQUE',
          quantity: 1,
          seen_unit_price: '100.00',
          current_unit_price: '100.00',
          line_subtotal: '100.00',
          promo_applied: false,
          promo_ends_at: null,
          kit_components: [],
          primary_image_url: null,
          origin_stand_id: null,
          available_qty: 1,
          divergences: [],
        },
      ],
      divergences: [],
    });

    httpMock.expectOne('/api/v1/me/addresses').flush([
      {
        id: 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
        recipient_name: 'Maria',
        postal_code: '30140071',
        street: 'Rua A',
        number: '10',
        complement: null,
        neighborhood: 'Centro',
        city: 'Belo Horizonte',
        state: 'MG',
        is_default: true,
      },
    ]);

    await flushAsync(fixture);

    const shipReq = httpMock.expectOne('/api/v1/shipping/quotes');
    shipReq.flush({
      quote_id: 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
      origin_postal_code: '30140071',
      destination_postal_code: '30140071',
      destination_state: 'MG',
      provider_code: 'MELHOR_ENVIO',
      bare_root_notice: 'Envio exclusivamente em raiz nua.',
      package: {
        box_profile_id: '00000000-0000-4000-8000-00000000b001',
        box_code: 'BOX-P-V1',
        box_name: 'Caixa P',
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
          price: '20.00',
          delivery_days: 3,
        },
        {
          service_code: '3',
          service_name: 'PAC',
          carrier: 'Correios',
          price: '15.00',
          delivery_days: 6,
        },
      ],
      expires_at: '2026-12-27T16:10:00Z',
      created_at: '2026-12-27T16:00:00Z',
    });

    await flushAsync(fixture);

    const cqReq = httpMock.expectOne('/api/v1/checkout/quote');
    const originalQuote = {
      checkout_quote_id: 'cccccccc-cccc-cccc-cccc-cccccccccccc',
      cart_id: '11111111-1111-1111-1111-111111111111',
      cart_version: 2,
      shipping_quote_id: 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
      quote_hash: 'a'.repeat(64),
      currency: 'BRL',
      items_subtotal: '100.00',
      shipping_amount: '20.00',
      total_amount: '120.00',
      bare_root_notice: 'Envio exclusivamente em raiz nua.',
      address: {
        id: 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
        recipient_name: 'Maria',
        postal_code: '30140071',
        street: 'Rua A',
        number: '10',
        complement: null,
        neighborhood: 'Centro',
        city: 'Belo Horizonte',
        state: 'MG',
      },
      package: {
        box_profile_id: '00000000-0000-4000-8000-00000000b001',
        box_code: 'BOX-P-V1',
        box_name: 'Caixa P',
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
      selected_option: {
        service_code: '2',
        service_name: 'SEDEX',
        carrier: 'Correios',
        price: '20.00',
        delivery_days: 3,
      },
      expires_at: '2026-12-27T16:10:00Z',
      created_at: '2026-12-27T16:00:00Z',
    };
    cqReq.flush(originalQuote);

    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    // Zero credit card fields in DOM (ADR-003)
    expect(el.textContent?.toLowerCase()).not.toContain('cvv');
    expect(el.querySelector('input[autocomplete="cc-number"]')).toBeNull();
    expect(el.querySelector('[data-testid="checkout-total"]')?.textContent).toContain('R$ 120,00');

    const confirmBtn = el.querySelector(
      '[data-testid="confirm-checkout-btn"]',
    ) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);

    // Check bare-root & terms checkboxes
    const bareRootCb = el.querySelector('[data-testid="bare-root-checkbox"]') as HTMLInputElement;
    bareRootCb.checked = true;
    bareRootCb.dispatchEvent(new Event('change'));
    const termsCb = el.querySelector('[data-testid="terms-checkbox"]') as HTMLInputElement;
    termsCb.checked = true;
    termsCb.dispatchEvent(new Event('change'));
    fixture.detectChanges();

    expect(confirmBtn.disabled).toBe(false);

    const services = el.querySelectorAll<HTMLInputElement>('input[name="shippingService"]');
    services[1].dispatchEvent(new Event('change'));
    const pendingPac = httpMock.expectOne('/api/v1/checkout/quote');
    fixture.detectChanges();
    expect(confirmBtn.disabled).toBe(true);

    services[0].dispatchEvent(new Event('change'));
    const latestSedex = httpMock.expectOne('/api/v1/checkout/quote');
    latestSedex.flush(originalQuote);
    await flushAsync(fixture);
    pendingPac.flush({
      ...originalQuote,
      checkout_quote_id: 'stale-pac',
      shipping_amount: '15.00',
      total_amount: '115.00',
    });
    await flushAsync(fixture);
    expect(confirmBtn.disabled).toBe(false);

    // Double-click MUST fire only ONE POST /api/v1/checkout/confirm with Idempotency-Key!
    confirmBtn.click();
    confirmBtn.click();

    const confirmReq = httpMock.expectOne('/api/v1/checkout/confirm');
    expect(confirmReq.request.method).toBe('POST');
    expect(confirmReq.request.body.checkout_quote_id).toBe(originalQuote.checkout_quote_id);
    const idemHeader = confirmReq.request.headers.get('Idempotency-Key');
    expect(idemHeader).toBeTruthy();
    expect(idemHeader!.length).toBeGreaterThanOrEqual(8);

    confirmReq.flush({
      order: {
        order_id: 'dddddddd-dddd-dddd-dddd-dddddddddddd',
        public_number: 'IBA-00000001',
        status: 'PENDING_PAYMENT',
        currency: 'BRL',
        items_subtotal: '100.00',
        shipping_amount: '20.00',
        total_amount: '120.00',
        reservation_id: 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee',
        reservation_status: 'ACTIVE',
        reservation_expires_at: '2026-12-27T16:30:00Z',
      },
      payment: {
        intent_status: 'READY',
        provider_code: 'MERCADO_PAGO',
        provider_mode: 'orders',
        checkout_url: 'https://sandbox.mercadopago.com.br/checkout/v1/redirect?pref_id=ORD-1',
        expires_at: '2026-12-27T16:30:00Z',
        retry_available: true,
        message: null,
      },
      replayed: false,
      existing_open_reservation: false,
    });

    await flushAsync(fixture);
    expect(redirectedUrls).toEqual([
      'https://sandbox.mercadopago.com.br/checkout/v1/redirect?pref_id=ORD-1',
    ]);
  });
});

describe('CheckoutReturnPage (COM-06 informative return)', () => {
  let httpMock: HttpTestingController;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [CheckoutReturnPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        {
          provide: ActivatedRoute,
          useValue: {
            snapshot: {
              queryParamMap: convertToParamMap({
                order_id: 'dddddddd-dddd-dddd-dddd-dddddddddddd',
                status: 'success', // Even if browser says success, server is authoritative!
              }),
            },
          },
        },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('treats /checkout/retorno query params as informative and queries official server status (COM-06)', async () => {
    const fixture = TestBed.createComponent(CheckoutReturnPage);
    fixture.detectChanges();

    const orderReq = httpMock.expectOne(
      '/api/v1/me/orders/dddddddd-dddd-dddd-dddd-dddddddddddd',
    );
    expect(orderReq.request.method).toBe('GET');
    orderReq.flush({
      id: 'dddddddd-dddd-dddd-dddd-dddddddddddd',
      public_number: 'IBA-00000042',
      status: 'PENDING_PAYMENT',
      version: 1,
      currency: 'BRL',
      items_subtotal: '100.00',
      shipping_amount: '20.00',
      total_amount: '120.00',
      address_snapshot: {
        recipient_name: 'Maria',
        postal_code: '30140071',
        street: 'Rua A',
        number: '10',
        complement: null,
        neighborhood: 'Centro',
        city: 'Belo Horizonte',
        state: 'MG',
      },
      shipping_snapshot: {
        provider_code: 'MELHOR_ENVIO',
        service_code: '2',
        service_name: 'SEDEX',
        carrier: 'Correios',
        estimated_delivery_days: 3,
        box_profile_code: 'BOX-P-V1',
        packaging_rule_version: 1,
        gross_weight_grams: 315,
        outer_length_cm: '20.00',
        outer_width_cm: '16.00',
        outer_height_cm: '12.00',
        bare_root_notice: 'Raiz nua.',
      },
      terms_version: '2026-v1',
      accepted_at: '2026-12-27T16:00:00Z',
      paid_at: null,
      cancelled_at: null,
      cancellation_reason: null,
      created_at: '2026-12-27T16:00:00Z',
      updated_at: '2026-12-27T16:00:00Z',
      items: [],
      events: [],
      incidents: [],
      reservation: {
        id: 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee',
        status: 'RECONCILING',
        expires_at: '2026-12-27T16:30:00Z',
      },
      payment: null,
    });

    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="official-status-badge"]')?.textContent).toContain(
      'Aguardando pagamento',
    );
    expect(el.querySelector('[data-testid="awaiting-official-confirmation"]')).toBeTruthy();
  });
});
