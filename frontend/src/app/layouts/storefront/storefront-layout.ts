import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatToolbarModule } from '@angular/material/toolbar';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';
import { CartService } from '../../features/checkout/cart.service';
import { BrandMark } from '../../shared/brand-mark';

@Component({
  selector: 'app-storefront-layout',
  imports: [RouterOutlet, RouterLink, RouterLinkActive, MatToolbarModule, MatButtonModule, BrandMark],
  template: `
    <a
      href="#main-content"
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-lg focus:bg-[#FAF7F2] focus:text-[#1E2A22] focus:px-4 focus:py-2 focus:text-sm focus:font-semibold focus:shadow-lg focus:border focus:border-[#264332]"
    >
      Pular para o conteúdo principal
    </a>

    <div class="min-h-screen flex flex-col bg-[#FAF7F2] text-[#1E2A22]">
      <!-- Subtle botanical notice ribbon -->
      <div class="bg-[#264332] text-[#EDF3ED] text-xs px-4 py-1.5">
        <div class="max-w-5xl mx-auto flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
          <span class="inline-flex items-center gap-1.5">
            <span class="material-symbols-outlined text-[15px] text-[#B8CEB8]" aria-hidden="true">
              eco
            </span>
            <span>Suculentas cultivadas por Cida do Vale · Envio exclusivo em raiz nua</span>
          </span>
          <a
            href="https://www.youtube.com/channel/UCrftae1WvHfijyRCcltk5yA"
            target="_blank"
            rel="noopener noreferrer"
            class="inline-flex items-center gap-1 text-[#FAF7F2] font-medium no-underline hover:underline"
          >
            <span class="material-symbols-outlined text-[15px] text-[#E9B7AE]" aria-hidden="true">
              play_circle
            </span>
            <span>YouTube &#64;Cidadovale</span>
          </a>
        </div>
      </div>

      <header
        class="sticky top-0 z-30 bg-[#FAF7F2]/95 backdrop-blur-md border-b border-[#E2D9CB]"
      >
        <div class="max-w-5xl mx-auto">
          <mat-toolbar
            class="iba-storefront-toolbar !h-auto min-h-16 flex flex-wrap items-center justify-between gap-3 px-4 py-2.5"
          >
            <a
              routerLink="/"
              class="no-underline text-inherit rounded-lg focus-visible:outline-[#264332]"
              aria-label="Ibaretama — Página inicial"
            >
              <app-brand-mark size="md" />
            </a>

            <nav aria-label="Navegação principal" class="flex flex-wrap items-center gap-1">
              <a
                mat-button
                routerLink="/"
                routerLinkActive="!bg-[#EAF1EA] !text-[#1B3225] font-semibold"
                [routerLinkActiveOptions]="{ exact: true }"
                class="!rounded-full"
              >
                Stands
              </a>
              <a
                mat-button
                routerLink="/catalogo"
                routerLinkActive="!bg-[#EAF1EA] !text-[#1B3225] font-semibold"
                class="!rounded-full"
              >
                Catálogo
              </a>
              <a
                mat-button
                routerLink="/carrinho"
                routerLinkActive="!bg-[#EAF1EA] !text-[#1B3225] font-semibold"
                class="!rounded-full"
                [attr.aria-label]="
                  cart.totalUnits() > 0
                    ? 'Carrinho com ' + cart.totalUnits() + ' item(ns)'
                    : 'Carrinho de compras'
                "
                data-testid="header-cart-link"
              >
                <span class="inline-flex items-center gap-1">
                  <span class="material-symbols-outlined text-[18px]" aria-hidden="true">
                    shopping_bag
                  </span>
                  <span>Carrinho</span>
                  @if (cart.totalUnits() > 0) {
                    <span
                      data-testid="header-cart-badge"
                      class="ml-0.5 inline-flex items-center justify-center rounded-full bg-[#A5514A] text-white min-w-5 h-5 px-1.5 text-[11px] font-semibold leading-none"
                    >
                      {{ cart.totalUnits() }}
                    </span>
                  }
                </span>
              </a>
              @if (auth.isAuthenticated()) {
                <a
                  mat-button
                  routerLink="/meus-pedidos"
                  routerLinkActive="!bg-[#EAF1EA] !text-[#1B3225] font-semibold"
                  class="!rounded-full"
                >
                  Meus pedidos
                </a>
                @if (auth.isStaff()) {
                  <a
                    mat-stroked-button
                    routerLink="/admin"
                    class="!rounded-full !border-[#869E87]"
                  >
                    Admin
                  </a>
                }
                <button mat-button type="button" (click)="logout()" class="!rounded-full">
                  Sair
                </button>
              } @else {
                <a
                  mat-flat-button
                  routerLink="/entrar"
                  routerLinkActive="font-semibold"
                  class="!rounded-full"
                >
                  Entrar
                </a>
              }
            </nav>
          </mat-toolbar>
        </div>
      </header>

      @if (!network.isOnline()) {
        <div
          role="status"
          aria-live="polite"
          data-testid="offline-banner"
          class="bg-[#7A4F12] text-[#FAF7F2] text-xs text-center px-4 py-2 font-medium"
        >
          Sem conexão com a internet. Ações que alteram carrinho, pedidos ou pagamentos não podem
          ser confirmadas até a reconexão (UX-06).
        </div>
      }

      <main id="main-content" class="flex-1 w-full max-w-5xl mx-auto px-4 py-6 sm:py-8">
        <router-outlet />
      </main>

      <footer class="mt-12 bg-[#1F392A] text-[#DCE6DC] border-t border-[#32523F]">
        <div class="max-w-5xl mx-auto px-4 py-10 grid grid-cols-1 md:grid-cols-3 gap-8">
          <div class="space-y-3">
            <app-brand-mark variant="inverted" size="md" />
            <p class="text-xs text-[#C7D7C7] m-0 leading-relaxed max-w-xs">
              Ibaretama — Suculentas cultivadas com cuidado no Jardim das Suculentas com Cida do
              Vale e enviadas exclusivamente em raiz nua.
            </p>
          </div>

          <div class="space-y-2.5">
            <h2 class="iba-eyebrow text-[#A8C1A9] m-0">Explorar</h2>
            <ul class="list-none p-0 m-0 space-y-1.5 text-sm">
              <li>
                <a routerLink="/" class="text-[#FAF7F2] no-underline hover:underline">
                  Stands em destaque
                </a>
              </li>
              <li>
                <a routerLink="/catalogo" class="text-[#FAF7F2] no-underline hover:underline">
                  Catálogo botânico
                </a>
              </li>
              <li>
                <a
                  href="https://www.youtube.com/channel/UCrftae1WvHfijyRCcltk5yA"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="inline-flex items-center gap-1.5 text-[#FAF7F2] no-underline hover:underline"
                >
                  <span>Canal Jardim das Suculentas</span>
                  <span class="material-symbols-outlined text-[15px]" aria-hidden="true">
                    open_in_new
                  </span>
                </a>
              </li>
            </ul>
          </div>

          <div class="space-y-2.5">
            <h2 class="iba-eyebrow text-[#A8C1A9] m-0">Informações e suporte</h2>
            <nav aria-label="Links institucionais" class="flex flex-col gap-1.5 text-sm">
              <a
                routerLink="/politica-devolucao"
                class="text-[#FAF7F2] no-underline hover:underline"
              >
                Envio e devoluções
              </a>
              <a routerLink="/privacidade" class="text-[#FAF7F2] no-underline hover:underline">
                Privacidade (LGPD)
              </a>
              <a routerLink="/ajuda-acesso" class="text-[#FAF7F2] no-underline hover:underline">
                Ajuda de acesso
              </a>
            </nav>
          </div>
        </div>

        <div class="border-t border-white/10 px-4 py-4 text-center text-xs text-[#A8C1A9]">
          © Ibaretama · Jardim das Suculentas com Cida do Vale · Envio exclusivo em raiz nua
        </div>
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
