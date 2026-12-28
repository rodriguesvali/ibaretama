import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';
import { StorefrontLayout } from '../../layouts/storefront/storefront-layout';
import { AccessHelpPage } from './access-help-page';
import { PrivacyPage } from './privacy-page';
import { ReturnPolicyPage } from './return-policy-page';

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

describe('Onda 6B — Honest Offline Banner (UX-06), Institutional/LGPD Pages, and Access Help (LOG-08)', () => {
  let httpMock: HttpTestingController;

  afterEach(() => {
    httpMock?.verify();
  });

  it('displays honest offline banner in StorefrontLayout when connectivity drops (UX-06)', async () => {
    await TestBed.configureTestingModule({
      imports: [StorefrontLayout],
      providers: [provideRouter([]), provideHttpClient(), provideHttpClientTesting()],
    }).compileComponents();

    const network = TestBed.inject(NetworkStatusService);
    network.setOnlineForTesting(true);
    const fixture = TestBed.createComponent(StorefrontLayout);
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelector('[data-testid="offline-banner"]')).toBeNull();

    network.setOnlineForTesting(false);
    fixture.detectChanges();
    const banner = fixture.nativeElement.querySelector('[data-testid="offline-banner"]');
    expect(banner).toBeTruthy();
    expect(banner.textContent).toContain('Sem conexão com a internet');
  });

  it('submits public access-help ticket and displays protocol (LOG-08 / UX-03)', async () => {
    await TestBed.configureTestingModule({
      imports: [AccessHelpPage],
      providers: [provideHttpClient(), provideHttpClientTesting()],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const fixture = TestBed.createComponent(AccessHelpPage);
    fixture.detectChanges();
    const el = fixture.nativeElement as HTMLElement;

    const emailInput = el.querySelector('[data-testid="access-help-email"]') as HTMLInputElement;
    const subjInput = el.querySelector('[data-testid="access-help-subject"]') as HTMLInputElement;
    const msgInput = el.querySelector('[data-testid="access-help-message"]') as HTMLTextAreaElement;

    emailInput.value = 'visitante@example.com';
    emailInput.dispatchEvent(new Event('input'));
    subjInput.value = 'Login no WebView';
    subjInput.dispatchEvent(new Event('input'));
    msgInput.value = 'Botao Google nao abriu no YouTube.';
    msgInput.dispatchEvent(new Event('input'));
    await flushAsync(fixture);

    const submitBtn = el.querySelector('[data-testid="access-help-submit"]') as HTMLButtonElement;
    expect(submitBtn.disabled).toBe(false);
    const form = el.querySelector('form') as HTMLFormElement;
    form.dispatchEvent(new Event('submit'));

    const req = httpMock.expectOne('/api/v1/public/support/access-help');
    expect(req.request.method).toBe('POST');
    req.flush({ public_protocol: 'SUP-00000042', status: 'OPEN' });
    await flushAsync(fixture);

    expect(el.querySelector('[data-testid="access-help-protocol"]')?.textContent).toContain(
      'SUP-00000042',
    );
  });

  it('renders ReturnPolicyPage and enables authenticated LGPD export on PrivacyPage (DAT-06)', async () => {
    const authStub = {
      isAuthenticated: signal(true).asReadonly(),
      ensureSessionLoaded: () => Promise.resolve(true),
    };
    await TestBed.configureTestingModule({
      imports: [ReturnPolicyPage, PrivacyPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: authStub },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const policyFixture = TestBed.createComponent(ReturnPolicyPage);
    policyFixture.detectChanges();
    expect(policyFixture.nativeElement.textContent).toContain('raiz nua');

    const privacyFixture = TestBed.createComponent(PrivacyPage);
    privacyFixture.detectChanges();
    const exportBtn = privacyFixture.nativeElement.querySelector(
      '[data-testid="lgpd-export-btn"]',
    ) as HTMLButtonElement;
    expect(exportBtn).toBeTruthy();
    exportBtn.click();

    const req = httpMock.expectOne('/api/v1/me/privacy/export');
    expect(req.request.method).toBe('GET');
    req.flush({
      exported_at: '2026-12-27T17:00:00Z',
      user_id: 'u-123',
      role: 'CUSTOMER',
      profile: { full_name: 'Maria', contact_email: 'maria@example.com', phone: null },
      addresses: [],
      orders: [],
      support_tickets: [],
    });
    await flushAsync(privacyFixture);

    expect(
      privacyFixture.nativeElement.querySelector('[data-testid="lgpd-export-preview"]')?.textContent,
    ).toContain('maria@example.com');
  });
});
