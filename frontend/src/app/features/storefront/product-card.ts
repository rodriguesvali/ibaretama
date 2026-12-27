import { Component, computed, inject, input, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import {
  availabilityBadge,
  extractProblemDetail,
  formatBrl,
  modalityLabel,
  representationLabel,
} from '../../shared/format-brl';
import { PublicProductDto } from '../catalog/catalog.models';
import { CartService } from '../checkout/cart.service';

@Component({
  selector: 'app-product-card',
  imports: [RouterLink, MatButtonModule],
  template: `
    <article
      class="rounded-lg border border-black/10 bg-white overflow-hidden flex flex-col h-full transition-colors hover:border-emerald-700/40"
    >
      <a
        [routerLink]="['/produtos', product().slug]"
        class="block relative aspect-square bg-neutral-100 overflow-hidden focus:outline-none focus:ring-2 focus:ring-inset focus:ring-emerald-700"
      >
        @if (primaryImage(); as img) {
          <img
            [src]="img.url_800"
            [alt]="img.alt_text || product().commercial_name"
            class="w-full h-full object-cover"
            loading="lazy"
          />
          <span
            class="absolute bottom-2 left-2 rounded bg-black/75 text-white px-2 py-0.5 text-[11px]"
          >
            {{ img.representation_kind === 'REAL' ? 'Foto real' : 'Representativa' }}
          </span>
        } @else {
          <div class="w-full h-full flex items-center justify-center text-xs text-neutral-500">
            Sem fotografia
          </div>
        }
      </a>

      <div class="p-3 flex-1 flex flex-col justify-between gap-2">
        <div class="space-y-1">
          <div class="flex flex-wrap items-center gap-1.5">
            <span
              class="inline-block rounded px-2 py-0.5 text-[11px] font-medium"
              [class]="badge().cssClass"
            >
              {{ badge().label }}
            </span>
            @if (product().modality !== 'STANDARD') {
              <span class="inline-block rounded px-2 py-0.5 text-[11px] bg-neutral-100 text-neutral-700">
                {{ modalityText(product().modality) }}
              </span>
            }
          </div>

          <h3 class="text-base font-medium m-0 leading-snug">
            <a
              [routerLink]="['/produtos', product().slug]"
              class="text-inherit no-underline hover:underline"
            >
              {{ product().commercial_name }}
            </a>
          </h3>

          @if (botanicalSubtitle()) {
            <p class="text-xs text-neutral-600 m-0 italic">{{ botanicalSubtitle() }}</p>
          }
        </div>

        <div class="pt-2 border-t border-black/5 flex items-baseline justify-between gap-2">
          <div>
            @if (product().price_promo) {
              <span class="text-xs text-neutral-500 line-through mr-1.5">
                {{ formatPrice(product().price_regular) }}
              </span>
            }
            <span class="text-base font-semibold text-emerald-950">
              {{ formatPrice(product().effective_price) }}
            </span>
          </div>

          <a
            [routerLink]="['/produtos', product().slug]"
            class="text-xs font-medium text-emerald-800 underline"
          >
            Ver detalhes
          </a>
        </div>

        @if (showQuickAdd() && product().availability !== 'OUT_OF_STOCK') {
          <div class="pt-1 space-y-1">
            <button
              mat-stroked-button
              type="button"
              class="w-full"
              [disabled]="adding()"
              (click)="quickAdd()"
            >
              {{ adding() ? 'Adicionando...' : 'Adicionar ao carrinho' }}
            </button>
            @if (addedMessage()) {
              <p role="status" class="text-[11px] text-emerald-800 m-0">
                {{ addedMessage() }}
                <a routerLink="/carrinho" class="underline font-medium">Ver carrinho</a>
              </p>
            }
            @if (addError()) {
              <p role="alert" class="text-[11px] text-red-800 m-0">{{ addError() }}</p>
            }
          </div>
        }
      </div>
    </article>
  `,
})
export class ProductCard {
  private readonly cartService = inject(CartService);

  readonly product = input.required<PublicProductDto>();
  readonly originStandId = input<string | null>(null);
  readonly showQuickAdd = input(false);

  protected readonly adding = signal(false);
  protected readonly addedMessage = signal<string | null>(null);
  protected readonly addError = signal<string | null>(null);

  protected readonly formatPrice = formatBrl;
  protected readonly modalityText = modalityLabel;
  protected readonly repText = representationLabel;

  protected readonly primaryImage = computed(() => {
    const imgs = this.product().images;
    return imgs.find((i) => i.is_primary) ?? imgs[0] ?? null;
  });

  protected readonly badge = computed(() => availabilityBadge(this.product().availability));

  protected readonly botanicalSubtitle = computed(() => {
    const p = this.product();
    const parts = [p.genus_name, p.species_name, p.cultivar ? `'${p.cultivar}'` : null].filter(
      Boolean,
    );
    return parts.join(' ');
  });

  protected async quickAdd(): Promise<void> {
    this.adding.set(true);
    this.addedMessage.set(null);
    this.addError.set(null);
    try {
      await this.cartService.addItem({
        product_id: this.product().id,
        quantity: 1,
        origin_stand_id: this.originStandId(),
      });
      this.addedMessage.set('Adicionado!');
    } catch (err) {
      this.addError.set(extractProblemDetail(err));
    } finally {
      this.adding.set(false);
    }
  }
}
