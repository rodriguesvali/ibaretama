import { Component, inject, signal } from '@angular/core';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';
import { BrandMark } from '../../shared/brand-mark';

@Component({
  selector: 'app-admin-layout',
  imports: [RouterOutlet, RouterLink, RouterLinkActive, BrandMark],
  styleUrl: './admin-layout.scss',
  template: `
    <a
      href="#admin-main-content"
      (click)="
        $event.preventDefault(); menuOpen.set(false); content.focus(); content.scrollIntoView()
      "
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-lg focus:bg-[#FAF7F2] focus:text-[#1E2A22] focus:px-4 focus:py-2 focus:text-sm focus:font-semibold focus:shadow-lg"
    >
      Pular para o painel administrativo
    </a>

    <div class="workspace">
      <header class="iba-admin-toolbar" (keydown.escape)="menuOpen.set(false); menu.focus()">
        <div class="admin-top">
          <a
            routerLink="/admin"
            aria-label="Ibaretama Admin — Painel"
            (click)="menuOpen.set(false)"
          >
            <app-brand-mark subtitle="Painel Admin" variant="inverted" size="sm" />
          </a>
          <button
            #menu
            type="button"
            class="toggle"
            aria-controls="admin-nav"
            [attr.aria-expanded]="menuOpen()"
            (click)="menuOpen.set(!menuOpen())"
          >
            <span class="material-symbols-outlined" aria-hidden="true">{{
              menuOpen() ? 'close' : 'menu'
            }}</span>
            Menu
          </button>
        </div>
        <nav
          id="admin-nav"
          aria-label="Navegação administrativa"
          [class.open]="menuOpen()"
          (click)="menuOpen.set(false)"
        >
          @for (entry of sections; track entry.path) {
            <a
              [routerLink]="entry.path"
              routerLinkActive="active"
              ariaCurrentWhenActive="page"
              [routerLinkActiveOptions]="{ exact: entry.path === '/admin' }"
            >
              <span class="material-symbols-outlined" aria-hidden="true">{{ entry.icon }}</span>
              {{ entry.label }}
            </a>
          }
          @if (auth.isAdmin()) {
            <a
              routerLink="/admin/financeiro"
              routerLinkActive="active"
              ariaCurrentWhenActive="page"
              data-testid="nav-admin-financial"
            >
              <span class="material-symbols-outlined" aria-hidden="true">account_balance</span>
              Financeiro
            </a>
            <a
              routerLink="/admin/usuarios"
              routerLinkActive="active"
              ariaCurrentWhenActive="page"
              data-testid="nav-admin-users"
            >
              <span class="material-symbols-outlined" aria-hidden="true">manage_accounts</span>
              Usuários
            </a>
          }
          <div class="divider"></div>
          <a routerLink="/"
            ><span class="material-symbols-outlined" aria-hidden="true">open_in_new</span>Loja</a
          >
          <button type="button" (click)="logout()">
            <span class="material-symbols-outlined" aria-hidden="true">logout</span>Sair
          </button>
        </nav>
      </header>
      <div class="min-w-0">
        @if (!network.isOnline()) {
          <div
            role="status"
            aria-live="polite"
            data-testid="admin-offline-banner"
            class="bg-[#7A4F12] text-[#FAF7F2] text-xs text-center px-4 py-2 font-medium"
          >
            Sem conexão com a internet. Operações de estoque, expedição e estorno requerem conexão
            ativa com o servidor.
          </div>
        }

        <main
          #content
          id="admin-main-content"
          tabindex="-1"
          class="max-w-7xl mx-auto p-5 md:p-8 xl:p-10"
        >
          <router-outlet />
        </main>
      </div>
    </div>
  `,
})
export class AdminLayout {
  protected readonly menuOpen = signal(false);
  protected readonly sections = [
    { path: '/admin', label: 'Painel', icon: 'storefront' },
    { path: '/admin/pedidos', label: 'Pedidos', icon: 'local_shipping' },
    { path: '/admin/atendimento', label: 'Atendimento', icon: 'support_agent' },
    { path: '/admin/produtos', label: 'Produtos', icon: 'potted_plant' },
    { path: '/admin/estoque', label: 'Estoque', icon: 'inventory_2' },
    { path: '/admin/stands', label: 'Stands', icon: 'local_florist' },
  ];
  protected readonly auth = inject(AuthService);
  protected readonly network = inject(NetworkStatusService);
  private readonly router = inject(Router);

  protected async logout(): Promise<void> {
    await this.auth.logout();
    await this.router.navigateByUrl('/');
  }
}
