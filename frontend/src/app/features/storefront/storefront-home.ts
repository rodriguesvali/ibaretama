import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import { extractProblemDetail } from '../../shared/format-brl';
import { PublicStandSummaryDto } from '../stands/stands.models';
import { StandsService } from '../stands/stands.service';

@Component({
  selector: 'app-storefront-home',
  imports: [RouterLink, MatButtonModule],
  template: `
    <section class="space-y-8">
      <!-- Signature Sage Botanical Hero inspired directly by @Cidadovale YouTube banner -->
      <div class="iba-hero-sage relative overflow-hidden rounded-3xl px-6 py-9 sm:px-10 sm:py-12">
        <!-- Decorative translucent rosette watermark -->
        <svg
          aria-hidden="true"
          viewBox="0 0 220 220"
          fill="none"
          class="pointer-events-none select-none absolute -right-10 -bottom-12 w-56 h-56 sm:w-72 sm:h-72 opacity-15"
        >
          <g transform="translate(110 110)">
            <path d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z" fill="#FAF7F2" />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(45)"
            />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(90)"
            />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(135)"
            />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(180)"
            />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(225)"
            />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(270)"
            />
            <path
              d="M0 -96 C26 -68 28 -25 0 0 C-28 -25 -26 -68 0 -96 Z"
              fill="#FAF7F2"
              transform="rotate(315)"
            />
            <circle r="18" fill="#FAF7F2" />
          </g>
        </svg>

        <div class="relative z-10 max-w-2xl space-y-4">
          <p class="iba-eyebrow text-[#EAF2EA] m-0">
            Jardim das Suculentas · Cida do Vale
          </p>
          <h1 class="font-display text-4xl sm:text-5xl font-semibold leading-[1.08] m-0 text-[#FAF7F2]">
            Ibaretama — Suculentas cultivadas com cuidado, direto do nosso jardim
          </h1>
          <p class="text-sm sm:text-base text-[#F2F6F2] m-0 leading-relaxed max-w-xl">
            Gibifloras, suculentas compactas, exemplares únicos e kits selecionados com carinho.
            Todas as plantas são preparadas e enviadas exclusivamente em
            <strong class="text-white font-semibold">raiz nua</strong> (sem vaso e sem substrato).
          </p>
          <div class="flex flex-wrap items-center gap-3 pt-2">
            <a mat-flat-button routerLink="/catalogo" class="!rounded-full !px-6 !font-semibold">
              Explorar catálogo completo
            </a>
            <a
              mat-stroked-button
              href="https://www.youtube.com/channel/UCrftae1WvHfijyRCcltk5yA"
              target="_blank"
              rel="noopener noreferrer"
              class="!rounded-full !px-5"
            >
              <span class="inline-flex items-center gap-1.5">
                <span class="material-symbols-outlined text-[18px]" aria-hidden="true">
                  play_circle
                </span>
                <span>Ver vídeos no YouTube</span>
              </span>
            </a>
          </div>
        </div>
      </div>

      <!-- Botanical Craft & Trust Strip -->
      <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
        <div class="rounded-2xl bg-[#F4EFE6] border border-[#E2D9CB] px-4 py-3.5 flex items-start gap-3">
          <span
            class="shrink-0 w-9 h-9 rounded-full bg-[#264332]/10 text-[#264332] flex items-center justify-center"
            aria-hidden="true"
          >
            <span class="material-symbols-outlined text-[20px]">eco</span>
          </span>
          <div class="space-y-0.5">
            <p class="text-sm font-semibold text-[#1E2A22] m-0">Envio em raiz nua</p>
            <p class="text-xs text-[#526256] m-0">
              Embaladas com proteção individual para viajar com saúde e segurança.
            </p>
          </div>
        </div>

        <div class="rounded-2xl bg-[#F4EFE6] border border-[#E2D9CB] px-4 py-3.5 flex items-start gap-3">
          <span
            class="shrink-0 w-9 h-9 rounded-full bg-[#A5514A]/12 text-[#843832] flex items-center justify-center"
            aria-hidden="true"
          >
            <span class="material-symbols-outlined text-[20px]">photo_camera</span>
          </span>
          <div class="space-y-0.5">
            <p class="text-sm font-semibold text-[#1E2A22] m-0">Exemplares únicos com foto real</p>
            <p class="text-xs text-[#526256] m-0">
              Transparência em cada planta: saiba exatamente o exemplar que vai receber.
            </p>
          </div>
        </div>

        <div class="rounded-2xl bg-[#F4EFE6] border border-[#E2D9CB] px-4 py-3.5 flex items-start gap-3">
          <span
            class="shrink-0 w-9 h-9 rounded-full bg-[#B78332]/15 text-[#7A4F12] flex items-center justify-center"
            aria-hidden="true"
          >
            <span class="material-symbols-outlined text-[20px]">local_florist</span>
          </span>
          <div class="space-y-0.5">
            <p class="text-sm font-semibold text-[#1E2A22] m-0">Kits &amp; Gibifloras ao sol</p>
            <p class="text-xs text-[#526256] m-0">
              Seleções temáticas inspiradas nos vídeos semanais do canal &#64;Cidadovale.
            </p>
          </div>
        </div>
      </div>

      <!-- Stands em Destaque -->
      <div class="space-y-4">
        <div class="flex flex-wrap items-end justify-between gap-2">
          <div>
            <p class="iba-eyebrow text-[#5B7260] m-0">Vitrines da semana</p>
            <h2 class="font-display text-3xl font-semibold text-[#1E2A22] m-0 mt-0.5">
              Stands em destaque
            </h2>
          </div>
          <a
            routerLink="/catalogo"
            class="text-sm font-medium text-[#264332] no-underline hover:underline inline-flex items-center gap-1"
          >
            <span>Ver todas as suculentas</span>
            <span class="material-symbols-outlined text-[18px]" aria-hidden="true">
              arrow_forward
            </span>
          </a>
        </div>

        @if (loading()) {
          <div
            role="status"
            aria-busy="true"
            aria-label="Carregando stands publicados"
            class="grid grid-cols-1 md:grid-cols-2 gap-5"
          >
            @for (item of [1, 2]; track item) {
              <div class="h-72 rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
            }
          </div>
        } @else if (errorMessage()) {
          <div
            role="alert"
            class="rounded-2xl border border-[#DFB6B2] bg-[#FAF0EE] p-5 text-sm text-[#7A2B24] space-y-3"
          >
            <p class="m-0">{{ errorMessage() }}</p>
            <button mat-stroked-button type="button" (click)="loadStands()">
              Tentar novamente
            </button>
          </div>
        } @else if (stands().length === 0) {
          <div
            role="status"
            class="rounded-2xl border border-[#DDD3C3] bg-white px-6 py-12 text-center space-y-3 shadow-xs"
          >
            <div
              class="mx-auto w-14 h-14 rounded-full bg-[#EAF1EA] text-[#264332] flex items-center justify-center"
              aria-hidden="true"
            >
              <span class="material-symbols-outlined text-[28px]">potted_plant</span>
            </div>
            <h3 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
              Nenhum stand publicado no momento
            </h3>
            <p class="text-sm text-[#526256] m-0 max-w-md mx-auto">
              Estamos preparando a próxima vitrine especial do jardim. Enquanto isso, você pode
              explorar todas as suculentas disponíveis no catálogo geral.
            </p>
            <div class="pt-2">
              <a mat-flat-button routerLink="/catalogo" class="!rounded-full !px-6">
                Ver catálogo
              </a>
            </div>
          </div>
        } @else {
          <ul role="list" class="list-none p-0 m-0 grid grid-cols-1 md:grid-cols-2 gap-5">
            @for (stand of stands(); track stand.id) {
              <li class="iba-card iba-card-interactive group overflow-hidden flex flex-col">
                <a
                  [routerLink]="['/stands', stand.slug]"
                  class="block relative aspect-[16/9] bg-[#EFE9DF] overflow-hidden"
                >
                  @if (stand.cover_url_800; as cover) {
                    <img
                      [src]="cover"
                      [alt]="'Capa do stand ' + stand.title"
                      class="w-full h-full object-cover transition-transform duration-500 group-hover:scale-105"
                      loading="lazy"
                    />
                  } @else {
                    <div
                      class="w-full h-full flex flex-col items-center justify-center gap-1.5 text-[#5B7260] bg-gradient-to-br from-[#EAF1EA] to-[#F2ECE1]"
                    >
                      <span class="material-symbols-outlined text-[32px]" aria-hidden="true">
                        local_florist
                      </span>
                      <span class="iba-eyebrow">Stand Ibaretama</span>
                    </div>
                  }
                  <span
                    class="absolute top-3 right-3 rounded-full bg-[#1E2A22]/80 backdrop-blur-xs text-[#FAF7F2] px-3 py-1 text-xs font-medium"
                  >
                    {{ stand.active_product_count }} exemplar(es)
                  </span>
                </a>

                <div class="p-5 flex-1 flex flex-col justify-between gap-4">
                  <div class="space-y-2">
                    <h3 class="font-display text-2xl font-semibold m-0 text-[#1E2A22]">
                      <a
                        [routerLink]="['/stands', stand.slug]"
                        class="text-inherit no-underline hover:text-[#264332] hover:underline"
                      >
                        {{ stand.title }}
                      </a>
                    </h3>
                    <p class="text-sm text-[#526256] m-0 line-clamp-3 leading-relaxed">
                      {{ stand.description }}
                    </p>
                  </div>

                  <div class="flex flex-wrap items-center gap-2 pt-3 border-t border-[#EFE8DC]">
                    <a
                      mat-flat-button
                      [routerLink]="['/stands', stand.slug]"
                      class="!rounded-full"
                    >
                      Abrir stand
                    </a>
                    @if (stand.youtube_url; as yt) {
                      <a
                        mat-stroked-button
                        [href]="yt"
                        target="_blank"
                        rel="noopener noreferrer"
                        class="!rounded-full"
                      >
                        <span class="inline-flex items-center gap-1">
                          <span class="material-symbols-outlined text-[17px]" aria-hidden="true">
                            play_circle
                          </span>
                          <span>Assistir vídeo</span>
                        </span>
                      </a>
                    }
                  </div>
                </div>
              </li>
            }
          </ul>
        }
      </div>
    </section>
  `,
})
export class StorefrontHome implements OnInit {
  private readonly standsService = inject(StandsService);

  protected readonly stands = signal<PublicStandSummaryDto[]>([]);
  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);

  async ngOnInit(): Promise<void> {
    await this.loadStands();
  }

  protected async loadStands(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      this.stands.set(await this.standsService.listPublicStands());
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
