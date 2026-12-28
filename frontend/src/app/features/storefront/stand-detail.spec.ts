import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';
import { of } from 'rxjs';

import { StandDetail } from './stand-detail';
import { PublicStandDetailDto } from '../stands/stands.models';

describe('StandDetail — PUBLISHED, SUSPENDED, and CLOSED URL preservation (DOM-05 / DOM-06)', () => {
  let httpMock: HttpTestingController;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [StandDetail],
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([]),
        {
          provide: ActivatedRoute,
          useValue: {
            paramMap: of(convertToParamMap({ slug: 'stand-domingo' })),
            snapshot: { paramMap: convertToParamMap({ slug: 'stand-domingo' }) },
          },
        },
      ],
    }).compileComponents();

    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('preserves SUSPENDED stand URL with explicit notice and navigation to other stands', async () => {
    const fixture = TestBed.createComponent(StandDetail);
    fixture.detectChanges();

    const suspended: PublicStandDetailDto = {
      id: '66666666-6666-6666-6666-666666666666',
      title: 'Stand Domingo',
      description: 'Vitrine especial de domingo',
      slug: 'stand-domingo',
      status: 'SUSPENDED',
      purchasing_enabled: false,
      status_notice: 'Este stand está temporariamente suspenso para compras.',
      cover_url_300: null,
      cover_url_800: null,
      cover_url_1600: null,
      youtube_url: null,
      published_at: '2026-12-20T12:00:00Z',
      items: [],
    };

    httpMock.expectOne('/api/v1/stands/stand-domingo').flush(suspended);
    await new Promise((resolve) => setTimeout(resolve, 0));
    await fixture.whenStable();
    fixture.detectChanges();

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="stand-inactive-badge"]')?.textContent).toContain(
      'Suspenso',
    );
    expect(el.querySelector('[data-testid="stand-status-notice"]')?.textContent).toContain(
      'temporariamente suspenso',
    );
    expect(el.querySelectorAll('app-product-card').length).toBe(0);
  });

  it('renders PUBLISHED stand products including out-of-stock items labeled Esgotado', async () => {
    const fixture = TestBed.createComponent(StandDetail);
    fixture.detectChanges();

    const published: PublicStandDetailDto = {
      id: '66666666-6666-6666-6666-666666666666',
      title: 'Stand Domingo',
      description: 'Vitrine especial de domingo',
      slug: 'stand-domingo',
      status: 'PUBLISHED',
      purchasing_enabled: true,
      status_notice: null,
      cover_url_300: null,
      cover_url_800: null,
      cover_url_1600: null,
      youtube_url: null,
      published_at: '2026-12-20T12:00:00Z',
      items: [
        {
          id: '77777777-7777-7777-7777-777777777777',
          sku: 'STD-OOS-1',
          slug: 'planta-esgotada',
          commercial_name: 'Planta Esgotada',
          description: 'Sem saldo',
          modality: 'STANDARD',
          family_id: null,
          genus_id: null,
          species_id: null,
          family_name: null,
          genus_name: null,
          species_name: null,
          cultivar: null,
          hybrid: null,
          variegation: 'UNKNOWN',
          cristation: 'UNKNOWN',
          light_care: null,
          watering_care: null,
          currency: 'BRL',
          price_regular: '34.90',
          effective_price: '34.90',
          availability: 'OUT_OF_STOCK',
          shipping_notice: 'Envio exclusivamente em raiz nua.',
          images: [],
          kit_components: [],
        },
      ],
    };

    httpMock.expectOne('/api/v1/stands/stand-domingo').flush(published);
    await new Promise((resolve) => setTimeout(resolve, 0));
    await fixture.whenStable();
    fixture.detectChanges();

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelectorAll('app-product-card').length).toBe(1);
    expect(el.textContent).toContain('Planta Esgotada');
    expect(el.textContent).toContain('Esgotado');
  });
});
