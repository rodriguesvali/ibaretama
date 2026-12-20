import { Component, computed, input } from '@angular/core';
import { RouterLink } from '@angular/router';

import {
  availabilityBadge,
  formatBrl,
  modalityLabel,
  representationLabel,
} from '../../shared/format-brl';
import { PublicProductDto } from '../catalog/catalog.models';

@Component({
  selector: 'app-product-card',
  imports: [RouterLink],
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
      </div>
    </article>
  `,
})
export class ProductCard {
  readonly product = input.required<PublicProductDto>();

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
}
