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
    httpMock
      .expectOne('/api/v1/admin/products?page=1&page_size=100')
      .flush({ items: [], total: 0, page: 1, page_size: 100 });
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
});
