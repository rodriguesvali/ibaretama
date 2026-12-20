import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';

import { MeResponse } from '../../../core/auth/auth.models';
import { AuthService } from '../../../core/auth/auth.service';
import {
  AdminInventoryBalanceDto,
  InventorySettingsDto,
  StockIncidentDto,
} from '../../inventory/inventory.models';
import { AdminInventoryPage } from './admin-inventory-page';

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

const SAMPLE_BALANCES: AdminInventoryBalanceDto[] = [
  {
    product_id: 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
    sku: 'STD-POTE6',
    commercial_name: 'Echeveria Elegans Pote 6',
    modality: 'STANDARD',
    status: 'ACTIVE',
    has_initial_entry: true,
    balances: {
      physical: 8,
      reserved: 2,
      sold: 1,
      reserved_deficit: 1,
      sold_deficit: 0,
    },
    available_qty: 5,
    open_incidents_count: 1,
  },
  {
    product_id: 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
    sku: 'UNQ-CRISTATA-01',
    commercial_name: 'Echeveria Cristata Rara #01',
    modality: 'UNIQUE',
    status: 'ACTIVE',
    has_initial_entry: true,
    balances: {
      physical: 0,
      reserved: 0,
      sold: 0,
      reserved_deficit: 0,
      sold_deficit: 1,
    },
    available_qty: 0,
    open_incidents_count: 1,
  },
];

const SAMPLE_SETTINGS: InventorySettingsDto = {
  reservation_ttl_minutes: 30,
  updated_by: null,
  updated_at: '2026-12-20T12:00:00Z',
};

const SAMPLE_INCIDENTS: StockIncidentDto[] = [
  {
    id: 'inc-unique-1',
    product_id: 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
    product_sku: 'UNQ-CRISTATA-01',
    product_name: 'Echeveria Cristata Rara #01',
    product_modality: 'UNIQUE',
    incident_type: 'COMMITTED_SOLD_DEFICIT',
    status: 'OPEN',
    quantity: 1,
    remaining_qty: 1,
    blocking: true,
    reservation_id: null,
    order_id: '33333333-3333-3333-3333-333333333333',
    reason: 'Avaria irreversivel no exemplar unico vendido',
    resolution_note: null,
    actor_id: '11111111-1111-1111-1111-111111111111',
    resolved_by: null,
    created_at: '2026-12-20T13:00:00Z',
    updated_at: '2026-12-20T13:00:00Z',
    resolved_at: null,
  },
  {
    id: 'inc-std-1',
    product_id: 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
    product_sku: 'STD-POTE6',
    product_name: 'Echeveria Elegans Pote 6',
    product_modality: 'STANDARD',
    incident_type: 'COMMITTED_RESERVED_DEFICIT',
    status: 'OPEN',
    quantity: 1,
    remaining_qty: 1,
    blocking: true,
    reservation_id: '44444444-4444-4444-4444-444444444444',
    order_id: null,
    reason: 'Perda de unidade reservada',
    resolution_note: null,
    actor_id: '11111111-1111-1111-1111-111111111111',
    resolved_by: null,
    created_at: '2026-12-20T13:10:00Z',
    updated_at: '2026-12-20T13:10:00Z',
    resolved_at: null,
  },
];

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

describe('AdminInventoryPage — RBAC TTL, LOG-06 deficits, movements, and SKU transfers', () => {
  let httpMock: HttpTestingController;
  let auth: AuthService;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [AdminInventoryPage],
      providers: [provideHttpClient(), provideHttpClientTesting()],
    }).compileComponents();

    httpMock = TestBed.inject(HttpTestingController);
    auth = TestBed.inject(AuthService);
  });

  afterEach(() => {
    httpMock.verify();
  });

  async function initPageWithRole(role: 'ADMIN' | 'MANAGER') {
    const loadPromise = auth.loadSession();
    httpMock.expectOne('/api/v1/me').flush(buildSession(role));
    await loadPromise;

    const fixture = TestBed.createComponent(AdminInventoryPage);
    fixture.detectChanges();

    const balReq = httpMock.expectOne('/api/v1/admin/inventory/balances');
    expect(balReq.request.withCredentials).toBe(true);
    balReq.flush(SAMPLE_BALANCES);

    const cfgReq = httpMock.expectOne('/api/v1/admin/inventory/settings');
    expect(cfgReq.request.withCredentials).toBe(true);
    cfgReq.flush(SAMPLE_SETTINGS);

    await settle();
    await fixture.whenStable();
    fixture.detectChanges();
    return fixture;
  }

  it('keeps reservation TTL strictly read-only for MANAGER and displays deficits', async () => {
    const fixture = await initPageWithRole('MANAGER');
    const el = fixture.nativeElement as HTMLElement;

    expect(el.querySelector('[data-testid="reservation-ttl-editor"]')).toBeNull();
    expect(el.querySelector('[data-testid="reservation-ttl-readonly"]')).not.toBeNull();
    expect(el.textContent).toContain('30 minutos');
    expect(el.textContent).toContain('Déficit comprometido');
    expect(el.textContent).toContain('UNQ-CRISTATA-01');
  });

  it('allows ADMIN to edit and persist reservation_ttl_minutes', async () => {
    const fixture = await initPageWithRole('ADMIN');
    const el = fixture.nativeElement as HTMLElement;

    expect(el.querySelector('[data-testid="reservation-ttl-editor"]')).not.toBeNull();
    expect(el.querySelector('[data-testid="reservation-ttl-readonly"]')).toBeNull();

    const comp = fixture.componentInstance as unknown as {
      reservationTtlDraft: number;
      saveReservationTtl: () => Promise<void>;
    };
    comp.reservationTtlDraft = 45;
    const savePromise = comp.saveReservationTtl();

    const patchReq = httpMock.expectOne('/api/v1/admin/inventory/settings');
    expect(patchReq.request.method).toBe('PATCH');
    expect(patchReq.request.withCredentials).toBe(true);
    expect(patchReq.request.body).toEqual({ reservation_ttl_minutes: 45 });
    patchReq.flush({
      reservation_ttl_minutes: 45,
      updated_by: '11111111-1111-1111-1111-111111111111',
      updated_at: '2026-12-20T14:00:00Z',
    });

    await savePromise;
    await settle();
    fixture.detectChanges();
    expect(el.textContent).toContain('45 minutos');
  });

  it('blocks unilateral reallocation UI for UNIQUE deficits while allowing reallocation for STANDARD deficits', async () => {
    const fixture = await initPageWithRole('MANAGER');
    const comp = fixture.componentInstance as unknown as {
      activeTab: { set: (v: 'operations' | 'incidents' | 'history') => void };
    };

    comp.activeTab.set('incidents');
    fixture.detectChanges();

    const incReq = httpMock.expectOne('/api/v1/admin/inventory/incidents?status=OPEN');
    expect(incReq.request.withCredentials).toBe(true);
    incReq.flush(SAMPLE_INCIDENTS);

    await settle();
    await fixture.whenStable();
    fixture.detectChanges();

    const el = fixture.nativeElement as HTMLElement;
    const uniqueCard = el.querySelector('[data-testid="incident-card-inc-unique-1"]') as HTMLElement;
    const stdCard = el.querySelector('[data-testid="incident-card-inc-std-1"]') as HTMLElement;

    expect(uniqueCard).not.toBeNull();
    expect(uniqueCard.querySelector('[data-testid="unique-deficit-guidance"]')).not.toBeNull();
    expect(uniqueCard.querySelector('[data-testid="reallocate-deficit-btn"]')).toBeNull();

    expect(stdCard).not.toBeNull();
    expect(stdCard.querySelector('[data-testid="unique-deficit-guidance"]')).toBeNull();
    const reallocateBtn = stdCard.querySelector(
      '[data-testid="reallocate-deficit-btn"]',
    ) as HTMLButtonElement;
    expect(reallocateBtn).not.toBeNull();
    expect(reallocateBtn.disabled).toBe(false);
  });

  it('submits movements and correlated SKU transfers with credentials and reloads balances', async () => {
    const fixture = await initPageWithRole('MANAGER');
    const comp = fixture.componentInstance as unknown as {
      movementProductId: string;
      movementType: string;
      movementQuantity: number;
      movementReason: string;
      submitMovement: () => Promise<void>;
      transferSourceId: string;
      transferTargetId: string;
      transferQuantity: number;
      transferReason: string;
      submitTransfer: () => Promise<void>;
    };

    comp.movementProductId = SAMPLE_BALANCES[0].product_id;
    comp.movementType = 'RESTOCK';
    comp.movementQuantity = 4;
    comp.movementReason = 'Novo lote estufa';

    const movPromise = comp.submitMovement();
    const movReq = httpMock.expectOne('/api/v1/admin/inventory/movements');
    expect(movReq.request.method).toBe('POST');
    expect(movReq.request.withCredentials).toBe(true);
    expect(movReq.request.body).toEqual({
      product_id: SAMPLE_BALANCES[0].product_id,
      movement_type: 'RESTOCK',
      quantity: 4,
      reason: 'Novo lote estufa',
    });
    movReq.flush({
      product_id: SAMPLE_BALANCES[0].product_id,
      movement_id: 'mov-1',
      movement_type: 'RESTOCK',
      quantity: 4,
      balances: { physical: 12, reserved: 2, sold: 1, reserved_deficit: 1, sold_deficit: 0 },
      available_qty: 9,
      incident_id: null,
    });

    await settle();
    httpMock.expectOne('/api/v1/admin/inventory/balances').flush(SAMPLE_BALANCES);
    await movPromise;

    comp.transferSourceId = SAMPLE_BALANCES[0].product_id;
    comp.transferTargetId = SAMPLE_BALANCES[1].product_id;
    comp.transferQuantity = 1;
    comp.transferReason = 'Reclassificacao controlada';

    const trPromise = comp.submitTransfer();
    const trReq = httpMock.expectOne('/api/v1/admin/inventory/transfers');
    expect(trReq.request.method).toBe('POST');
    expect(trReq.request.withCredentials).toBe(true);
    expect(trReq.request.body).toEqual({
      source_product_id: SAMPLE_BALANCES[0].product_id,
      target_product_id: SAMPLE_BALANCES[1].product_id,
      quantity: 1,
      reason: 'Reclassificacao controlada',
    });
    trReq.flush({
      correlation_id: '99999999-9999-9999-9999-999999999999',
      source_movement_id: 'm-out',
      target_movement_id: 'm-in',
      source_product_id: SAMPLE_BALANCES[0].product_id,
      target_product_id: SAMPLE_BALANCES[1].product_id,
      quantity: 1,
      source_balances: SAMPLE_BALANCES[0].balances,
      target_balances: SAMPLE_BALANCES[1].balances,
    });

    await settle();
    httpMock.expectOne('/api/v1/admin/inventory/balances').flush(SAMPLE_BALANCES);
    await trPromise;

    await settle();
    fixture.detectChanges();
    expect((fixture.nativeElement as HTMLElement).textContent).toContain('99999999');
  });
});
