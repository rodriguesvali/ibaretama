import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';

@Component({
  selector: 'app-admin-dashboard',
  imports: [RouterLink, MatButtonModule],
  template: `
    <section class="space-y-6">
      <div>
        <h1 class="text-2xl font-semibold m-0">Painel Administrativo</h1>
        <p class="text-sm text-neutral-600 mt-1 mb-0">
          Olá, {{ auth.profile()?.full_name ?? 'equipe' }} ({{ auth.user()?.role }}). Gerencie
          produtos, fotos, estoque inicial e stands virtuais pelo celular ou computador.
        </p>
      </div>

      <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
        <article class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
          <h2 class="text-lg font-medium m-0">Catálogo e Estoque Inicial</h2>
          <p class="text-sm text-neutral-600 m-0">
            Cadastre plantas avulsas, exemplares únicos e kits, envie fotos reais e registre a
            entrada inicial de estoque.
          </p>
          <div class="flex flex-wrap gap-2">
            <a mat-flat-button routerLink="/admin/produtos">Ver produtos</a>
            <a mat-stroked-button routerLink="/admin/produtos/novo">Novo produto</a>
          </div>
        </article>

        <article class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
          <h2 class="text-lg font-medium m-0">Estoque e Exceções</h2>
          <p class="text-sm text-neutral-600 m-0">
            Acompanhe saldos reais, registre reposições, quarentena, perdas comprometidas,
            transferências entre SKUs e histórico imutável.
          </p>
          <div class="flex flex-wrap gap-2">
            <a mat-flat-button routerLink="/admin/estoque">Abrir estoque</a>
          </div>
        </article>

        <article class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
          <h2 class="text-lg font-medium m-0">Stands Virtuais</h2>
          <p class="text-sm text-neutral-600 m-0">
            Monte vitrines temáticas, ordene produtos manualmente, publique após dar entrada no
            estoque e copie o link compartilhável.
          </p>
          <div class="flex flex-wrap gap-2">
            <a mat-flat-button routerLink="/admin/stands">Ver stands</a>
            <a mat-stroked-button routerLink="/admin/stands/novo">Novo stand</a>
          </div>
        </article>
      </div>
    </section>
  `,
})
export class AdminDashboard {
  protected readonly auth = inject(AuthService);
}
