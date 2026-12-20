import { Component } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatToolbarModule } from '@angular/material/toolbar';
import { RouterLink, RouterOutlet } from '@angular/router';

@Component({
  selector: 'app-admin-layout',
  imports: [RouterOutlet, RouterLink, MatToolbarModule, MatButtonModule],
  template: `
    <a
      href="#admin-main-content"
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded focus:bg-white focus:px-4 focus:py-2 focus:text-sm focus:font-medium focus:shadow"
    >
      Pular para o painel administrativo
    </a>

    <div class="min-h-screen flex flex-col">
      <header>
        <mat-toolbar class="flex flex-wrap items-center justify-between gap-2 px-4">
          <span class="text-lg font-medium">Ibaretama Admin</span>

          <nav aria-label="Navegação administrativa" class="flex items-center gap-2">
            <a mat-button routerLink="/admin">Painel</a>
            <a mat-stroked-button routerLink="/">Loja</a>
          </nav>
        </mat-toolbar>
      </header>

      <main id="admin-main-content" class="flex-1 w-full max-w-6xl mx-auto px-4 py-6">
        <router-outlet />
      </main>
    </div>
  `,
})
export class AdminLayout {}
