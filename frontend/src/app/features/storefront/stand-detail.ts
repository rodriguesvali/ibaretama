import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, RouterLink } from '@angular/router';

import { ProductCard } from './product-card';
import { extractProblemDetail, standStatusLabel } from '../../shared/format-brl';
import { PublicStandDetailDto } from '../stands/stands.models';
import { StandsService } from '../stands/stands.service';

@Component({
  selector: 'app-stand-detail',
  imports: [RouterLink, MatButtonModule, ProductCard],
  template: `
    <section class="space-y-6">
      <a routerLink="/" class="text-xs text-emerald-800 underline">← Ver todos os stands</a>

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-4">
          <div class="h-52 rounded-lg bg-neutral-200 animate-pulse"></div>
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
            @for (item of [1, 2, 3]; track item) {
              <div class="h-72 rounded-lg bg-neutral-200 animate-pulse"></div>
            }
          </div>
        </div>
      } @else if (notFound()) {
        <div
          role="status"
          class="rounded-lg border border-neutral-300 bg-white p-8 text-center space-y-3"
        >
          <h1 class="text-xl font-semibold m-0">Stand não encontrado</h1>
          <p class="text-sm text-neutral-600 m-0">
            Este link não corresponde a um stand público disponível.
          </p>
          <div class="flex flex-wrap justify-center gap-2">
            <a mat-flat-button routerLink="/">Ver stands ativos</a>
            <a mat-stroked-button routerLink="/catalogo">Ir para o catálogo</a>
          </div>
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadStand()">
            Tentar novamente
          </button>
        </div>
      } @else if (stand(); as s) {
        <header class="rounded-lg border border-black/10 bg-white overflow-hidden">
          @if (s.cover_url_1600 || s.cover_url_800; as cover) {
            <img
              [src]="cover"
              [alt]="'Capa do stand ' + s.title"
              class="w-full max-h-72 object-cover"
            />
          }

          <div class="p-4 sm:p-6 space-y-3">
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="text-2xl font-semibold m-0">{{ s.title }}</h1>
              @if (s.status !== 'PUBLISHED') {
                <span
                  data-testid="stand-inactive-badge"
                  class="rounded-full px-3 py-0.5 text-xs font-medium bg-amber-100 text-amber-950 border border-amber-300"
                >
                  {{ statusText(s.status) }}
                </span>
              }
            </div>

            <p class="text-sm text-neutral-700 m-0">{{ s.description }}</p>

            <div class="flex flex-wrap items-center gap-3 pt-1">
              @if (s.youtube_url; as yt) {
                <a
                  mat-stroked-button
                  [href]="yt"
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  Assistir ao vídeo no YouTube
                </a>
              }
              <span class="text-xs text-emerald-900 bg-emerald-50 border border-emerald-200 rounded px-2.5 py-1">
                Envio exclusivamente em raiz nua
              </span>
            </div>
          </div>
        </header>

        @if (!s.purchasing_enabled) {
          <div
            role="status"
            data-testid="stand-status-notice"
            class="rounded-lg border border-amber-300 bg-amber-50 p-4 space-y-3"
          >
            <p class="text-sm font-medium text-amber-950 m-0">
              {{
                s.status_notice ??
                  'As compras por este stand estão desabilitadas no momento.'
              }}
            </p>
            <div class="flex flex-wrap gap-2">
              <a mat-flat-button routerLink="/">Ver outros stands ativos</a>
              <a mat-stroked-button routerLink="/catalogo">Explorar catálogo geral</a>
            </div>
          </div>
        } @else if (s.items.length === 0) {
          <div
            role="status"
            class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-2"
          >
            <p class="text-sm font-medium m-0">Nenhum produto ativo neste stand no momento.</p>
          </div>
        } @else {
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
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

  protected readonly stand = signal<PublicStandDetailDto | null>(null);
  protected readonly loading = signal(true);
  protected readonly notFound = signal(false);
  protected readonly errorMessage = signal<string | null>(null);

  protected readonly statusText = standStatusLabel;

  async ngOnInit(): Promise<void> {
    await this.loadStand();
  }

  protected async loadStand(): Promise<void> {
    const slug = this.route.snapshot.paramMap.get('slug') ?? '';
    this.loading.set(true);
    this.notFound.set(false);
    this.errorMessage.set(null);
    try {
      this.stand.set(await this.standsService.getPublicStandBySlug(slug));
    } catch (err) {
      if (err instanceof HttpErrorResponse && err.status === 404) {
        this.notFound.set(true);
      } else {
        this.errorMessage.set(extractProblemDetail(err));
      }
    } finally {
      this.loading.set(false);
    }
  }
}
