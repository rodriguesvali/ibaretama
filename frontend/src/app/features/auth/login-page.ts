import { DOCUMENT } from '@angular/common';
import {
  AfterViewInit,
  Component,
  ElementRef,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';
import { BrandMark } from '../../shared/brand-mark';

interface GoogleCredentialResponse {
  readonly credential: string;
}

interface GoogleAccountsId {
  initialize(config: {
    client_id: string;
    callback: (response: GoogleCredentialResponse) => void;
    auto_select?: boolean;
  }): void;
  renderButton(
    parent: HTMLElement,
    options: {
      theme?: 'outline' | 'filled_blue' | 'filled_black';
      size?: 'large' | 'medium' | 'small';
      text?: 'signin_with' | 'continue_with';
      locale?: string;
    },
  ): void;
}

interface GoogleWindow extends Window {
  google?: {
    accounts?: {
      id?: GoogleAccountsId;
    };
  };
}

const GIS_SCRIPT_ID = 'google-identity-services-sdk';
const GIS_SCRIPT_SRC = 'https://accounts.google.com/gsi/client';

function sanitizeReturnUrl(raw: string | null): string {
  if (!raw || !raw.startsWith('/') || raw.startsWith('//')) {
    return '/';
  }
  return raw;
}

@Component({
  selector: 'app-login-page',
  imports: [MatButtonModule, RouterLink, BrandMark],
  template: `
    <section class="max-w-md mx-auto py-8 sm:py-12">
      <div class="iba-card overflow-hidden">
        <!-- Soft sage botanical header strip -->
        <div class="iba-hero-sage px-6 py-6 text-center space-y-2">
          <div class="flex justify-center">
            <app-brand-mark variant="inverted" size="md" />
          </div>
          <p class="text-xs text-[#EAF2EA] m-0">
            Bem-vindo(a) ao Jardim das Suculentas com Cida do Vale
          </p>
        </div>

        <div class="p-6 sm:p-7 space-y-5">
          <div class="text-center space-y-1.5">
            <h1 class="font-display text-3xl font-semibold text-[#1E2A22] m-0">
              Entrar com Google
            </h1>
            <p class="text-xs sm:text-sm text-[#526256] m-0">
              Acesso exclusivo com sua conta Google — sem senha adicional para lembrar.
            </p>
          </div>

          <div class="flex flex-col items-center gap-3 py-1">
            @if (loading()) {
              <p class="text-sm text-[#526256] m-0" role="status">
                Carregando autenticação Google...
              </p>
            }

            @if (errorMessage(); as error) {
              <p
                class="w-full rounded-xl border border-[#DFB6B2] bg-[#FAF0EE] px-3.5 py-2.5 text-xs font-medium text-[#7A2B24] text-center m-0"
                role="alert"
              >
                {{ error }}
              </p>
            }

            @if (unconfigured()) {
              <p
                class="w-full rounded-xl border border-[#E7CFA3] bg-[#FCF5E8] px-3.5 py-2.5 text-xs text-[#6B430C] text-center m-0"
                role="status"
              >
                Login Google ainda não configurado neste ambiente (defina
                <code>GOOGLE_CLIENT_ID</code> no servidor).
              </p>
            }

            <div #googleButton class="min-h-11 flex justify-center"></div>
          </div>

          <div class="pt-4 border-t border-[#EFE8DC] flex flex-wrap items-center justify-between gap-2 text-xs">
            <a routerLink="/" class="font-semibold text-[#264332] no-underline hover:underline">
              ← Voltar para a loja
            </a>
            <a
              routerLink="/ajuda-acesso"
              class="text-[#526256] no-underline hover:underline"
            >
              Precisa de ajuda?
            </a>
          </div>
        </div>
      </div>
    </section>
  `,
})
export class LoginPage implements AfterViewInit {
  private readonly auth = inject(AuthService);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly document = inject(DOCUMENT);

  private readonly googleButtonHost = viewChild<ElementRef<HTMLElement>>('googleButton');

  protected readonly loading = signal(true);
  protected readonly unconfigured = signal(false);
  protected readonly errorMessage = signal<string | null>(null);

  async ngAfterViewInit(): Promise<void> {
    try {
      const config = await this.auth.getAuthConfig();
      if (!config.google_client_id) {
        this.unconfigured.set(true);
        this.loading.set(false);
        return;
      }

      await this.loadGisScript();
      this.renderGoogleButton(config.google_client_id);
    } catch {
      this.errorMessage.set('Não foi possível inicializar o login Google no momento.');
    } finally {
      this.loading.set(false);
    }
  }

  private loadGisScript(): Promise<void> {
    const win = this.document.defaultView as GoogleWindow | null;
    if (win?.google?.accounts?.id) {
      return Promise.resolve();
    }

    const existing = this.document.getElementById(GIS_SCRIPT_ID) as HTMLScriptElement | null;
    if (existing) {
      return new Promise((resolve, reject) => {
        existing.addEventListener('load', () => resolve(), { once: true });
        existing.addEventListener(
          'error',
          () => {
            existing.remove();
            reject(new Error('GIS load failed'));
          },
          { once: true },
        );
      });
    }

    return new Promise((resolve, reject) => {
      const script = this.document.createElement('script');
      script.id = GIS_SCRIPT_ID;
      script.src = GIS_SCRIPT_SRC;
      script.async = true;
      script.defer = true;
      script.onload = () => resolve();
      script.onerror = () => {
        script.remove();
        reject(new Error('GIS load failed'));
      };
      this.document.head.appendChild(script);
    });
  }

  private renderGoogleButton(clientId: string): void {
    const win = this.document.defaultView as GoogleWindow | null;
    const host = this.googleButtonHost()?.nativeElement;
    const gsi = win?.google?.accounts?.id;
    if (!gsi || !host) {
      throw new Error('Google Identity Services unavailable');
    }

    gsi.initialize({
      client_id: clientId,
      callback: (response) => {
        void this.handleCredential(response.credential);
      },
    });

    gsi.renderButton(host, {
      theme: 'outline',
      size: 'large',
      text: 'continue_with',
      locale: 'pt-BR',
    });
  }

  private async handleCredential(idToken: string): Promise<void> {
    this.errorMessage.set(null);
    try {
      await this.auth.loginWithGoogle(idToken);
      const returnUrl = sanitizeReturnUrl(this.route.snapshot.queryParamMap.get('returnUrl'));
      await this.router.navigateByUrl(returnUrl);
    } catch {
      this.errorMessage.set('Não foi possível validar seu login Google. Tente novamente.');
    }
  }
}
