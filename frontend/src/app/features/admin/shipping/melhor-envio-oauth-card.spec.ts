import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';

import { AuthService } from '../../../core/auth/auth.service';
import { AdminDashboard } from '../admin-dashboard';
import { EXTERNAL_NAVIGATOR, MelhorEnvioOAuthCard } from './melhor-envio-oauth-card';

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

function makeAuthStub(role: 'MANAGER' | 'ADMIN') {
  return {
    user: signal({ id: 'u1', role, is_active: true }).asReadonly(),
    profile: signal({ full_name: role === 'ADMIN' ? 'Admin' : 'Gestora' }).asReadonly(),
    isAuthenticated: signal(true).asReadonly(),
    isStaff: signal(true).asReadonly(),
    isAdmin: signal(role === 'ADMIN').asReadonly(),
    logout: async () => undefined,
  };
}

describe('MelhorEnvioOAuthCard & AdminDashboard RBAC (ADR-002 / ADR-006)', () => {
  let httpMock: HttpTestingController;

  afterEach(() => {
    httpMock?.verify();
  });

  it('hides Melhor Envio OAuth card and makes zero status requests for MANAGER', async () => {
    await TestBed.configureTestingModule({
      imports: [AdminDashboard],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: makeAuthStub('MANAGER') },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const fixture = TestBed.createComponent(AdminDashboard);
    fixture.detectChanges();
    await flushAsync(fixture);

    expect(
      fixture.nativeElement.querySelector('[data-testid="dashboard-admin-melhor-envio-card"]'),
    ).toBeNull();
    httpMock.expectNone('/api/v1/admin/shipping/melhor-envio/status');
  });

  it('shows pending status for ADMIN and redirects to authorize_url on click', async () => {
    const navigatedUrls: string[] = [];

    await TestBed.configureTestingModule({
      imports: [AdminDashboard],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: makeAuthStub('ADMIN') },
        { provide: EXTERNAL_NAVIGATOR, useValue: (url: string) => navigatedUrls.push(url) },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const fixture = TestBed.createComponent(AdminDashboard);
    fixture.detectChanges();

    httpMock.expectOne('/api/v1/admin/shipping/melhor-envio/status').flush({
      provider_code: 'MELHOR_ENVIO',
      configured: true,
      connected: false,
      base_url: 'https://sandbox.melhorenvio.com.br',
      scopes: null,
      expires_at: null,
      refresh_expires_at: null,
      updated_at: null,
    });
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="melhor-envio-status-badge"]')?.textContent).toContain(
      'Autorização pendente',
    );

    const connectBtn = el.querySelector(
      '[data-testid="melhor-envio-connect-btn"]',
    ) as HTMLButtonElement;
    expect(connectBtn.disabled).toBe(false);
    connectBtn.click();

    httpMock.expectOne('/api/v1/admin/shipping/melhor-envio/authorize').flush({
      authorize_url: 'https://sandbox.melhorenvio.com.br/oauth/authorize?state=abc123',
    });
    await flushAsync(fixture);

    expect(navigatedUrls).toEqual([
      'https://sandbox.melhorenvio.com.br/oauth/authorize?state=abc123',
    ]);
  });

  it('renders connected state with callback success banner and disables connect when unconfigured', async () => {
    await TestBed.configureTestingModule({
      imports: [MelhorEnvioOAuthCard],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        {
          provide: ActivatedRoute,
          useValue: {
            snapshot: {
              queryParamMap: convertToParamMap({ melhor_envio: 'connected' }),
            },
          },
        },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const fixture = TestBed.createComponent(MelhorEnvioOAuthCard);
    fixture.detectChanges();

    httpMock.expectOne('/api/v1/admin/shipping/melhor-envio/status').flush({
      provider_code: 'MELHOR_ENVIO',
      configured: true,
      connected: true,
      base_url: 'https://sandbox.melhorenvio.com.br',
      scopes: 'shipping-calculate',
      expires_at: '2027-01-29T18:00:00Z',
      refresh_expires_at: '2027-02-13T18:00:00Z',
      updated_at: '2026-12-30T18:00:00Z',
    });
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="melhor-envio-callback-banner"]')?.textContent).toContain(
      'conectada com sucesso',
    );
    expect(el.querySelector('[data-testid="melhor-envio-status-badge"]')?.textContent).toContain(
      'Conectado',
    );
    expect(el.querySelector('[data-testid="melhor-envio-connect-btn"]')?.textContent).toContain(
      'Reconectar conta',
    );

    // Refresh into unconfigured state -> connect button must be disabled
    const refreshBtn = el.querySelector(
      '[data-testid="melhor-envio-refresh-btn"]',
    ) as HTMLButtonElement;
    refreshBtn.click();

    httpMock.expectOne('/api/v1/admin/shipping/melhor-envio/status').flush({
      provider_code: 'MELHOR_ENVIO',
      configured: false,
      connected: false,
      base_url: null,
      scopes: null,
      expires_at: null,
      refresh_expires_at: null,
      updated_at: null,
    });
    await flushAsync(fixture);

    const connectBtn = el.querySelector(
      '[data-testid="melhor-envio-connect-btn"]',
    ) as HTMLButtonElement;
    expect(connectBtn.disabled).toBe(true);
    expect(el.querySelector('[data-testid="melhor-envio-status-badge"]')?.textContent).toContain(
      'Não configurado',
    );
  });
});
