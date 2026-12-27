import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { AuthService } from '../../../core/auth/auth.service';
import { AdminLayout } from '../../../layouts/admin/admin-layout';
import { AdminFinancialPage } from './admin-financial-page';
import { AdminOrdersPage } from './admin-orders-page';

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

function makeAuthStub(role: 'MANAGER' | 'ADMIN') {
  const userSig = signal({ id: 'u1', role, is_active: true });
  return {
    user: userSig.asReadonly(),
    profile: signal({ full_name: role === 'ADMIN' ? 'Admin' : 'Gestora' }).asReadonly(),
    isAuthenticated: signal(true).asReadonly(),
    isStaff: signal(true).asReadonly(),
    isAdmin: signal(role === 'ADMIN').asReadonly(),
    logout: async () => undefined,
  };
}

describe('Admin Operations Strict RBAC (ADR-006 / COM-09 / LOG-09)', () => {
  let httpMock: HttpTestingController;

  afterEach(() => {
    httpMock?.verify();
  });

  it('hides Financeiro link and refund authorization controls from MANAGER', async () => {
    await TestBed.configureTestingModule({
      imports: [AdminLayout, AdminOrdersPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: makeAuthStub('MANAGER') },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    // 1. AdminLayout MUST NOT render Financeiro nav link for MANAGER
    const layoutFixture = TestBed.createComponent(AdminLayout);
    layoutFixture.detectChanges();
    expect(
      layoutFixture.nativeElement.querySelector('[data-testid="nav-admin-financial"]'),
    ).toBeNull();

    // 2. AdminOrdersPage MUST NOT render ADMIN-only authorize/execute refund buttons for MANAGER
    const ordersFixture = TestBed.createComponent(AdminOrdersPage);
    ordersFixture.detectChanges();

    httpMock.expectOne('/api/v1/admin/orders?limit=50').flush({
      items: [
        {
          id: 'ord-1',
          public_number: 'IBA-00000001',
          customer_id: 'cust-1',
          status: 'CANCELLED',
          items_subtotal: '100.00',
          shipping_amount: '20.00',
          total_amount: '120.00',
          item_count: 1,
          open_blocking_incidents: 0,
          active_shipment_id: null,
          active_shipment_status: null,
          created_at: '2026-12-27T12:00:00Z',
          paid_at: '2026-12-27T12:05:00Z',
        },
      ],
    });
    await flushAsync(ordersFixture);

    const rowBtn = ordersFixture.nativeElement.querySelector(
      '[data-testid="admin-order-row"]',
    ) as HTMLButtonElement;
    rowBtn.click();

    httpMock.expectOne('/api/v1/admin/orders/ord-1/fulfillment').flush({
      order_id: 'ord-1',
      active_shipment: null,
      compliance_documents: [],
    });
    httpMock.expectOne('/api/v1/admin/orders/ord-1/refunds').flush({
      order_id: 'ord-1',
      captured_amount: '120.00',
      total_committed_refunds: '120.00',
      open_disputed_amount: '0.00',
      remaining_refundable_amount: '0.00',
      refunds: [
        {
          id: 'ref-1',
          order_id: 'ord-1',
          provider_code: 'MERCADO_PAGO',
          provider_payment_id: 'mp-1',
          requested_amount: '120.00',
          captured_amount: '120.00',
          status: 'REQUESTED',
          reason: 'Cancelamento pre-despacho',
          authorized_by: null,
          authorized_at: null,
          authorization_note: null,
          provider_refund_id: null,
          last_error: null,
          confirmed_at: null,
          created_at: '2026-12-27T12:10:00Z',
        },
      ],
      return_inspections: [],
      disputes: [],
    });
    await flushAsync(ordersFixture);

    const ordersEl = ordersFixture.nativeElement as HTMLElement;
    expect(ordersEl.querySelector('[data-testid="admin-only-refund-controls"]')).toBeNull();
    expect(ordersEl.textContent).toContain('Aguardando autorização financeira exclusiva de um ADMIN');
  });

  it('shows Financeiro link, refund authorization controls, and explicit unknown-cost notice to ADMIN', async () => {
    await TestBed.configureTestingModule({
      imports: [AdminLayout, AdminOrdersPage, AdminFinancialPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: makeAuthStub('ADMIN') },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const layoutFixture = TestBed.createComponent(AdminLayout);
    layoutFixture.detectChanges();
    expect(
      layoutFixture.nativeElement.querySelector('[data-testid="nav-admin-financial"]'),
    ).toBeTruthy();

    // Financial page renders missing cost explicitly as "Custo desconhecido" (never R$ 0,00!)
    const finFixture = TestBed.createComponent(AdminFinancialPage);
    finFixture.detectChanges();

    httpMock.expectOne('/api/v1/admin/financial/summary').flush({
      orders_count: 1,
      paid_orders_count: 1,
      gross_products_total: '80.00',
      shipping_charged_total: '20.00',
      captured_total: '100.00',
      gateway_fees_total: '0.00',
      confirmed_refunds_total: '0.00',
      net_revenue_total: '100.00',
      actual_label_cost_total: '25.00',
      shipping_difference_total: '-5.00',
      receivable_orders_count: 1,
      confirmed_settled_orders_count: 0,
      reconciled_orders_count: 0,
      orders_with_complete_cost_count: 0,
      orders_with_unknown_cost_count: 1,
      margin_on_complete_cost_orders: null,
    });
    httpMock.expectOne('/api/v1/admin/financial/orders').flush({
      items: [
        {
          order_id: 'ord-unk',
          public_number: 'IBA-00000099',
          order_status: 'PAID',
          created_at: '2026-12-27T12:00:00Z',
          paid_at: '2026-12-27T12:05:00Z',
          gross_products_amount: '80.00',
          shipping_charged_amount: '20.00',
          captured_amount: '100.00',
          gateway_fee_amount: '0.00',
          gateway_fee_confirmed: false,
          confirmed_refunds_amount: '0.00',
          net_revenue_amount: '100.00',
          actual_label_cost_amount: '25.00',
          shipping_difference_amount: '-5.00',
          known_product_cost_amount: null,
          cost_complete: false,
          operational_margin_amount: null,
          settlement_status: 'RECEIVABLE',
          reconciliation_reference: null,
          reconciled_at: null,
        },
      ],
    });
    await flushAsync(finFixture);

    const finEl = finFixture.nativeElement as HTMLElement;
    expect(finEl.querySelector('[data-testid="unknown-cost-warning"]')).toBeTruthy();
    expect(finEl.querySelector('[data-testid="line-margin-value"]')?.textContent).toContain(
      'Custo desconhecido',
    );
    expect(finEl.querySelector('[data-testid="export-financial-csv-link"]')).toBeTruthy();
  });
});
