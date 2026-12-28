import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { DEFAULT_CURRENCY_CODE, LOCALE_ID } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { Router } from '@angular/router';

import { App } from './app';
import { appConfig } from './app.config';
import { MeResponse } from './core/auth/auth.models';

function sessionFor(role: 'ADMIN' | 'MANAGER' | 'CUSTOMER'): MeResponse {
  return {
    user: {
      id: '11111111-1111-1111-1111-111111111111',
      role,
      is_active: true,
      created_at: '2026-12-20T12:00:00Z',
    },
    profile: {
      id: '22222222-2222-2222-2222-222222222222',
      full_name: 'Usuario Teste',
      contact_email: 'user@example.com',
      phone: null,
    },
    csrf_token: 'csrf-token-test',
  };
}

async function waitForHttpRequest(
  httpMock: HttpTestingController,
  url: string,
  maxTicks = 60,
) {
  for (let i = 0; i < maxTicks; i++) {
    const matches = httpMock.match(url);
    if (matches.length > 0) {
      return matches[0];
    }
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error(`Timed out waiting for HTTP request to ${url}`);
}

describe('App foundation, lazy layouts, and auth guards', () => {
  let httpMock: HttpTestingController;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [App],
      providers: [...appConfig.providers, provideHttpClientTesting()],
    }).compileComponents();

    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('configures pt-BR locale and BRL currency', () => {
    expect(TestBed.inject(LOCALE_ID)).toBe('pt-BR');
    expect(TestBed.inject(DEFAULT_CURRENCY_CODE)).toBe('BRL');
  });

  it('renders storefront layout with accessible landmarks at root route', async () => {
    const router = TestBed.inject(Router);
    const fixture = TestBed.createComponent(App);

    await router.navigateByUrl('/');
    fixture.detectChanges();
    const standsReq = await waitForHttpRequest(httpMock, '/api/v1/stands');
    standsReq.flush([]);
    for (const req of httpMock.match('/api/v1/me')) {
      req.flush({}, { status: 401, statusText: 'Unauthorized' });
    }
    for (const req of httpMock.match('/api/v1/cart')) {
      req.flush({
        cart_id: null,
        status: 'ACTIVE',
        version: 0,
        expires_at: null,
        items: [],
        subtotal: '0.00',
        total_items: 0,
        has_blocking_divergences: false,
      });
    }
    await fixture.whenStable();
    fixture.detectChanges();

    const compiled = fixture.nativeElement as HTMLElement;
    expect(compiled.querySelector('header')).toBeTruthy();
    expect(compiled.querySelector('nav[aria-label="Navegação principal"]')).toBeTruthy();
    expect(compiled.querySelector('main#main-content')).toBeTruthy();
    expect(compiled.querySelector('h1')?.textContent).toContain('Ibaretama');
    expect(compiled.textContent).not.toContain('Ibaretama Admin');
  });

  it('redirects unauthenticated visitors from /conta to /entrar', async () => {
    const router = TestBed.inject(Router);
    const fixture = TestBed.createComponent(App);

    const navPromise = router.navigateByUrl('/conta');
    const meReq = await waitForHttpRequest(httpMock, '/api/v1/me');
    meReq.flush({}, { status: 401, statusText: 'Unauthorized' });
    await navPromise;
    await fixture.whenStable();
    for (const req of httpMock.match('/api/v1/cart')) {
      req.flush({
        cart_id: null,
        status: 'ACTIVE',
        version: 0,
        expires_at: null,
        items: [],
        subtotal: '0.00',
        total_items: 0,
        has_blocking_divergences: false,
      });
    }

    const cfgReq = await waitForHttpRequest(httpMock, '/api/v1/auth/config');
    cfgReq.flush({ google_client_id: null });
    await fixture.whenStable();

    expect(router.url).toContain('/entrar');
  });

  it('blocks CUSTOMER from /admin and redirects to storefront', async () => {
    const router = TestBed.inject(Router);
    const fixture = TestBed.createComponent(App);

    const navPromise = router.navigateByUrl('/admin');
    const meReq = await waitForHttpRequest(httpMock, '/api/v1/me');
    meReq.flush(sessionFor('CUSTOMER'));
    await navPromise;
    fixture.detectChanges();
    const standsReq = await waitForHttpRequest(httpMock, '/api/v1/stands');
    standsReq.flush([]);
    for (const req of httpMock.match('/api/v1/cart')) {
      req.flush({
        cart_id: null,
        status: 'ACTIVE',
        version: 0,
        expires_at: null,
        items: [],
        subtotal: '0.00',
        total_items: 0,
        has_blocking_divergences: false,
      });
    }
    await fixture.whenStable();

    expect(router.url).toBe('/');
  });

  it('lazy-loads independent administration layout at /admin for MANAGER/ADMIN', async () => {
    const router = TestBed.inject(Router);
    const fixture = TestBed.createComponent(App);

    const navPromise = router.navigateByUrl('/admin');
    const meReq = await waitForHttpRequest(httpMock, '/api/v1/me');
    meReq.flush(sessionFor('MANAGER'));
    await navPromise;
    await fixture.whenStable();

    const compiled = fixture.nativeElement as HTMLElement;
    expect(router.url).toBe('/admin');
    expect(compiled.querySelector('nav[aria-label="Navegação administrativa"]')).toBeTruthy();
    expect(compiled.querySelector('main#admin-main-content')).toBeTruthy();
    expect(compiled.querySelector('h1')?.textContent).toContain('Painel Administrativo');
  });
});
