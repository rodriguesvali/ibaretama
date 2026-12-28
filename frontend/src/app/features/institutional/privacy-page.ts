import { HttpClient } from '@angular/common/http';
import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';
import { firstValueFrom } from 'rxjs';

import { AuthService } from '../../core/auth/auth.service';
import { extractProblemDetail } from '../../shared/format-brl';

@Component({
  selector: 'app-privacy-page',
  imports: [RouterLink, MatButtonModule],
  template: `
    <article class="max-w-3xl mx-auto space-y-6 bg-white rounded-lg border border-black/10 p-5 sm:p-6">
      <header class="space-y-1 border-b border-black/10 pb-3">
        <h1 class="text-2xl font-semibold m-0">Privacidade, Proteção de Dados e Retenção (LGPD)</h1>
        <p class="text-xs text-neutral-600 m-0">
          Minimização de dados pessoais e transparência conforme DAT-06 e LOG-07.
        </p>
      </header>

      <section class="space-y-2 text-sm text-neutral-800">
        <h2 class="text-base font-semibold m-0">1. Quais dados coletamos e por quê</h2>
        <ul class="list-disc pl-5 m-0 space-y-1">
          <li><strong>Identidade (Google):</strong> identificador da conta Google, nome e e-mail verificado para autenticar seu acesso sem criar senha própria.</li>
          <li><strong>Entrega:</strong> destinatário e endereço postal exclusivamente para cotação de frete e expedição do pedido.</li>
          <li><strong>Pagamento:</strong> realizado em ambiente hospedado do Mercado Pago; a Ibaretama <strong>não coleta nem armazena número ou CVV de cartão</strong>.</li>
          <li><strong>Sem rastreamento invasivo:</strong> não utilizamos cookies publicitários nem analytics de terceiros por padrão.</li>
        </ul>
      </section>

      <section class="space-y-2 text-sm text-neutral-800">
        <h2 class="text-base font-semibold m-0">2. Prazos de retenção</h2>
        <p class="m-0">
          Logs técnicos são retidos por até 30 dias; filas de integração/notificações por no mínimo 90 dias
          após resolução; auditoria operacional por 12 meses como referência; pedidos e documentos fiscais
          pelo prazo legal aplicável.
        </p>
      </section>

      <section class="space-y-3 rounded-lg border border-emerald-900/15 bg-emerald-50/40 p-4 text-sm">
        <h2 class="text-base font-semibold m-0">3. Direitos do titular e exportação</h2>
        @if (auth.isAuthenticated()) {
          <p class="m-0 text-xs text-neutral-700">
            Você está autenticado e pode consultar/exportar agora os dados cadastrais, endereços,
            pedidos e tickets vinculados à sua conta.
          </p>
          <button
            mat-flat-button
            type="button"
            data-testid="lgpd-export-btn"
            [disabled]="loading()"
            (click)="exportData()"
          >
            {{ loading() ? 'Gerando exportação...' : 'Exportar meus dados (JSON)' }}
          </button>

          @if (errorMessage()) {
            <div role="alert" class="rounded border border-red-300 bg-red-50 p-2.5 text-xs text-red-900">
              {{ errorMessage() }}
            </div>
          }

          @if (exportedJson()) {
            <div class="space-y-1" data-testid="lgpd-export-preview">
              <p class="text-xs font-medium text-emerald-950 m-0">Exportação gerada com sucesso:</p>
              <pre class="max-h-64 overflow-auto rounded bg-white border border-black/10 p-3 text-[11px] m-0">{{ exportedJson() }}</pre>
            </div>
          }
        } @else {
          <p class="m-0 text-xs text-neutral-700">
            Para exportar seus dados pessoais, <a routerLink="/entrar" class="text-emerald-800 underline">entre com sua conta Google</a>
            ou utilize o <a routerLink="/ajuda-acesso" class="text-emerald-800 underline">canal público de ajuda de acesso</a>.
          </p>
        }
      </section>
    </article>
  `,
})
export class PrivacyPage implements OnInit {
  protected readonly auth = inject(AuthService);
  private readonly http = inject(HttpClient);

  protected readonly loading = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly exportedJson = signal<string | null>(null);

  ngOnInit(): void {
    // Hydrate session on direct reload so authenticated users immediately see the LGPD export control (DAT-06).
    void this.auth.ensureSessionLoaded();
  }

  protected async exportData(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const payload = await firstValueFrom(
        this.http.get<unknown>('/api/v1/me/privacy/export', { withCredentials: true }),
      );
      this.exportedJson.set(JSON.stringify(payload, null, 2));
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
