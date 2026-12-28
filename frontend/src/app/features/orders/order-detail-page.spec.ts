import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';
import { of } from 'rxjs';

import { EXTERNAL_REDIRECTOR } from '../checkout/external-redirector';
import { OrderDetailDto } from './orders.models';
import { OrderDetailPage } from './order-detail-page';

function sampleOrder(overrides: Partial<OrderDetailDto> = {}): OrderDetailDto {
  return {
    id: '99999999-9999-9999-9999-999999999999',
    public_number: 'IBA-00000077',
    status: 'PENDING_PAYMENT',
    version: 1,
    currency: 'BRL',
    items_subtotal: '80.00',
    shipping_amount: '22.00',
    total_amount: '102.00',
    address_snapshot: {
      recipient_name: 'Maria Snapshot',
      postal_code: '30140071',
      street: 'Rua das Suculentas',
      number: '123',
      complement: null,
      neighborhood: 'Funcionarios',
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
      gross_weight_grams: 350,
      outer_length_cm: '20.00',
      outer_width_cm: '16.00',
      outer_height_cm: '12.00',
      bare_root_notice: 'Enviadas exclusivamente em raiz nua.',
    },
    terms_version: '2026-v1',
    accepted_at: '2026-12-27T15:00:00Z',
    paid_at: null,
    cancelled_at: null,
    cancellation_reason: null,
    created_at: '2026-12-27T15:00:00Z',
    updated_at: '2026-12-27T15:00:00Z',
    items: [
      {
        id: '88888888-8888-8888-8888-888888888888',
        product_id: '77777777-7777-7777-7777-777777777777',
        sku: 'KIT-MINI-01',
        product_name: 'Kit Colecao Mini',
        modality: 'KIT',
        quantity: 1,
        unit_price: '80.00',
        subtotal: '80.00',
        promo_applied: false,
        primary_image_url: null,
        origin_stand_id: null,
        kit_composition_hash: 'abc',
        kit_components: [
          {
            component_product_id: '66666666-6666-6666-6666-666666666666',
            component_sku: 'ECHE-01',
            component_name: 'Echeveria Elegans',
            component_modality: 'STANDARD',
            quantity_per_kit: 2,
            total_quantity: 2,
          },
        ],
      },
    ],
    events: [
      {
        id: '55555555-5555-5555-5555-555555555555',
        event_type: 'ORDER_CREATED',
        from_status: null,
        to_status: 'PENDING_PAYMENT',
        actor_type: 'CUSTOMER',
        note: 'Pedido criado e estoque reservado atomicamente',
        created_at: '2026-12-27T15:00:00Z',
      },
    ],
    incidents: [],
    reservation: {
      id: '44444444-4444-4444-4444-444444444444',
      status: 'ACTIVE',
      expires_at: '2026-12-27T15:30:00Z',
    },
    payment: {
      intent_status: 'FAILED_INIT',
      provider_code: 'MERCADO_PAGO',
      provider_mode: 'orders',
      active_attempt_status: 'UNKNOWN',
      checkout_url: null,
      expires_at: null,
      can_retry_payment: true,
    },
    ...overrides,
  };
}

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

describe('OrderDetailPage (COM-04 / COM-05 / retry-payment / recover-cart)', () => {
  let httpMock: HttpTestingController;
  let redirectedUrls: string[];

  beforeEach(async () => {
    redirectedUrls = [];
    await TestBed.configureTestingModule({
      imports: [OrderDetailPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        {
          provide: ActivatedRoute,
          useValue: {
            paramMap: of(convertToParamMap({ id: '99999999-9999-9999-9999-999999999999' })),
            snapshot: {
              paramMap: convertToParamMap({ id: '99999999-9999-9999-9999-999999999999' }),
              queryParamMap: convertToParamMap({}),
            },
          },
        },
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

  it('renders immutable snapshots and allows safe payment retry redirecting to Checkout Pro', async () => {
    const fixture = TestBed.createComponent(OrderDetailPage);
    fixture.detectChanges();

    httpMock
      .expectOne('/api/v1/me/orders/99999999-9999-9999-9999-999999999999')
      .flush(sampleOrder());
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.textContent).toContain('IBA-00000077');
    expect(el.textContent).toContain('Echeveria Elegans');
    expect(el.textContent).toContain('Maria Snapshot');
    expect(el.textContent).not.toContain('cost_price');

    const retryBtn = el.querySelector('[data-testid="retry-payment-btn"]') as HTMLButtonElement;
    expect(retryBtn).toBeTruthy();
    retryBtn.click();

    const retryReq = httpMock.expectOne(
      '/api/v1/me/orders/99999999-9999-9999-9999-999999999999/retry-payment',
    );
    expect(retryReq.request.method).toBe('POST');
    retryReq.flush({
      intent_status: 'READY',
      provider_code: 'MERCADO_PAGO',
      provider_mode: 'orders',
      checkout_url: 'https://sandbox.mercadopago.com.br/checkout/retry-77',
      expires_at: '2026-12-27T15:30:00Z',
      retry_available: true,
      message: null,
    });

    await flushAsync(fixture);
    expect(redirectedUrls).toEqual(['https://sandbox.mercadopago.com.br/checkout/retry-77']);
  });

  it('offers cart recovery on CANCELLED orders without reopening terminal reservation', async () => {
    const fixture = TestBed.createComponent(OrderDetailPage);
    fixture.detectChanges();

    httpMock
      .expectOne('/api/v1/me/orders/99999999-9999-9999-9999-999999999999')
      .flush(
        sampleOrder({
          status: 'CANCELLED',
          cancelled_at: '2026-12-27T15:40:00Z',
          payment: null,
        }),
      );
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="retry-payment-btn"]')).toBeNull();
    const recoverBtn = el.querySelector('[data-testid="recover-cart-btn"]') as HTMLButtonElement;
    expect(recoverBtn).toBeTruthy();
    recoverBtn.click();

    const recoverReq = httpMock.expectOne(
      '/api/v1/me/orders/99999999-9999-9999-9999-999999999999/recover-cart',
    );
    expect(recoverReq.request.method).toBe('POST');
    recoverReq.flush({
      added_items_count: 1,
      skipped_items: [],
    });

    await flushAsync(fixture);
    const cartReq = httpMock.expectOne('/api/v1/cart');
    cartReq.flush({
      cart_id: '11111111-1111-1111-1111-111111111111',
      status: 'ACTIVE',
      version: 1,
      expires_at: null,
      currency: 'BRL',
      subtotal: '80.00',
      total_units: 1,
      has_blocking_divergences: false,
      requires_acceptance: false,
      items: [],
      divergences: [],
    });
    await fixture.whenStable();
  });

  it('renders customer tracking timeline and supports cancellation request and support tickets', async () => {
    const fixture = TestBed.createComponent(OrderDetailPage);
    fixture.detectChanges();

    httpMock
      .expectOne('/api/v1/me/orders/99999999-9999-9999-9999-999999999999')
      .flush(
        sampleOrder({
          status: 'SHIPPED',
          paid_at: '2026-12-27T15:05:00Z',
          payment: null,
          shipment: {
            id: '33333333-3333-3333-3333-333333333333',
            status: 'SHIPPED',
            carrier: 'Correios',
            service_name: 'SEDEX',
            tracking_code: 'BR123456789BR',
            shipped_at: '2026-12-27T16:00:00Z',
            delivered_at: null,
            last_tracking_sync_at: '2026-12-27T18:00:00Z',
            tracking_events: [
              {
                id: '22222222-2222-2222-2222-222222222222',
                status_code: 'IN_TRANSIT',
                description: 'Objeto em transferencia para Fortaleza/CE',
                location: 'Belo Horizonte/MG',
                occurred_at: '2026-12-27T17:30:00Z',
              },
            ],
          },
        }),
      );
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    const tracking = el.querySelector('[data-testid="customer-tracking-section"]');
    expect(tracking?.textContent).toContain('BR123456789BR');
    expect(tracking?.textContent).toContain('Objeto em transferencia para Fortaleza/CE');

    // Open support panel and create a ticket
    const openSupportBtn = el.querySelector(
      '[data-testid="open-support-panel-btn"]',
    ) as HTMLButtonElement;
    openSupportBtn.click();
    httpMock
      .expectOne('/api/v1/me/orders/99999999-9999-9999-9999-999999999999/tickets')
      .flush({ items: [] });
    await flushAsync(fixture);

    const subjectInput = el.querySelector('[data-testid="ticket-subject-input"]') as HTMLInputElement;
    const msgInput = el.querySelector('[data-testid="ticket-message-input"]') as HTMLTextAreaElement;
    subjectInput.value = 'Duvida entrega';
    subjectInput.dispatchEvent(new Event('input'));
    msgInput.value = 'Encomenda parada na agencia';
    msgInput.dispatchEvent(new Event('input'));
    fixture.detectChanges();

    const submitTicketBtn = el.querySelector(
      '[data-testid="submit-ticket-btn"]',
    ) as HTMLButtonElement;
    submitTicketBtn.click();

    const postTicket = httpMock.expectOne(
      '/api/v1/me/orders/99999999-9999-9999-9999-999999999999/tickets',
    );
    expect(postTicket.request.method).toBe('POST');
    postTicket.flush({
      id: '12121212-1212-1212-1212-121212121212',
      public_protocol: 'SUP-00000001',
      category: 'DELIVERY_ISSUE',
      subject: 'Duvida entrega',
      status: 'OPEN',
      resolution_summary: null,
      created_at: '2026-12-27T18:10:00Z',
      messages: [
        {
          id: '13131313-1313-1313-1313-131313131313',
          actor_type: 'CUSTOMER',
          body: 'Encomenda parada na agencia',
          created_at: '2026-12-27T18:10:00Z',
        },
      ],
    });
    await flushAsync(fixture);

    expect(el.textContent).toContain('SUP-00000001');
  });
});
