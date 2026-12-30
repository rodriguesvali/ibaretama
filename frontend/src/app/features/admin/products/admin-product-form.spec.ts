import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { provideHttpClient } from '@angular/common/http';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';

import { AdminProductForm } from './admin-product-form';
import { AuthService } from '../../../core/auth/auth.service';
import { MeResponse } from '../../../core/auth/auth.models';

function buildSession(role: 'ADMIN' | 'MANAGER'): MeResponse {
  return {
    user: {
      id: '11111111-1111-1111-1111-111111111111',
      role,
      is_active: true,
      created_at: '2026-12-20T12:00:00Z',
    },
    profile: {
      id: '22222222-2222-2222-2222-222222222222',
      full_name: 'Equipe Ibaretama',
      contact_email: 'staff@example.com',
      phone: null,
    },
    csrf_token: 'csrf-test',
  };
}

describe('AdminProductForm — RBAC cost_price enforcement (ADR-006 / LOG-09)', () => {
  let httpMock: HttpTestingController;
  let auth: AuthService;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [AdminProductForm],
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([]),
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { paramMap: convertToParamMap({}) } },
        },
      ],
    }).compileComponents();

    httpMock = TestBed.inject(HttpTestingController);
    auth = TestBed.inject(AuthService);
  });

  afterEach(() => {
    httpMock.verify();
  });

  async function initFormWithRole(role: 'ADMIN' | 'MANAGER') {
    const loadPromise = auth.loadSession();
    httpMock.expectOne('/api/v1/me').flush(buildSession(role));
    await loadPromise;

    const fixture = TestBed.createComponent(AdminProductForm);
    fixture.detectChanges();

    httpMock.expectOne('/api/v1/admin/taxonomy/families').flush([]);
    httpMock.expectNone((request) => request.url === '/api/v1/admin/products');
    await new Promise((resolve) => setTimeout(resolve, 0));
    await fixture.whenStable();
    fixture.detectChanges();
    return fixture;
  }

  it('hides cost_price field and omits it from payload when logged in as MANAGER', async () => {
    const fixture = await initFormWithRole('MANAGER');
    const el = fixture.nativeElement as HTMLElement;

    expect(el.querySelector('[data-testid="admin-cost-price-field"]')).toBeNull();

    const comp = fixture.componentInstance as unknown as {
      form: { patchValue: (v: Record<string, unknown>) => void };
      saveProduct: () => Promise<void>;
    };
    comp.form.patchValue({
      commercial_name: 'Echeveria Lola Unica',
      sku: 'UNQ-LOLA-01',
      slug: 'echeveria-lola-01',
      modality: 'UNIQUE',
      price_regular: '189.90',
    });

    const savePromise = comp.saveProduct();
    const req = httpMock.expectOne('/api/v1/admin/products');
    expect(req.request.method).toBe('POST');
    expect('cost_price' in req.request.body).toBe(false);
    req.flush(
      { detail: 'test abort' },
      { status: 400, statusText: 'Bad Request' },
    );
    await savePromise;
  });

  it('renders cost_price field and includes it in payload when logged in as ADMIN', async () => {
    const fixture = await initFormWithRole('ADMIN');
    const el = fixture.nativeElement as HTMLElement;

    expect(el.querySelector('[data-testid="admin-cost-price-field"]')).not.toBeNull();

    const comp = fixture.componentInstance as unknown as {
      form: { patchValue: (v: Record<string, unknown>) => void };
      saveProduct: () => Promise<void>;
    };
    comp.form.patchValue({
      commercial_name: 'Echeveria Lola Unica',
      sku: 'UNQ-LOLA-01',
      slug: 'echeveria-lola-01',
      modality: 'UNIQUE',
      price_regular: '189.90',
      cost_price: '41.25',
    });

    const savePromise = comp.saveProduct();
    const req = httpMock.expectOne('/api/v1/admin/products');
    expect(req.request.body.cost_price).toBe('41.25');
    req.flush(
      { detail: 'test abort' },
      { status: 400, statusText: 'Bad Request' },
    );
    await savePromise;
  });

  it('shows the initial stock entry form when stock_balance is null and hides it once registered', async () => {
    const productId = '33333333-3333-3333-3333-333333333333';
    TestBed.resetTestingModule();
    await TestBed.configureTestingModule({
      imports: [AdminProductForm],
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([]),
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { paramMap: convertToParamMap({ id: productId }) } },
        },
      ],
    }).compileComponents();

    httpMock = TestBed.inject(HttpTestingController);
    auth = TestBed.inject(AuthService);

    const loadPromise = auth.loadSession();
    httpMock.expectOne('/api/v1/me').flush(buildSession('ADMIN'));
    await loadPromise;

    const fixture = TestBed.createComponent(AdminProductForm);
    fixture.detectChanges();

    const baseProduct = {
      id: productId,
      sku: 'ECHE-ELEGANS-P12',
      slug: 'echeveria-elegans-p12',
      commercial_name: 'Echeveria elegans — Pote 12',
      description: 'Raiz nua',
      modality: 'STANDARD' as const,
      status: 'DRAFT' as const,
      has_ever_been_activated: false,
      family_id: null,
      genus_id: null,
      species_id: null,
      family_name: null,
      genus_name: null,
      species_name: null,
      cultivar: null,
      hybrid: null,
      variegation: 'NO' as const,
      cristation: 'NO' as const,
      light_care: null,
      watering_care: null,
      currency: 'BRL' as const,
      price_regular: '40.00',
      price_promo: null,
      effective_price: '40.00',
      promo_starts_at: null,
      promo_ends_at: null,
      cost_price: '15.00',
      weight_grams: 300,
      length_cm: '15.00',
      width_cm: '15.00',
      height_cm: '10.00',
      stock_balance: null,
      available_qty: 0,
      images: [],
      kit_components: [],
      created_at: '2026-12-30T14:00:00Z',
      updated_at: '2026-12-30T14:00:00Z',
    };

    httpMock.expectOne('/api/v1/admin/taxonomy/families').flush([]);
    httpMock.expectOne(`/api/v1/admin/products/${productId}`).flush(baseProduct);
    await new Promise((resolve) => setTimeout(resolve, 0));
    await fixture.whenStable();
    fixture.detectChanges();

    const el = fixture.nativeElement as HTMLElement;
    expect(el.textContent).toContain('Registrar entrada inicial');

    const comp = fixture.componentInstance as unknown as {
      initialEntryQty: number;
      initialEntryReason: string;
      registerInitialStock: () => Promise<void>;
    };
    comp.initialEntryQty = 8;
    comp.initialEntryReason = 'Lote inicial viveiro';

    const entryPromise = comp.registerInitialStock();
    const postReq = httpMock.expectOne('/api/v1/admin/inventory/initial-entry');
    expect(postReq.request.method).toBe('POST');
    expect(postReq.request.body).toEqual({
      product_id: productId,
      quantity: 8,
      reason: 'Lote inicial viveiro',
    });
    postReq.flush({
      product_id: productId,
      movement_id: '44444444-4444-4444-4444-444444444444',
      balance: { physical: 8, reserved: 0, sold: 0 },
      available_qty: 8,
    });

    await new Promise((resolve) => setTimeout(resolve, 0));
    const reloadReq = httpMock.expectOne(`/api/v1/admin/products/${productId}`);
    reloadReq.flush({
      ...baseProduct,
      stock_balance: { physical: 8, reserved: 0, sold: 0 },
      available_qty: 0,
    });
    await entryPromise;
    fixture.detectChanges();

    expect(el.textContent).not.toContain('Registrar entrada inicial');
    expect(el.textContent).toContain('Físico');
    expect(el.textContent).toContain('8');
  });
});
