import { HttpErrorResponse } from '@angular/common/http';
import { Component, DestroyRef, OnInit, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { distinctUntilChanged, map } from 'rxjs';

import { ProductCard } from './product-card';
import { extractProblemDetail, standStatusLabel } from '../../shared/format-brl';
import { PublicStandDetailDto } from '../stands/stands.models';
import { StandsService } from '../stands/stands.service';

@Component({
  selector: 'app-stand-detail',
  imports: [RouterLink, MatButtonModule, ProductCard],
  template: `
    <section class="space-y-6">
      <a
        routerLink="/" fragment="stands"
        class="inline-flex items-center gap-1 text-xs font-semibold text-[#264332] no-underline hover:underline"
      >
        ← Ver todos os stands
      </a>

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-4">
          <div class="h-56 rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-5">
            @for (item of [1, 2, 3]; track item) {
              <div class="h-80 rounded-2xl bg-[#EAE2D6] animate-pulse"></div>
            }
          </div>
        </div>
      } @else if (notFound()) {
        <div
          role="status"
          class="iba-card p-10 text-center space-y-3"
        >
          <h1 class="font-display text-3xl font-semibold m-0">Stand não encontrado</h1>
          <p class="text-sm text-[#526256] m-0">
            Este link não corresponde a um stand público disponível.
          </p>
          <div class="flex flex-wrap justify-center gap-2 pt-1">
            <a mat-flat-button routerLink="/" fragment="stands" class="!rounded-full">Ver stands ativos</a>
            <a mat-stroked-button routerLink="/catalogo" class="!rounded-full">Ir para o catálogo</a>
          </div>
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-2xl border border-[#DFB6B2] bg-[#FAF0EE] p-5 text-sm text-[#7A2B24] space-y-3"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadStand()">
            Tentar novamente
          </button>
        </div>
      } @else if (stand(); as s) {
        <header class="iba-card overflow-hidden">
          @if (s.cover_url_800 || s.cover_url_1600; as cover) {
            <img
              [src]="cover"
              [attr.srcset]="
                s.cover_url_300 && s.cover_url_800 && s.cover_url_1600
                  ? s.cover_url_300 + ' 300w, ' + s.cover_url_800 + ' 800w, ' + s.cover_url_1600 + ' 1600w'
                  : null
              "
              sizes="(max-width: 768px) 100vw, 1200px"
              [alt]="'Capa do stand ' + s.title"
              width="1200"
              height="675"
              fetchpriority="high"
              decoding="async"
              class="w-full aspect-[16/9] max-h-80 object-cover"
            />
          }

          <div class="p-5 sm:p-7 space-y-3">
            <div class="flex flex-wrap items-center gap-2.5">
              <h1 class="font-display text-3xl sm:text-4xl font-semibold text-[#1E2A22] m-0">
                {{ s.title }}
              </h1>
              @if (s.status !== 'PUBLISHED') {
                <span
                  data-testid="stand-inactive-badge"
                  class="rounded-full px-3 py-0.5 text-xs font-semibold bg-[#FCF5E8] text-[#7A4F12] border border-[#E7CFA3]"
                >
                  {{ statusText(s.status) }}
                </span>
              }
            </div>

            <p class="text-sm text-[#526256] m-0 leading-relaxed">{{ s.description }}</p>

            <div class="flex flex-wrap items-center gap-3 pt-1">
              @if (s.youtube_url; as yt) {
                <a
                  mat-stroked-button
                  [href]="yt"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="!rounded-full"
                >
                  Assistir ao vídeo no YouTube
                </a>
              }
              <span
                class="inline-flex items-center gap-1.5 text-xs font-medium text-[#22412E] bg-[#EAF1EA] border border-[#C2D6C3] rounded-full px-3 py-1"
              >
                <span class="material-symbols-outlined text-[15px]" aria-hidden="true">eco</span>
                <span>Envio exclusivamente em raiz nua</span>
              </span>
            </div>
          </div>
        </header>

        @if (!s.purchasing_enabled) {
          <div
            role="status"
            data-testid="stand-status-notice"
            class="rounded-2xl border border-[#E7CFA3] bg-[#FCF5E8] p-5 space-y-3"
          >
            <p class="text-sm font-semibold text-[#7A4F12] m-0">
              {{
                s.status_notice ??
                  'As compras por este stand estão desabilitadas no momento.'
              }}
            </p>
            <div class="flex flex-wrap gap-2">
              <a mat-flat-button routerLink="/" fragment="stands" class="!rounded-full">Ver outros stands ativos</a>
              <a mat-stroked-button routerLink="/catalogo" class="!rounded-full">
                Explorar catálogo geral
              </a>
            </div>
          </div>
        } @else if (s.items.length === 0) {
          <div role="status" class="iba-card p-10 text-center space-y-2">
            <p class="text-sm font-medium text-[#526256] m-0">
              Nenhum produto ativo neste stand no momento.
            </p>
          </div>
        } @else {
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-5">
            @for (product of s.items; track product.id) {
              <app-product-card
                [product]="product"
                [originStandId]="s.id"
                [showQuickAdd]="s.purchasing_enabled"
              />
            }
          </div>
        }
      }
    </section>
  `,
})
export class StandDetail implements OnInit {
  private readonly standsService = inject(StandsService);
  private readonly route = inject(ActivatedRoute);
  private readonly destroyRef = inject(DestroyRef);

  protected readonly stand = signal<PublicStandDetailDto | null>(null);
  protected readonly loading = signal(true);
  protected readonly notFound = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  private currentSlug = '';

  protected readonly statusText = standStatusLabel;

  ngOnInit(): void {
    this.route.paramMap
      .pipe(
        map((params) => params.get('slug') ?? ''),
        distinctUntilChanged(),
        takeUntilDestroyed(this.destroyRef),
      )
      .subscribe((slug) => {
        this.currentSlug = slug;
        void this.loadStand(slug);
      });
  }

  protected async loadStand(slug = this.currentSlug): Promise<void> {
    this.loading.set(true);
    this.notFound.set(false);
    this.errorMessage.set(null);
    try {
      const loaded = await this.standsService.getPublicStandBySlug(slug);
      if (slug === this.currentSlug) {
        this.stand.set(loaded);
      }
    } catch (err) {
      if (slug !== this.currentSlug) return;
      if (err instanceof HttpErrorResponse && err.status === 404) {
        this.notFound.set(true);
      } else {
        this.errorMessage.set(extractProblemDetail(err));
      }
    } finally {
      if (slug === this.currentSlug) {
        this.loading.set(false);
      }
    }
  }
}
