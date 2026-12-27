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
          <h2 class="text-lg font-medium m-0">Pedidos, Expedição e Estornos</h2>
          <p class="text-sm text-neutral-600 m-0">
            Separe pedidos em raiz nua, vincule documentação obrigatória (LOG-10), contrate
            etiquetas Melhor Envio, confirme saída física e acompanhe rastreamento.
          </p>
          <div class="flex flex-wrap gap-2">
            <a mat-flat-button routerLink="/admin/pedidos">Abrir pedidos</a>
            <a mat-stroked-button routerLink="/admin/expedicao">Expedição</a>
          </div>
        </article>

        <article class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
          <h2 class="text-lg font-medium m-0">Atendimento e Outbox</h2>
          <p class="text-sm text-neutral-600 m-0">
            Responda tickets vinculados a pedidos, acompanhe pendências acionáveis e monitore a fila
            seletiva de e-mails (5 min, 30 min e 2 h).
          </p>
          <div class="flex flex-wrap gap-2">
            <a mat-flat-button routerLink="/admin/atendimento">Abrir atendimento</a>
          </div>
        </article>

        @if (auth.isAdmin()) {
          <article
            data-testid="dashboard-admin-financial-card"
            class="rounded-lg border border-emerald-900/20 bg-emerald-50/40 p-4 space-y-3"
          >
            <h2 class="text-lg font-medium m-0">Financeiro Operacional (ADMIN)</h2>
            <p class="text-sm text-neutral-600 m-0">
              Acompanhe bruto, taxas, estornos, diferença de frete, margem com custo conhecido,
              conciliação diária e exportação CSV restrita.
            </p>
            <div class="flex flex-wrap gap-2">
              <a mat-flat-button routerLink="/admin/financeiro">Abrir financeiro</a>
            </div>
          </article>

          <article
            data-testid="dashboard-admin-users-card"
            class="rounded-lg border border-emerald-900/20 bg-emerald-50/40 p-4 space-y-3"
          >
            <h2 class="text-lg font-medium m-0">Usuários e Perfis (ADMIN)</h2>
            <p class="text-sm text-neutral-600 m-0">
              Promova contas Google para MANAGER ou ADMIN com auditoria e revogação automática de
              sessões.
            </p>
            <div class="flex flex-wrap gap-2">
              <a mat-flat-button routerLink="/admin/usuarios">Gerenciar usuários</a>
            </div>
          </article>
        }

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
