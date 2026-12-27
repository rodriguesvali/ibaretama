import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { AuthService } from '../../../core/auth/auth.service';
import { AdminLayout } from '../../../layouts/admin/admin-layout';
import { AdminUsersPage } from './admin-users-page';

async function flushAsync(fixture: { whenStable(): Promise<unknown>; detectChanges(): void }) {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await fixture.whenStable();
  fixture.detectChanges();
}

function makeAuthStub(role: 'MANAGER' | 'ADMIN', userId = 'admin-1') {
  const userSig = signal({ id: userId, role, is_active: true });
  return {
    user: userSig.asReadonly(),
    profile: signal({ full_name: role === 'ADMIN' ? 'Admin' : 'Gestora' }).asReadonly(),
    isAuthenticated: signal(true).asReadonly(),
    isStaff: signal(true).asReadonly(),
    isAdmin: signal(role === 'ADMIN').asReadonly(),
    logout: async () => undefined,
  };
}

describe('AdminUsersPage — RBAC, Role Filters, Search & Role Management (ADR-006 / LOG-07)', () => {
  let httpMock: HttpTestingController;

  afterEach(() => {
    httpMock?.verify();
  });

  it('hides Usuários navigation link from MANAGER in AdminLayout', async () => {
    await TestBed.configureTestingModule({
      imports: [AdminLayout],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: makeAuthStub('MANAGER', 'mgr-1') },
      ],
    }).compileComponents();

    const fixture = TestBed.createComponent(AdminLayout);
    fixture.detectChanges();
    expect(fixture.nativeElement.querySelector('[data-testid="nav-admin-users"]')).toBeNull();
  });

  it('defaults to STAFF filter, supports filtering CUSTOMER + search, and promotes user via PATCH', async () => {
    await TestBed.configureTestingModule({
      imports: [AdminLayout, AdminUsersPage],
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: AuthService, useValue: makeAuthStub('ADMIN', 'admin-1') },
      ],
    }).compileComponents();
    httpMock = TestBed.inject(HttpTestingController);

    const layoutFixture = TestBed.createComponent(AdminLayout);
    layoutFixture.detectChanges();
    expect(layoutFixture.nativeElement.querySelector('[data-testid="nav-admin-users"]')).toBeTruthy();

    const fixture = TestBed.createComponent(AdminUsersPage);
    fixture.detectChanges();

    // Initial load defaults to role=STAFF so admins/managers are separated from thousands of customers
    httpMock.expectOne('/api/v1/admin/users?limit=50&offset=0&role=STAFF').flush([
      {
        id: 'admin-1',
        role: 'ADMIN',
        is_active: true,
        full_name: 'Cida Admin',
        contact_email: 'cidadovale8@gmail.com',
        created_at: '2026-12-20T14:00:00Z',
      },
    ]);
    await flushAsync(fixture);

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelectorAll('[data-testid="admin-user-card"]').length).toBe(1);
    const selfSelect = el.querySelector('[data-testid="user-role-select"]') as HTMLSelectElement;
    expect(selfSelect.disabled).toBe(true);

    // Switch to CUSTOMER filter tab
    const custTab = el.querySelector('[data-testid="filter-role-CUSTOMER"]') as HTMLButtonElement;
    custTab.click();
    httpMock.expectOne('/api/v1/admin/users?limit=50&offset=0&role=CUSTOMER').flush([
      {
        id: 'cust-2',
        role: 'CUSTOMER',
        is_active: true,
        full_name: 'Vali Rodrigues',
        contact_email: 'rodriguesvali@gmail.com',
        created_at: '2026-12-27T14:30:00Z',
      },
    ]);
    await flushAsync(fixture);

    // Search by email
    const searchInput = el.querySelector('[data-testid="users-search-input"]') as HTMLInputElement;
    searchInput.value = 'rodriguesvali@gmail.com';
    searchInput.dispatchEvent(new Event('input'));
    const form = el.querySelector('form') as HTMLFormElement;
    form.dispatchEvent(new Event('submit'));

    httpMock
      .expectOne('/api/v1/admin/users?limit=50&offset=0&role=CUSTOMER&q=rodriguesvali@gmail.com')
      .flush([
        {
          id: 'cust-2',
          role: 'CUSTOMER',
          is_active: true,
          full_name: 'Vali Rodrigues',
          contact_email: 'rodriguesvali@gmail.com',
          created_at: '2026-12-27T14:30:00Z',
        },
      ]);
    await flushAsync(fixture);

    // Promote customer to MANAGER
    const targetSelect = el.querySelector('[data-testid="user-role-select"]') as HTMLSelectElement;
    targetSelect.value = 'MANAGER';
    targetSelect.dispatchEvent(new Event('change'));
    fixture.detectChanges();

    const saveBtn = el.querySelector('[data-testid="save-user-role-btn"]') as HTMLButtonElement;
    expect(saveBtn.disabled).toBe(false);
    saveBtn.click();

    const patchReq = httpMock.expectOne('/api/v1/admin/users/cust-2/role');
    expect(patchReq.request.method).toBe('PATCH');
    expect(patchReq.request.body).toEqual({ role: 'MANAGER' });
    patchReq.flush({ id: 'cust-2', role: 'MANAGER', is_active: true });

    // After PATCH, list refreshes cleanly
    await new Promise((resolve) => setTimeout(resolve, 0));
    httpMock
      .expectOne('/api/v1/admin/users?limit=50&offset=0&role=CUSTOMER&q=rodriguesvali@gmail.com')
      .flush([]);
    await flushAsync(fixture);

    expect(el.querySelector('[data-testid="users-feedback"]')?.textContent).toContain('MANAGER');
  });
});
