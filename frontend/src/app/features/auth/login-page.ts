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
import { MatCardModule } from '@angular/material/card';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';

import { AuthService } from '../../core/auth/auth.service';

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
  imports: [MatCardModule, MatButtonModule, RouterLink],
  template: `
    <section class="max-w-md mx-auto py-8">
      <mat-card appearance="outlined" class="p-4">
        <mat-card-header>
          <mat-card-title>
            <h1 class="text-xl font-medium m-0">Entrar com Google</h1>
          </mat-card-title>
          <mat-card-subtitle>
            Acesso exclusivo com sua conta Google — sem senha adicional.
          </mat-card-subtitle>
        </mat-card-header>

        <mat-card-content class="mt-4 flex flex-col gap-3">
          @if (loading()) {
            <p class="text-sm" role="status">Carregando autenticação Google...</p>
          }

          @if (errorMessage(); as error) {
            <p class="text-sm font-medium text-red-700" role="alert">{{ error }}</p>
          }

          @if (unconfigured()) {
            <p class="text-sm" role="status">
              Login Google ainda não configurado neste ambiente (defina
              <code>GOOGLE_CLIENT_ID</code> no servidor).
            </p>
          }

          <div #googleButton class="min-h-11 flex justify-center"></div>
        </mat-card-content>

        <mat-card-actions class="mt-2">
          <a mat-button routerLink="/">Voltar para a loja</a>
        </mat-card-actions>
      </mat-card>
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
        existing.addEventListener('error', () => reject(new Error('GIS load failed')), {
          once: true,
        });
      });
    }

    return new Promise((resolve, reject) => {
      const script = this.document.createElement('script');
      script.id = GIS_SCRIPT_ID;
      script.src = GIS_SCRIPT_SRC;
      script.async = true;
      script.defer = true;
      script.onload = () => resolve();
      script.onerror = () => reject(new Error('GIS load failed'));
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
