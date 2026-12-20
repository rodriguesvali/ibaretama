import { Component } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatToolbarModule } from '@angular/material/toolbar';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

@Component({
  selector: 'app-storefront-layout',
  imports: [RouterOutlet, RouterLink, RouterLinkActive, MatToolbarModule, MatButtonModule],
  template: `
    <a
      href="#main-content"
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded focus:bg-white focus:px-4 focus:py-2 focus:text-sm focus:font-medium focus:shadow"
    >
      Pular para o conteúdo principal
    </a>

    <div class="min-h-screen flex flex-col">
      <header>
        <mat-toolbar class="flex flex-wrap items-center justify-between gap-2 px-4">
          <a routerLink="/" class="text-lg font-medium no-underline text-inherit">
            Ibaretama
          </a>

          <nav aria-label="Navegação principal" class="flex items-center gap-1">
            <a mat-button routerLink="/" routerLinkActive="font-semibold" [routerLinkActiveOptions]="{ exact: true }">
              Stands
            </a>
            <a mat-button routerLink="/catalogo" routerLinkActive="font-semibold">
              Catálogo
            </a>
            <a mat-button routerLink="/conta" routerLinkActive="font-semibold">
              Conta
            </a>
          </nav>
        </mat-toolbar>
      </header>

      <main id="main-content" class="flex-1 w-full max-w-5xl mx-auto px-4 py-6">
        <router-outlet />
      </main>

      <footer class="border-t border-black/10 px-4 py-4 text-center text-xs opacity-80">
        Ibaretama — Suculentas enviadas exclusivamente em raiz nua.
      </footer>
    </div>
  `,
})
export class StorefrontLayout {}
