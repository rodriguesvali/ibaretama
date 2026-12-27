import { signal } from '@angular/core';
import { AdminProductDto } from '../catalog/catalog.models';
import { CatalogService } from '../catalog/catalog.service';

export class AdminProductOptions {
  private sequence = 0;
  private readonly known = signal(new Map<string, AdminProductDto>());

  readonly products = signal<AdminProductDto[]>([]);
  readonly page = signal(1);
  readonly hasNext = signal(false);
  readonly loading = signal(false);

  constructor(private readonly catalog: Pick<CatalogService, 'listAdminProducts' | 'getAdminProduct'>) {}

  product(id: string): AdminProductDto | undefined {
    return this.known().get(id);
  }

  async load(query: string, page = 1): Promise<void> {
    const request = ++this.sequence;
    this.loading.set(true);
    try {
      const result = await this.catalog.listAdminProducts({ q: query.trim(), page, page_size: 30 });
      if (request !== this.sequence) return;
      this.remember(result.items);
      this.products.set(result.items);
      this.page.set(result.page);
      this.hasNext.set(result.page * result.page_size < result.total);
    } finally {
      if (request === this.sequence) this.loading.set(false);
    }
  }

  async loadSelected(ids: readonly string[]): Promise<void> {
    const missing = [...new Set(ids)].filter((id) => id && !this.product(id));
    for (let index = 0; index < missing.length; index += 10) {
      const products = await Promise.allSettled(
        missing.slice(index, index + 10).map((id) => this.catalog.getAdminProduct(id)),
      );
      this.remember(products.flatMap((result) => result.status === 'fulfilled' ? [result.value] : []));
    }
  }

  private remember(products: AdminProductDto[]): void {
    this.known.update((previous) => {
      const next = new Map(previous);
      for (const product of products) next.set(product.id, product);
      return next;
    });
  }
}
