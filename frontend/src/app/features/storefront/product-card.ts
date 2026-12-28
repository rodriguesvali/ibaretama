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
    <article class="iba-card iba-card-interactive group overflow-hidden flex flex-col h-full">
      <a
        [routerLink]="['/produtos', product().slug]"
        class="block relative aspect-square bg-[#EFE9DF] overflow-hidden focus:outline-none focus:ring-2 focus:ring-inset focus:ring-[#264332]"
      >
        @if (primaryImage(); as img) {
          <img
            [src]="img.url_800"
            [attr.srcset]="img.url_300 + ' 300w, ' + img.url_800 + ' 800w'"
            sizes="(max-width: 639px) calc(100vw - 2.5rem), (max-width: 1023px) 45vw, 360px"
            [alt]="img.alt_text || product().commercial_name"
            class="w-full h-full object-cover transition-transform duration-500 group-hover:scale-105"
            loading="lazy"
            decoding="async"
          />
          <span
            class="absolute bottom-2.5 left-2.5 rounded-full bg-[#1E2A22]/80 backdrop-blur-xs text-[#FAF7F2] px-2.5 py-0.5 text-[11px] font-medium"
          >
            {{ img.representation_kind === 'REAL' ? 'Foto real' : 'Representativa' }}
          </span>
        } @else {
          <div
            class="w-full h-full flex flex-col items-center justify-center gap-1 text-xs text-[#6B7A6F]"
          >
            <span class="material-symbols-outlined text-[28px]" aria-hidden="true">
              potted_plant
            </span>
            <span>Sem fotografia</span>
          </div>
        }
      </a>

      <div class="p-5 flex-1 flex flex-col justify-between gap-4">
        <div class="space-y-1.5">
          <div class="flex flex-wrap items-center gap-1.5">
            <span
              class="inline-block rounded-full px-2.5 py-0.5 text-[11px] font-semibold"
              [class]="badge().cssClass"
            >
              {{ badge().label }}
            </span>
            @if (product().modality !== 'STANDARD' && product().availability !== 'UNIQUE_AVAILABLE') {
              <span
                class="inline-block rounded-full px-2.5 py-0.5 text-[11px] font-medium bg-[#F2ECE1] text-[#3B4B40]"
              >
                {{ modalityText(product().modality) }}
              </span>
            }
          </div>

          <h3 class="font-display text-2xl font-semibold m-0 pt-2 leading-snug text-[#1E2A22]">
            <a
              [routerLink]="['/produtos', product().slug]"
              class="text-inherit no-underline hover:text-[#264332] hover:underline"
            >
              {{ product().commercial_name }}
            </a>
          </h3>

          @if (botanicalSubtitle()) {
            <p class="text-xs text-[#5B7260] m-0 italic">{{ botanicalSubtitle() }}</p>
          }
        </div>

        <div class="pt-3 border-t border-[#EFE8DC] flex items-baseline justify-between gap-2">
          <div>
            @if (product().price_promo) {
              <span class="text-xs text-[#6A6055] line-through mr-1.5">
                {{ formatPrice(product().price_regular) }}
              </span>
            }
            <span class="text-lg font-bold text-[#264332]">
              {{ formatPrice(product().effective_price) }}
            </span>
          </div>

          <a
            [routerLink]="['/produtos', product().slug]"
            class="text-xs font-semibold text-[#264332] no-underline hover:underline"
          >
            Ver detalhes →
          </a>
        </div>

        @if (showQuickAdd() && product().availability !== 'OUT_OF_STOCK') {
          <div class="pt-1 space-y-1">
            <button
              mat-stroked-button
              type="button"
              class="w-full !rounded-full"
              [disabled]="adding()"
              (click)="quickAdd()"
            >
              {{ adding() ? 'Adicionando...' : 'Adicionar ao carrinho' }}
            </button>
            @if (addedMessage()) {
              <p role="status" class="text-[11px] text-[#264332] m-0">
                {{ addedMessage() }}
                <a routerLink="/carrinho" class="underline font-semibold">Ver carrinho</a>
              </p>
            }
            @if (addError()) {
              <p role="alert" class="text-[11px] text-[#843832] m-0">{{ addError() }}</p>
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
