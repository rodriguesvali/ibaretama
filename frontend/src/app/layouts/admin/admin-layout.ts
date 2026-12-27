import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatToolbarModule } from '@angular/material/toolbar';
import { Router, RouterLink, RouterOutlet } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { NetworkStatusService } from '../../core/network/network-status.service';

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

          <nav aria-label="Navegação administrativa" class="flex flex-wrap items-center gap-1">
            <a mat-button routerLink="/admin">Painel</a>
            <a mat-button routerLink="/admin/pedidos">Pedidos</a>
            <a mat-button routerLink="/admin/atendimento">Atendimento</a>
            <a mat-button routerLink="/admin/produtos">Produtos</a>
            <a mat-button routerLink="/admin/estoque">Estoque</a>
            <a mat-button routerLink="/admin/stands">Stands</a>
            @if (auth.isAdmin()) {
              <a mat-button routerLink="/admin/financeiro" data-testid="nav-admin-financial">
                Financeiro
              </a>
              <a mat-button routerLink="/admin/usuarios" data-testid="nav-admin-users">
                Usuários
              </a>
            }
            <a mat-stroked-button routerLink="/">Loja</a>
            <button mat-button type="button" (click)="logout()">Sair</button>
          </nav>
        </mat-toolbar>
      </header>

      @if (!network.isOnline()) {
        <div
          role="status"
          aria-live="polite"
          data-testid="admin-offline-banner"
          class="bg-amber-900 text-white text-xs text-center px-4 py-2"
        >
          Sem conexão com a internet. Operações de estoque, expedição e estorno requerem conexão
          ativa com o servidor.
        </div>
      }

      <main id="admin-main-content" class="flex-1 w-full max-w-6xl mx-auto px-4 py-6">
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
