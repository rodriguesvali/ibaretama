import { Component, inject } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { MelhorEnvioOAuthCard } from './shipping/melhor-envio-oauth-card';

@Component({
  selector: 'app-admin-dashboard',
  imports: [RouterLink, MatButtonModule, MelhorEnvioOAuthCard],
  template: `
    <section class="space-y-6">
      <!-- Warm botanical welcome header -->
      <div class="rounded-2xl bg-[#E9EFE4] border border-[#D4DECE] p-5 sm:p-6 flex flex-wrap items-center justify-between gap-4">
        <div class="space-y-1">
          <p class="iba-eyebrow text-[#5B7260] m-0">Gestão da loja · Jardim das Suculentas</p>
          <h1 class="font-display text-3xl sm:text-4xl font-semibold text-[#1E2A22] m-0">
            Painel Administrativo
          </h1>
          <p class="text-sm text-[#526256] mt-1 mb-0">
            Olá, <strong class="text-[#1E2A22]">{{ auth.profile()?.full_name ?? 'equipe' }}</strong>.
            Escolha uma área para gerenciar sua loja.
          </p>
        </div>

        @if (auth.user()?.role; as role) {
          <span
            class="inline-flex items-center gap-1.5 rounded-full px-3.5 py-1 text-xs font-semibold border"
            [class]="
              role === 'ADMIN'
                ? 'bg-[#264332] text-[#FAF7F2] border-[#1F392A]'
                : 'bg-[#EAF1EA] text-[#22412E] border-[#C2D6C3]'
            "
          >
            <span class="material-symbols-outlined text-[16px]" aria-hidden="true">
              verified_user
            </span>
            <span>Perfil {{ role }}</span>
          </span>
        }
      </div>

      <div class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-5">
        <article class="iba-card iba-card-interactive p-5 flex flex-col justify-between gap-4">
          <div class="space-y-2.5">
            <div class="w-10 h-10 rounded-xl bg-[#EAF1EA] text-[#264332] flex items-center justify-center" aria-hidden="true">
              <span class="material-symbols-outlined text-[22px]">local_shipping</span>
            </div>
            <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
              Pedidos, Expedição e Estornos
            </h2>
            <p class="text-sm text-[#526256] m-0 leading-relaxed">
              Separe pedidos em raiz nua, vincule a documentação obrigatória, contrate
              etiquetas Melhor Envio, confirme saída física e acompanhe rastreamento.
            </p>
          </div>
          <div class="flex flex-wrap gap-2 pt-2 border-t border-[#EFE8DC]">
            <a mat-flat-button routerLink="/admin/pedidos" class="!rounded-full">Abrir pedidos</a>
            <a mat-stroked-button routerLink="/admin/expedicao" class="!rounded-full">Expedição</a>
          </div>
        </article>

        <article class="iba-card iba-card-interactive p-5 flex flex-col justify-between gap-4">
          <div class="space-y-2.5">
            <div class="w-10 h-10 rounded-xl bg-[#FCF5E8] text-[#7A4F12] flex items-center justify-center" aria-hidden="true">
              <span class="material-symbols-outlined text-[22px]">support_agent</span>
            </div>
            <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
              Atendimento e e-mails
            </h2>
            <p class="text-sm text-[#526256] m-0 leading-relaxed">
              Responda tickets vinculados a pedidos, acompanhe pendências acionáveis e monitore a fila
              seletiva de e-mails (5 min, 30 min e 2 h).
            </p>
          </div>
          <div class="flex flex-wrap gap-2 pt-2 border-t border-[#EFE8DC]">
            <a mat-flat-button routerLink="/admin/atendimento" class="!rounded-full">
              Abrir atendimento
            </a>
          </div>
        </article>

        @if (auth.isAdmin()) {
          <article
            data-testid="dashboard-admin-financial-card"
            class="iba-card iba-card-interactive !bg-[#EFF5EF] !border-[#C1D5C2] p-5 flex flex-col justify-between gap-4"
          >
            <div class="space-y-2.5">
              <div class="flex items-center justify-between gap-2">
                <div class="w-10 h-10 rounded-xl bg-[#264332] text-[#FAF7F2] flex items-center justify-center" aria-hidden="true">
                  <span class="material-symbols-outlined text-[22px]">account_balance</span>
                </div>
                <span class="iba-eyebrow text-[#264332] bg-white/80 border border-[#C1D5C2] rounded-full px-2.5 py-0.5">
                  ADMIN
                </span>
              </div>
              <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
                Financeiro Operacional
              </h2>
              <p class="text-sm text-[#3F5344] m-0 leading-relaxed">
                Acompanhe bruto, taxas, estornos, diferença de frete, margem com custo conhecido,
                conciliação diária e exportação CSV restrita.
              </p>
            </div>
            <div class="flex flex-wrap gap-2 pt-2 border-t border-[#D3E2D4]">
              <a mat-flat-button routerLink="/admin/financeiro" class="!rounded-full">
                Abrir financeiro
              </a>
            </div>
          </article>

          <article
            data-testid="dashboard-admin-users-card"
            class="iba-card iba-card-interactive !bg-[#EFF5EF] !border-[#C1D5C2] p-5 flex flex-col justify-between gap-4"
          >
            <div class="space-y-2.5">
              <div class="flex items-center justify-between gap-2">
                <div class="w-10 h-10 rounded-xl bg-[#264332] text-[#FAF7F2] flex items-center justify-center" aria-hidden="true">
                  <span class="material-symbols-outlined text-[22px]">manage_accounts</span>
                </div>
                <span class="iba-eyebrow text-[#264332] bg-white/80 border border-[#C1D5C2] rounded-full px-2.5 py-0.5">
                  ADMIN
                </span>
              </div>
              <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
                Usuários e Perfis
              </h2>
              <p class="text-sm text-[#3F5344] m-0 leading-relaxed">
                Promova contas Google para MANAGER ou ADMIN com auditoria e revogação automática de
                sessões.
              </p>
            </div>
            <div class="flex flex-wrap gap-2 pt-2 border-t border-[#D3E2D4]">
              <a mat-flat-button routerLink="/admin/usuarios" class="!rounded-full">
                Gerenciar usuários
              </a>
            </div>
          </article>

          <app-melhor-envio-oauth-card />
        }

        <article class="iba-card iba-card-interactive p-5 flex flex-col justify-between gap-4">
          <div class="space-y-2.5">
            <div class="w-10 h-10 rounded-xl bg-[#FAF0EE] text-[#843832] flex items-center justify-center" aria-hidden="true">
              <span class="material-symbols-outlined text-[22px]">potted_plant</span>
            </div>
            <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
              Catálogo e Estoque Inicial
            </h2>
            <p class="text-sm text-[#526256] m-0 leading-relaxed">
              Cadastre plantas avulsas, exemplares únicos e kits, envie fotos reais e registre a
              entrada inicial de estoque.
            </p>
          </div>
          <div class="flex flex-wrap gap-2 pt-2 border-t border-[#EFE8DC]">
            <a mat-flat-button routerLink="/admin/produtos" class="!rounded-full">Ver produtos</a>
            <a mat-stroked-button routerLink="/admin/produtos/novo" class="!rounded-full">
              Novo produto
            </a>
          </div>
        </article>

        <article class="iba-card iba-card-interactive p-5 flex flex-col justify-between gap-4">
          <div class="space-y-2.5">
            <div class="w-10 h-10 rounded-xl bg-[#EAF1EA] text-[#264332] flex items-center justify-center" aria-hidden="true">
              <span class="material-symbols-outlined text-[22px]">inventory_2</span>
            </div>
            <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
              Estoque e Exceções
            </h2>
            <p class="text-sm text-[#526256] m-0 leading-relaxed">
              Acompanhe saldos reais, registre reposições, quarentena, perdas comprometidas,
              transferências entre SKUs e histórico imutável.
            </p>
          </div>
          <div class="flex flex-wrap gap-2 pt-2 border-t border-[#EFE8DC]">
            <a mat-flat-button routerLink="/admin/estoque" class="!rounded-full">Abrir estoque</a>
          </div>
        </article>

        <article class="iba-card iba-card-interactive p-5 flex flex-col justify-between gap-4">
          <div class="space-y-2.5">
            <div class="w-10 h-10 rounded-xl bg-[#F4EFE6] text-[#5B7260] flex items-center justify-center" aria-hidden="true">
              <span class="material-symbols-outlined text-[22px]">storefront</span>
            </div>
            <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
              Stands Virtuais
            </h2>
            <p class="text-sm text-[#526256] m-0 leading-relaxed">
              Monte vitrines temáticas, ordene produtos manualmente, publique após dar entrada no
              estoque e copie o link compartilhável.
            </p>
          </div>
          <div class="flex flex-wrap gap-2 pt-2 border-t border-[#EFE8DC]">
            <a mat-flat-button routerLink="/admin/stands" class="!rounded-full">Ver stands</a>
            <a mat-stroked-button routerLink="/admin/stands/novo" class="!rounded-full">
              Novo stand
            </a>
          </div>
        </article>
      </div>
    </section>
  `,
})
export class AdminDashboard {
  protected readonly auth = inject(AuthService);
}
