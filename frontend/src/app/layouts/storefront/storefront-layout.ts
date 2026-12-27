import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatToolbarModule } from '@angular/material/toolbar';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';
import { CartService } from '../../features/checkout/cart.service';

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

          <nav aria-label="Navegação principal" class="flex flex-wrap items-center gap-1">
            <a
              mat-button
              routerLink="/"
              routerLinkActive="font-semibold"
              [routerLinkActiveOptions]="{ exact: true }"
            >
              Stands
            </a>
            <a mat-button routerLink="/catalogo" routerLinkActive="font-semibold">
              Catálogo
            </a>
            <a
              mat-button
              routerLink="/carrinho"
              routerLinkActive="font-semibold"
              [attr.aria-label]="
                cart.totalUnits() > 0
                  ? 'Carrinho com ' + cart.totalUnits() + ' item(ns)'
                  : 'Carrinho de compras'
              "
              data-testid="header-cart-link"
            >
              Carrinho
              @if (cart.totalUnits() > 0) {
                <span
                  data-testid="header-cart-badge"
                  class="ml-1 inline-flex items-center justify-center rounded-full bg-emerald-800 text-white px-2 py-0.5 text-xs font-semibold leading-none"
                >
                  {{ cart.totalUnits() }}
                </span>
              }
            </a>
            @if (auth.isAuthenticated()) {
              <a mat-button routerLink="/meus-pedidos" routerLinkActive="font-semibold">
                Meus pedidos
              </a>
              @if (auth.isStaff()) {
                <a mat-button routerLink="/admin">Admin</a>
              }
              <button mat-button type="button" (click)="logout()">Sair</button>
            } @else {
              <a mat-button routerLink="/entrar" routerLinkActive="font-semibold">
                Entrar
              </a>
            }
          </nav>
        </mat-toolbar>
      </header>

      @if (!network.isOnline()) {
        <div
          role="status"
          aria-live="polite"
          data-testid="offline-banner"
          class="bg-amber-900 text-white text-xs text-center px-4 py-2"
        >
          Sem conexão com a internet. Ações que alteram carrinho, pedidos ou pagamentos não podem
          ser confirmadas até a reconexão (UX-06).
        </div>
      }

      <main id="main-content" class="flex-1 w-full max-w-5xl mx-auto px-4 py-6">
        <router-outlet />
      </main>

      <footer class="border-t border-black/10 px-4 py-5 text-center text-xs text-neutral-700 space-y-2">
        <p class="m-0">Ibaretama — Suculentas enviadas exclusivamente em raiz nua.</p>
        <nav aria-label="Links institucionais" class="flex flex-wrap justify-center gap-x-4 gap-y-1">
          <a routerLink="/politica-devolucao" class="underline hover:text-emerald-900">
            Envio e devoluções
          </a>
          <a routerLink="/privacidade" class="underline hover:text-emerald-900">
            Privacidade (LGPD)
          </a>
          <a routerLink="/ajuda-acesso" class="underline hover:text-emerald-900">
            Ajuda de acesso
          </a>
        </nav>
      </footer>
    </div>
  `,
})
export class StorefrontLayout {
  protected readonly auth = inject(AuthService);
  protected readonly cart = inject(CartService);
  protected readonly network = inject(NetworkStatusService);
  private readonly router = inject(Router);

  protected async logout(): Promise<void> {
    await this.auth.logout();
    this.cart.resetLocalState();
    await this.router.navigateByUrl('/');
  }
}
