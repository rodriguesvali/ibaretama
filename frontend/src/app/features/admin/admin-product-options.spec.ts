import { describe, expect, it, vi } from 'vitest';
import { AdminProductOptions } from './admin-product-options';
import { AdminProductDto } from '../catalog/catalog.models';

describe('AdminProductOptions', () => {
  it('finds products beyond the initial page and retains previously selected products', async () => {
    const first = { id: 'first', sku: 'SKU-001' } as AdminProductDto;
    const later = { id: 'later', sku: 'SKU-101' } as AdminProductDto;
    const catalog = {
      listAdminProducts: vi.fn()
        .mockResolvedValueOnce({ items: [first], total: 101, page: 1, page_size: 30 })
        .mockResolvedValueOnce({ items: [later], total: 101, page: 4, page_size: 30 }),
      getAdminProduct: vi.fn(),
    };
    const options = new AdminProductOptions(catalog);

    await options.load('');
    expect(options.hasNext()).toBe(true);
    await options.load('', 4);
    expect(catalog.listAdminProducts).toHaveBeenLastCalledWith({ q: '', page: 4, page_size: 30 });
    expect(options.products()).toEqual([later]);
    expect(options.product(first.id)).toBe(first);
    expect(options.hasNext()).toBe(false);
  });

  it('loads associated products missing from the results by ID', async () => {
    const current = { id: 'associated', sku: 'SKU-105' } as AdminProductDto;
    const catalog = {
      listAdminProducts: vi.fn(),
      getAdminProduct: vi.fn().mockResolvedValue(current),
    };
    const options = new AdminProductOptions(catalog);

    await options.loadSelected([current.id, current.id]);
    expect(catalog.getAdminProduct).toHaveBeenCalledTimes(1);
    expect(catalog.getAdminProduct).toHaveBeenCalledWith(current.id);
    expect(options.product(current.id)).toBe(current);
  });
});
