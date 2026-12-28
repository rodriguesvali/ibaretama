import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';
import { of } from 'rxjs';

import { ProductDetail } from './product-detail';
import { formatBrl } from '../../shared/format-brl';
import { PublicProductDto } from '../catalog/catalog.models';

describe('ProductDetail & BRL formatting (DOM-03 / DOM-09 / LOG-01)', () => {
  let httpMock: HttpTestingController;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [ProductDetail],
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([]),
        {
          provide: ActivatedRoute,
          useValue: {
            paramMap: of(convertToParamMap({ slug: 'echeveria-laui-matriz' })),
            snapshot: { paramMap: convertToParamMap({ slug: 'echeveria-laui-matriz' }) },
          },
        },
      ],
    }).compileComponents();

    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('formats exact decimal BRL strings without float drift', () => {
    expect(formatBrl('189.90')).toBe('R$ 189,90');
    expect(formatBrl('1234.50')).toBe('R$ 1.234,50');
    expect(formatBrl('0.05')).toBe('R$ 0,05');
  });

  it('displays real photo label, UNIQUE_AVAILABLE badge, BRL price, bare-root notice, and zero private cost', async () => {
    const fixture = TestBed.createComponent(ProductDetail);
    fixture.detectChanges();

    const sample: PublicProductDto = {
      id: '33333333-3333-3333-3333-333333333333',
      sku: 'UNQ-LAUI-01',
      slug: 'echeveria-laui-matriz',
      commercial_name: 'Echeveria Laui Matriz',
      description: 'Exemplar único cultivado em sol pleno.',
      modality: 'UNIQUE',
      family_id: null,
      genus_id: null,
      species_id: null,
      family_name: 'Crassulaceae',
      genus_name: 'Echeveria',
      species_name: 'laui',
      cultivar: null,
      hybrid: null,
      variegation: 'NO',
      cristation: 'NO',
      light_care: 'Sol pleno',
      watering_care: 'Regar com substrato seco',
      currency: 'BRL',
      price_regular: '189.90',
      effective_price: '189.90',
      availability: 'UNIQUE_AVAILABLE',
      shipping_notice: 'Envio exclusivamente em raiz nua (sem vaso e sem substrato).',
      images: [
        {
          id: '44444444-4444-4444-4444-444444444444',
          storage_key: '55555555-5555-5555-5555-555555555555',
          position: 0,
          is_primary: true,
          representation_kind: 'REAL',
          alt_text: 'Foto real da matriz',
          width_px: 800,
          height_px: 800,
          url_300: '/media/images/55555555-5555-5555-5555-555555555555/300.webp',
          url_800: '/media/images/55555555-5555-5555-5555-555555555555/800.webp',
          url_1600: '/media/images/55555555-5555-5555-5555-555555555555/1600.webp',
        },
      ],
      kit_components: [],
    };

    httpMock.expectOne('/api/v1/products/echeveria-laui-matriz').flush(sample);
    await new Promise((resolve) => setTimeout(resolve, 0));
    await fixture.whenStable();
    fixture.detectChanges();

    const el = fixture.nativeElement as HTMLElement;
    expect(el.querySelector('[data-testid="product-availability-badge"]')?.textContent).toContain(
      'Exemplar único disponível',
    );
    expect(el.querySelector('[data-testid="product-effective-price"]')?.textContent).toContain(
      'R$ 189,90',
    );
    expect(el.querySelector('[data-testid="photo-representation-label"]')?.textContent).toContain(
      'Foto real do exemplar',
    );
    expect(el.querySelector('[data-testid="bare-root-notice"]')?.textContent).toContain(
      'raiz nua',
    );
    expect(el.textContent).not.toContain('Custo interno');
  });
});
