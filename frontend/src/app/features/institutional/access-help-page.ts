import { HttpClient } from '@angular/common/http';
import { Component, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { firstValueFrom } from 'rxjs';

import { extractProblemDetail } from '../../shared/format-brl';

interface AccessHelpResponse {
  public_protocol: string;
  status: string;
}

@Component({
  selector: 'app-access-help-page',
  imports: [MatButtonModule],
  template: `
    <article class="max-w-xl mx-auto space-y-5 bg-white rounded-lg border border-black/10 p-5 sm:p-6">
      <header class="space-y-1">
        <h1 class="text-2xl font-semibold m-0">Ajuda com acesso à conta</h1>
        <p class="text-sm text-neutral-600 m-0">
          Não conseguiu entrar com o Google? Conte o que aconteceu para podermos ajudar.
        </p>
      </header>

      <div class="rounded-xl bg-[var(--iba-sage-mist)] p-4 text-sm text-[var(--iba-forest-deep)]">
        <h2 class="font-semibold mb-1">Abriu a loja pelo YouTube?</h2>
        <p class="m-0">
          No menu do aplicativo, escolha <strong>“Abrir no navegador”</strong> e tente entrar
          pelo Chrome ou Safari.
        </p>
      </div>

      @if (protocol()) {
        <div
          role="status"
          data-testid="access-help-protocol"
          class="rounded border border-emerald-300 bg-emerald-50 p-4 text-sm text-emerald-950 space-y-1"
        >
          <p class="font-semibold m-0">Solicitação registrada — Protocolo {{ protocol() }}</p>
          <p class="text-xs m-0">Nossa equipe analisará seu relato e responderá pelo e-mail informado.</p>
        </div>
      } @else {
        @if (errorMessage()) {
          <div role="alert" class="rounded border border-red-300 bg-red-50 p-3 text-xs text-red-900">
            {{ errorMessage() }}
          </div>
        }

        <form class="space-y-3" (submit)="onSubmit($event)">
          <div class="space-y-1">
            <label for="help-email" class="block text-xs font-medium text-neutral-800">
              Seu e-mail de contato
            </label>
            <input
              id="help-email"
              name="requester_email"
              type="email"
              required
              autocomplete="email"
              data-testid="access-help-email"
              class="iba-input px-3 py-2 text-sm"
              [value]="requesterEmail()"
              (input)="requesterEmail.set($any($event.target).value)"
            />
          </div>

          <div class="space-y-1">
            <label for="help-subject" class="block text-xs font-medium text-neutral-800">
              Assunto
            </label>
            <input
              id="help-subject"
              name="subject"
              type="text"
              required
              data-testid="access-help-subject"
              placeholder="Ex.: Não consigo entrar"
              class="iba-input px-3 py-2 text-sm"
              [value]="subject()"
              (input)="subject.set($any($event.target).value)"
            />
          </div>

          <div class="space-y-1">
            <label for="help-message" class="block text-xs font-medium text-neutral-800">
              Descreva o ocorrido
            </label>
            <textarea
              id="help-message"
              name="message"
              rows="4"
              required
              data-testid="access-help-message"
              class="iba-input px-3 py-2 text-sm"
              [value]="message()"
              (input)="message.set($any($event.target).value)"
            ></textarea>
          </div>

          <button
            mat-flat-button
            type="submit"
            data-testid="access-help-submit"
            class="w-full sm:w-auto min-h-11"
            [disabled]="busy() || !requesterEmail().trim() || !subject().trim() || !message().trim()"
          >
            {{ busy() ? 'Enviando...' : 'Enviar pedido de ajuda' }}
          </button>
        </form>
      }
    </article>
  `,
})
export class AccessHelpPage {
  private readonly http = inject(HttpClient);

  protected readonly requesterEmail = signal('');
  protected readonly subject = signal('');
  protected readonly message = signal('');

  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly protocol = signal<string | null>(null);

  protected async onSubmit(event: Event): Promise<void> {
    event.preventDefault();
    await this.submit();
  }

  protected async submit(): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      const resp = await firstValueFrom(
        this.http.post<AccessHelpResponse>('/api/v1/public/support/access-help', {
          requester_email: this.requesterEmail().trim(),
          subject: this.subject().trim(),
          message: this.message().trim(),
        }),
      );
      this.protocol.set(resp.public_protocol);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }
}
