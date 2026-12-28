import { Component, OnInit, inject, signal } from '@angular/core';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';
import { CartService } from '../../features/checkout/cart.service';
import { BrandMark } from '../../shared/brand-mark';

@Component({
  selector: 'app-storefront-layout',
  imports: [RouterOutlet, RouterLink, RouterLinkActive, BrandMark],
  styleUrl: './storefront-layout.scss',
  template: `
    <a
      href="#main-content"
      (click)="
        $event.preventDefault(); menuOpen.set(false); content.focus(); content.scrollIntoView()
      "
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-lg focus:bg-[#FAF7F2] focus:text-[#1E2A22] focus:px-4 focus:py-2 focus:text-sm focus:font-semibold focus:shadow-lg focus:border focus:border-[#264332]"
    >
      Pular para o conteúdo principal
    </a>

    <div class="min-h-screen flex flex-col">
      <header class="shop-header" (keydown.escape)="menuOpen.set(false); toggle.focus()">
        <div class="iba-width bar">
          <button
            #toggle
            type="button"
            class="toggle"
            aria-controls="store-nav"
            [attr.aria-expanded]="menuOpen()"
            aria-label="Menu principal"
            (click)="menuOpen.set(!menuOpen())"
          >
            <span class="material-symbols-outlined" aria-hidden="true">{{
              menuOpen() ? 'close' : 'menu'
            }}</span>
          </button>
          <a routerLink="/" aria-label="Ibaretama — Página inicial" (click)="menuOpen.set(false)">
            <app-brand-mark />
          </a>
          <nav
            id="store-nav"
            aria-label="Navegação principal"
            [class.open]="menuOpen()"
            (click)="menuOpen.set(false)"
          >
            <a
              routerLink="/"
              routerLinkActive="current"
              ariaCurrentWhenActive="page"
              [routerLinkActiveOptions]="{
                paths: 'exact',
                queryParams: 'ignored',
                matrixParams: 'ignored',
                fragment: 'exact',
              }"
              >Início</a
            >
            <a routerLink="/catalogo" routerLinkActive="current" ariaCurrentWhenActive="page"
              >Catálogo</a
            >
            <a
              routerLink="/"
              fragment="stands"
              routerLinkActive="current"
              [routerLinkActiveOptions]="{
                paths: 'exact',
                queryParams: 'ignored',
                matrixParams: 'ignored',
                fragment: 'exact',
              }"
              >Stands</a
            >
            <a
              routerLink="/politica-devolucao"
              routerLinkActive="current"
              ariaCurrentWhenActive="page"
              >Envio e devoluções</a
            >
            @if (auth.isStaff()) {
              <a routerLink="/admin">Admin</a>
            }
            @if (auth.isAuthenticated()) {
              <button type="button" (click)="logout()">Sair</button>
            }
          </nav>
          <div class="actions" (click)="menuOpen.set(false)">
            <a
              routerLink="/catalogo"
              fragment="busca"
              aria-label="Buscar suculentas"
              title="Buscar suculentas"
            >
              <span aria-hidden="true" class="material-symbols-outlined">search</span>
            </a>
            <a
              [routerLink]="auth.isAuthenticated() ? '/meus-pedidos' : '/entrar'"
              [attr.aria-label]="auth.isAuthenticated() ? 'Meus pedidos' : 'Entrar'"
            >
              <span aria-hidden="true" class="material-symbols-outlined">person</span>
              <span class="account">{{ auth.isAuthenticated() ? 'Meus pedidos' : 'Entrar' }}</span>
            </a>
            <a
              routerLink="/carrinho"
              class="bag"
              data-testid="header-cart-link"
              [attr.aria-label]="
                cart.totalUnits()
                  ? 'Carrinho com ' + cart.totalUnits() + (cart.totalUnits() === 1 ? ' item' : ' itens')
                  : 'Carrinho de compras'
              "
            >
              <span aria-hidden="true" class="material-symbols-outlined">shopping_bag</span>
              @if (cart.totalUnits()) {
                <span class="count" data-testid="header-cart-badge">{{ cart.totalUnits() }}</span>
              }
            </a>
          </div>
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
          ser confirmadas até a reconexão.
        </div>
      }

      <main #content id="main-content" tabindex="-1" class="flex-1">
        <router-outlet />
      </main>

      <footer class="mt-12 bg-[#1F392A] text-[#DCE6DC] border-t border-[#32523F]">
        <div class="iba-width py-10 grid grid-cols-1 md:grid-cols-3 gap-8">
          <div class="space-y-3">
            <app-brand-mark variant="inverted" size="md" />
            <p class="text-xs text-[#C7D7C7] m-0 leading-relaxed max-w-xs">
              Ibaretama — Suculentas cultivadas com cuidado no Jardim das Suculentas com Cida do
              Vale.
            </p>
          </div>

          <div class="space-y-2.5">
            <h2 class="iba-eyebrow text-[#A8C1A9] m-0">Explorar</h2>
            <ul class="list-none p-0 m-0 space-y-1.5 text-sm">
              <li>
                <a
                  routerLink="/"
                  fragment="stands"
                  class="text-[#FAF7F2] no-underline hover:underline"
                >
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
          © Ibaretama · Jardim das Suculentas com Cida do Vale
        </div>
      </footer>
    </div>
  `,
})
export class StorefrontLayout implements OnInit {
  protected readonly menuOpen = signal(false);
  protected readonly auth = inject(AuthService);
  protected readonly cart = inject(CartService);
  protected readonly network = inject(NetworkStatusService);
  private readonly router = inject(Router);

  ngOnInit(): void {
    // Non-blocking hydration keeps public nav ("Meus pedidos", "Admin", cart badge) accurate after reload.
    void this.auth.ensureSessionLoaded();
    void this.cart.loadCart().catch(() => {
      // Public browsing continues cleanly if cart endpoint is temporarily unavailable.
    });
  }

  protected async logout(): Promise<void> {
    await this.auth.logout();
    this.cart.resetLocalState();
    await this.router.navigateByUrl('/');
  }
}
