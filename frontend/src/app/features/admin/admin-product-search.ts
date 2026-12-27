import { Component, input, output } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { extractProblemDetail } from '../../shared/format-brl';
import { AdminProductOptions } from './admin-product-options';

@Component({
  selector: 'app-admin-product-search',
  imports: [FormsModule, MatButtonModule],
  template: `
    <form class="flex flex-wrap items-end gap-2" (ngSubmit)="search()">
      <label class="grow text-sm">
        Buscar produto por nome ou SKU
        <input
          name="productQuery"
          [(ngModel)]="query"
          class="mt-1 block w-full rounded border border-neutral-300 px-2 py-2"
        />
      </label>
      <button mat-stroked-button type="submit" [disabled]="options().loading()">Buscar</button>
    </form>
    <div class="flex flex-wrap items-center gap-2 text-sm">
      <button mat-button type="button" [disabled]="options().loading() || options().page() === 1"
        (click)="load(options().page() - 1)">Anterior</button>
      <span aria-live="polite">Página {{ options().page() }}</span>
      <button mat-button type="button" [disabled]="options().loading() || !options().hasNext()"
        (click)="load(options().page() + 1)">Próxima</button>
    </div>
  `,
})
export class AdminProductSearch {
  readonly options = input.required<AdminProductOptions>();
  readonly failed = output<string>();
  readonly pageLoaded = output<void>();

  protected query = '';
  private appliedQuery = '';

  protected async search(): Promise<void> {
    this.appliedQuery = this.query;
    await this.load(1);
  }

  protected async load(page: number): Promise<void> {
    try {
      await this.options().load(this.appliedQuery, page);
      this.pageLoaded.emit();
    } catch (error) {
      this.failed.emit(extractProblemDetail(error));
    }
  }
}
