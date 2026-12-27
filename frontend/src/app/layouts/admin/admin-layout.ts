import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatToolbarModule } from '@angular/material/toolbar';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';
import { BrandMark } from '../../shared/brand-mark';

@Component({
  selector: 'app-admin-layout',
  imports: [
    RouterOutlet,
    RouterLink,
    RouterLinkActive,
    MatToolbarModule,
    MatButtonModule,
    BrandMark,
  ],
  template: `
    <a
      href="#admin-main-content"
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-lg focus:bg-[#FAF7F2] focus:text-[#1E2A22] focus:px-4 focus:py-2 focus:text-sm focus:font-semibold focus:shadow-lg"
    >
      Pular para o painel administrativo
    </a>

    <div class="min-h-screen flex flex-col bg-[#FAF7F2] text-[#1E2A22]">
      <header class="sticky top-0 z-30 bg-[#1F392A] shadow-sm border-b border-[#31523E]">
        <div class="max-w-6xl mx-auto">
          <mat-toolbar
            class="iba-admin-toolbar !h-auto min-h-16 flex flex-wrap items-center justify-between gap-2 px-4 py-2"
          >
            <a
              routerLink="/admin"
              class="no-underline text-inherit rounded-lg"
              aria-label="Ibaretama Admin — Painel"
            >
              <app-brand-mark
                title="Ibaretama"
                subtitle="Painel Admin"
                variant="inverted"
                size="sm"
              />
            </a>

            <nav aria-label="Navegação administrativa" class="flex flex-wrap items-center gap-1">
              <a
                mat-button
                routerLink="/admin"
                routerLinkActive="!bg-white/15 font-semibold"
                [routerLinkActiveOptions]="{ exact: true }"
                class="!rounded-full"
              >
                Painel
              </a>
              <a
                mat-button
                routerLink="/admin/pedidos"
                routerLinkActive="!bg-white/15 font-semibold"
                class="!rounded-full"
              >
                Pedidos
              </a>
              <a
                mat-button
                routerLink="/admin/atendimento"
                routerLinkActive="!bg-white/15 font-semibold"
                class="!rounded-full"
              >
                Atendimento
              </a>
              <a
                mat-button
                routerLink="/admin/produtos"
                routerLinkActive="!bg-white/15 font-semibold"
                class="!rounded-full"
              >
                Produtos
              </a>
              <a
                mat-button
                routerLink="/admin/estoque"
                routerLinkActive="!bg-white/15 font-semibold"
                class="!rounded-full"
              >
                Estoque
              </a>
              <a
                mat-button
                routerLink="/admin/stands"
                routerLinkActive="!bg-white/15 font-semibold"
                class="!rounded-full"
              >
                Stands
              </a>
              @if (auth.isAdmin()) {
                <a
                  mat-button
                  routerLink="/admin/financeiro"
                  routerLinkActive="!bg-white/15 font-semibold"
                  data-testid="nav-admin-financial"
                  class="!rounded-full"
                >
                  Financeiro
                </a>
                <a
                  mat-button
                  routerLink="/admin/usuarios"
                  routerLinkActive="!bg-white/15 font-semibold"
                  data-testid="nav-admin-users"
                  class="!rounded-full"
                >
                  Usuários
                </a>
              }
              <a mat-stroked-button routerLink="/" class="!rounded-full !ml-1">Loja</a>
              <button mat-button type="button" (click)="logout()" class="!rounded-full">
                Sair
              </button>
            </nav>
          </mat-toolbar>
        </div>
      </header>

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

      <main id="admin-main-content" class="flex-1 w-full max-w-6xl mx-auto px-4 py-6 sm:py-8">
        <router-outlet />
      </main>
    </div>
  `,
})
export class AdminLayout {
  protected readonly auth = inject(AuthService);
  protected readonly network = inject(NetworkStatusService);
  private readonly router = inject(Router);

  protected async logout(): Promise<void> {
    await this.auth.logout();
    await this.router.navigateByUrl('/');
  }
}
