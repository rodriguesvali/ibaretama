import { HttpErrorResponse } from '@angular/common/http';
import { Component, InjectionToken, OnInit, computed, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, Router } from '@angular/router';

import {
  AdminShippingOAuthService,
  MelhorEnvioOAuthStatusDto,
} from './admin-shipping-oauth.service';

export type ExternalNavigator = (url: string) => void;

export const EXTERNAL_NAVIGATOR = new InjectionToken<ExternalNavigator>('EXTERNAL_NAVIGATOR', {
  providedIn: 'root',
  factory: () => (url: string) => window.location.assign(url),
});

@Component({
  selector: 'app-melhor-envio-oauth-card',
  imports: [MatButtonModule],
  template: `
    <article
      data-testid="dashboard-admin-melhor-envio-card"
      class="iba-card iba-card-interactive !bg-[#EFF5EF] !border-[#C1D5C2] p-5 flex flex-col justify-between gap-4 h-full"
    >
      <div class="space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div
            class="w-10 h-10 rounded-xl bg-[#264332] text-[#FAF7F2] flex items-center justify-center"
            aria-hidden="true"
          >
            <span class="material-symbols-outlined text-[22px]">hub</span>
          </div>
          <div class="flex items-center gap-1.5">
            @if (!loading()) {
              <span
                data-testid="melhor-envio-status-badge"
                class="inline-flex items-center rounded-full px-2.5 py-0.5 text-[11px] font-semibold border"
                [class]="statusBadgeClass()"
              >
                {{ statusBadgeLabel() }}
              </span>
            }
            <span
              class="iba-eyebrow text-[#264332] bg-white/80 border border-[#C1D5C2] rounded-full px-2.5 py-0.5"
            >
              ADMIN
            </span>
          </div>
        </div>

        <h2 class="font-display text-2xl font-semibold text-[#1E2A22] m-0">
          Integração Melhor Envio
        </h2>

        @if (callbackBanner(); as banner) {
          <div
            data-testid="melhor-envio-callback-banner"
            [attr.role]="banner.kind === 'error' ? 'alert' : 'status'"
            class="rounded-xl border px-3 py-2 text-xs leading-relaxed"
            [class]="
              banner.kind === 'success'
                ? 'bg-[#E6F4EA] border-[#A8D5B5] text-[#1D472B]'
                : 'bg-[#FEF3E6] border-[#F0C694] text-[#7A4410]'
            "
          >
            {{ banner.message }}
          </div>
        }

        @if (loading()) {
          <p role="status" class="text-sm text-[#3F5344] m-0 leading-relaxed">
            Consultando status da conexão OAuth 2.0...
          </p>
        } @else if (errorMessage()) {
          <p role="alert" class="text-sm text-[#843832] m-0 leading-relaxed">
            {{ errorMessage() }}
          </p>
        } @else if (status(); as st) {
          @if (!st.configured) {
            <p class="text-sm text-[#3F5344] m-0 leading-relaxed">
              Credenciais OAuth 2.0 ainda não configuradas no servidor. Defina
              <code class="text-xs bg-white/80 px-1 py-0.5 rounded">MELHOR_ENVIO_CLIENT_ID</code> e
              <code class="text-xs bg-white/80 px-1 py-0.5 rounded">MELHOR_ENVIO_CLIENT_SECRET</code>
              para habilitar a autorização.
            </p>
          } @else if (st.connected) {
            <p class="text-sm text-[#3F5344] m-0 leading-relaxed">
              Conta autorizada via OAuth 2.0 ({{ environmentLabel() }}). A cotação nacional e a
              renovação automática de tokens estão ativas.
            </p>
            @if (expiresAtFormatted(); as exp) {
              <p class="text-xs text-[#526256] m-0">
                Token atual válido até <strong class="text-[#1E2A22]">{{ exp }}</strong> (renovado
                automaticamente).
              </p>
            }
          } @else {
            <p class="text-sm text-[#3F5344] m-0 leading-relaxed">
              Credenciais configuradas ({{ environmentLabel() }}), mas a conta ainda precisa ser
              autorizada uma vez via OAuth 2.0 para liberar a cotação de frete.
            </p>
          }
        }
      </div>

      <div class="flex flex-wrap gap-2 pt-2 border-t border-[#D3E2D4]">
        <button
          mat-flat-button
          type="button"
          data-testid="melhor-envio-connect-btn"
          class="!rounded-full"
          [disabled]="loading() || connecting() || !(status()?.configured ?? false)"
          [attr.aria-busy]="connecting() ? 'true' : null"
          (click)="connect()"
        >
          @if (connecting()) {
            Redirecionando...
          } @else if (status()?.connected) {
            Reconectar conta
          } @else {
            Conectar Melhor Envio
          }
        </button>

        <button
          mat-stroked-button
          type="button"
          data-testid="melhor-envio-refresh-btn"
          class="!rounded-full"
          [disabled]="loading() || connecting()"
          (click)="loadStatus()"
        >
          Atualizar status
        </button>
      </div>
    </article>
  `,
})
export class MelhorEnvioOAuthCard implements OnInit {
  private readonly oauthService = inject(AdminShippingOAuthService);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly navigateExternal = inject(EXTERNAL_NAVIGATOR);

  protected readonly status = signal<MelhorEnvioOAuthStatusDto | null>(null);
  protected readonly loading = signal(true);
  protected readonly connecting = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly callbackBanner = signal<{ kind: 'success' | 'error'; message: string } | null>(
    null,
  );

  protected readonly environmentLabel = computed(() => {
    const base = this.status()?.base_url ?? '';
    return base.toLowerCase().includes('sandbox') ? 'Sandbox' : 'Produção';
  });

  protected readonly statusBadgeLabel = computed(() => {
    const st = this.status();
    if (!st || !st.configured) {
      return 'Não configurado';
    }
    return st.connected ? 'Conectado' : 'Autorização pendente';
  });

  protected readonly statusBadgeClass = computed(() => {
    const st = this.status();
    if (!st || !st.configured) {
      return 'bg-[#F3EFE8] text-[#526256] border-[#D8D0C2]';
    }
    if (st.connected) {
      return 'bg-[#E6F4EA] text-[#1D472B] border-[#A8D5B5]';
    }
    return 'bg-[#FEF3E6] text-[#7A4410] border-[#F0C694]';
  });

  protected readonly expiresAtFormatted = computed(() => {
    const raw = this.status()?.expires_at;
    if (!raw) {
      return null;
    }
    const parsed = new Date(raw);
    if (Number.isNaN(parsed.getTime())) {
      return null;
    }
    return new Intl.DateTimeFormat('pt-BR', {
      dateStyle: 'short',
      timeStyle: 'short',
      timeZone: 'America/Sao_Paulo',
    }).format(parsed);
  });

  ngOnInit(): void {
    this.consumeCallbackOutcome();
    void this.loadStatus();
  }

  protected async loadStatus(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const dto = await this.oauthService.getStatus();
      this.status.set(dto);
    } catch (err) {
      this.errorMessage.set(
        this.extractErrorDetail(err) ??
          'Não foi possível consultar o status do Melhor Envio agora.',
      );
    } finally {
      this.loading.set(false);
    }
  }

  protected async connect(): Promise<void> {
    this.connecting.set(true);
    this.errorMessage.set(null);
    try {
      const { authorize_url } = await this.oauthService.getAuthorizeUrl();
      this.navigateExternal(authorize_url);
    } catch (err) {
      this.connecting.set(false);
      this.errorMessage.set(
        this.extractErrorDetail(err) ??
          'Não foi possível iniciar a autorização OAuth 2.0 com o Melhor Envio.',
      );
    }
  }

  private consumeCallbackOutcome(): void {
    const outcome = this.route.snapshot.queryParamMap.get('melhor_envio');
    if (!outcome) {
      return;
    }

    if (outcome === 'connected') {
      this.callbackBanner.set({
        kind: 'success',
        message: 'Conta Melhor Envio conectada com sucesso! A cotação de frete já está liberada.',
      });
    } else if (outcome === 'denied') {
      this.callbackBanner.set({
        kind: 'error',
        message: 'A autorização no Melhor Envio foi cancelada. Tente novamente quando desejar.',
      });
    } else if (outcome === 'invalid_state') {
      this.callbackBanner.set({
        kind: 'error',
        message:
          'Sessão de autorização expirada ou inválida. Clique em "Conectar Melhor Envio" novamente.',
      });
    } else {
      this.callbackBanner.set({
        kind: 'error',
        message:
          'Falha ao concluir a troca do código OAuth com o Melhor Envio. Verifique as credenciais e o redirect URI.',
      });
    }

    void this.router.navigate([], {
      relativeTo: this.route,
      queryParams: { melhor_envio: null },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  private extractErrorDetail(err: unknown): string | null {
    if (err instanceof HttpErrorResponse && err.error && typeof err.error === 'object') {
      const detail = (err.error as { detail?: unknown }).detail;
      if (typeof detail === 'string' && detail.trim()) {
        return detail.trim();
      }
    }
    return null;
  }
}
