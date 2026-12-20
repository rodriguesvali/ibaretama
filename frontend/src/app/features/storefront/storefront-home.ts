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
    <section class="space-y-6">
      <div class="rounded-lg border border-emerald-900/15 bg-emerald-50/50 p-4 sm:p-6 space-y-2">
        <h1 class="text-2xl sm:text-3xl font-semibold m-0 text-emerald-950">
          Ibaretama — Stands em destaque
        </h1>
        <p class="text-sm text-neutral-700 m-0 max-w-2xl">
          Seleções especiais de suculentas cultivadas com cuidado e enviadas exclusivamente em
          <strong>raiz nua</strong> (sem vaso e sem substrato).
        </p>
        <div class="pt-1">
          <a mat-stroked-button routerLink="/catalogo">Explorar catálogo completo</a>
        </div>
      </div>

      @if (loading()) {
        <div
          role="status"
          aria-busy="true"
          aria-label="Carregando stands publicados"
          class="grid grid-cols-1 md:grid-cols-2 gap-4"
        >
          @for (item of [1, 2]; track item) {
            <div class="h-64 rounded-lg bg-neutral-200 animate-pulse"></div>
          }
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadStands()">
            Tentar novamente
          </button>
        </div>
      } @else if (stands().length === 0) {
        <div
          role="status"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-3"
        >
          <h2 class="text-base font-medium m-0">Nenhum stand publicado no momento</h2>
          <p class="text-sm text-neutral-600 m-0">
            Enquanto preparamos a próxima seleção, você pode navegar pelas suculentas disponíveis
            no catálogo geral.
          </p>
          <a mat-flat-button routerLink="/catalogo">Ver catálogo</a>
        </div>
      } @else {
        <ul role="list" class="list-none p-0 m-0 grid grid-cols-1 md:grid-cols-2 gap-4">
          @for (stand of stands(); track stand.id) {
            <li
              class="rounded-lg border border-black/10 bg-white overflow-hidden flex flex-col"
            >
              <a
                [routerLink]="['/stands', stand.slug]"
                class="block aspect-[16/9] bg-neutral-100 overflow-hidden"
              >
                @if (stand.cover_url_800; as cover) {
                  <img
                    [src]="cover"
                    [alt]="'Capa do stand ' + stand.title"
                    class="w-full h-full object-cover"
                    loading="lazy"
                  />
                } @else {
                  <div
                    class="w-full h-full flex items-center justify-center text-xs text-neutral-500"
                  >
                    Stand Ibaretama
                  </div>
                }
              </a>

              <div class="p-4 flex-1 flex flex-col justify-between gap-3">
                <div class="space-y-1.5">
                  <h2 class="text-lg font-semibold m-0">
                    <a
                      [routerLink]="['/stands', stand.slug]"
                      class="text-inherit no-underline hover:underline"
                    >
                      {{ stand.title }}
                    </a>
                  </h2>
                  <p class="text-sm text-neutral-700 m-0 line-clamp-3">{{ stand.description }}</p>
                  <p class="text-xs text-neutral-600 m-0">
                    {{ stand.active_product_count }} exemplar(es) nesta seleção
                  </p>
                </div>

                <div class="flex flex-wrap items-center gap-2 pt-2 border-t border-black/5">
                  <a mat-flat-button [routerLink]="['/stands', stand.slug]">Abrir stand</a>
                  @if (stand.youtube_url; as yt) {
                    <a
                      mat-button
                      [href]="yt"
                      target="_blank"
                      rel="noopener noreferrer"
                    >
                      Assistir vídeo
                    </a>
                  }
                </div>
              </div>
            </li>
          }
        </ul>
      }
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
