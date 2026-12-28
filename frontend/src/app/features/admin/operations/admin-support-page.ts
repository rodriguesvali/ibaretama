import { DatePipe } from '@angular/common';
import { Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';

import { extractProblemDetail } from '../../../shared/format-brl';
import {
  EmailNotificationTrigger,
  EmailOutboxRecordDto,
  SupportTicketDto,
} from './admin-operations.models';
import { AdminOperationsService } from './admin-operations.service';

@Component({
  selector: 'app-admin-support-page',
  imports: [DatePipe, FormsModule, MatButtonModule],
  template: `
    <section class="space-y-6">
      <header class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 class="text-2xl font-semibold m-0">Atendimento e Notificações Seletivas</h1>
          <p class="text-sm text-neutral-600 m-0 mt-1">
            Meus Pedidos é a fonte primária (LOG-08). E-mail é disparado apenas para pendências
            acionáveis ou obrigações legais (retentativas 5 min, 30 min e 2 h).
          </p>
        </div>
        <button mat-stroked-button type="button" (click)="loadAll()">Atualizar</button>
      </header>

      @if (feedbackMessage()) {
        <div role="status" class="rounded border border-emerald-300 bg-emerald-50 p-3 text-xs text-emerald-950">
          {{ feedbackMessage() }}
        </div>
      }
      @if (errorMessage()) {
        <div role="alert" class="rounded border border-red-300 bg-red-50 p-3 text-xs text-red-900">
          {{ errorMessage() }}
        </div>
      }

      <div class="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
        <!-- Lista de tickets -->
        <div class="lg:col-span-5 space-y-2">
          <h2 class="text-base font-semibold m-0">Tickets ({{ tickets().length }})</h2>
          @if (tickets().length === 0) {
            <p class="rounded-lg border border-black/10 bg-white p-4 text-xs text-neutral-600 m-0">
              Nenhum atendimento aberto no momento.
            </p>
          } @else {
            @for (t of tickets(); track t.id) {
              <button
                type="button"
                class="w-full text-left rounded-lg border bg-white p-3.5 space-y-1 hover:border-emerald-700"
                [class.border-emerald-800]="selectedTicket()?.id === t.id"
                [class.border-black/10]="selectedTicket()?.id !== t.id"
                (click)="selectTicket(t)"
              >
                <div class="flex justify-between gap-2 text-xs">
                  <strong class="font-mono">{{ t.public_protocol }}</strong>
                  <span class="rounded bg-neutral-100 px-2 py-0.5 font-medium">{{ t.status }}</span>
                </div>
                <div class="text-sm font-medium">{{ t.subject }}</div>
                <div class="text-[11px] text-neutral-600">
                  {{ t.category }}
                  @if (t.order_public_number) { · Pedido {{ t.order_public_number }} }
                  @if (t.requester_email) { · {{ t.requester_email }} }
                </div>
              </button>
            }
          }
        </div>

        <!-- Detalhe do ticket selecionado -->
        <div class="lg:col-span-7 space-y-4">
          @if (selectedTicket(); as t) {
            <div class="rounded-lg border border-black/10 bg-white p-4 space-y-4">
              <div class="flex flex-wrap justify-between gap-2 border-b border-black/10 pb-2">
                <div>
                  <h2 class="text-base font-semibold m-0">{{ t.public_protocol }} — {{ t.subject }}</h2>
                  <p class="text-xs text-neutral-600 m-0">Estado: {{ t.status }} · Categoria: {{ t.category }}</p>
                </div>
              </div>

              <ol class="list-none p-0 m-0 space-y-2">
                @for (m of t.messages; track m.id) {
                  <li class="rounded border border-black/10 p-3 text-xs space-y-1"
                      [class.bg-emerald-50]="m.actor_type === 'STAFF'"
                      [class.bg-neutral-50]="m.actor_type !== 'STAFF'">
                    <div class="flex justify-between text-[11px] text-neutral-600">
                      <strong>{{ m.actor_type }}</strong>
                      <span>{{ m.created_at | date: 'dd/MM/yyyy HH:mm' }}</span>
                    </div>
                    <p class="m-0 whitespace-pre-line">{{ m.body }}</p>
                  </li>
                }
              </ol>

              <div class="space-y-2 border-t border-black/10 pt-3">
                <textarea
                  rows="3"
                  aria-label="Resposta ao cliente"
                  placeholder="Responder ao cliente..."
                  class="w-full rounded border border-black/20 p-2 text-xs"
                  [(ngModel)]="replyBody"
                ></textarea>

                <div class="flex flex-wrap items-center gap-2">
                  <select
                    aria-label="Aviso seletivo por e-mail"
                    class="rounded border border-black/20 bg-white px-2 py-1.5 text-xs"
                    [(ngModel)]="notifyTrigger"
                  >
                    <option value="">Sem e-mail (apenas em Meus Pedidos)</option>
                    <option value="ADDRESS_CORRECTION_REQUIRED">E-mail seletivo: correção de endereço</option>
                    <option value="DELIVERY_INCIDENT_ACTION">E-mail seletivo: ocorrência de entrega</option>
                    <option value="STOCK_UNAVAILABILITY_DECISION">E-mail seletivo: decisão de indisponibilidade</option>
                    <option value="AGENCY_PICKUP_REQUIRED">E-mail seletivo: retirada em agência</option>
                    <option value="LEGAL_ORDER_CONFIRMATION">E-mail legal: confirmação obrigatória</option>
                  </select>
                  <button
                    mat-flat-button
                    type="button"
                    [disabled]="busy() || !replyBody.trim()"
                    (click)="sendReply(t.id)"
                  >
                    Enviar resposta
                  </button>
                </div>
              </div>

              @if (t.status !== 'RESOLVED') {
                <div class="grid grid-cols-1 sm:grid-cols-3 gap-2 border-t border-black/10 pt-3">
                  <input
                    type="text"
                    aria-label="Resumo obrigatório da resolução"
                    placeholder="Resumo obrigatório da resolução"
                    class="sm:col-span-2 rounded border border-black/20 px-2.5 py-1.5 text-xs"
                    [(ngModel)]="resolutionSummary"
                  />
                  <button
                    mat-stroked-button
                    type="button"
                    [disabled]="busy() || !resolutionSummary.trim()"
                    (click)="resolveTicket(t.id)"
                  >
                    Encerrar ticket
                  </button>
                </div>
              }
            </div>
          }

          <!-- Outbox de notificacoes seletivas -->
          <section class="rounded-lg border border-black/10 bg-white p-4 space-y-3">
            <h2 class="text-base font-semibold m-0">Fila de E-mails Seletivos (Outbox LOG-08)</h2>
            @if (outbox().length === 0) {
              <p class="text-xs text-neutral-500 m-0">Nenhuma notificação seletiva registrada.</p>
            } @else {
              <ul class="divide-y divide-black/10 list-none p-0 m-0 text-xs">
                @for (item of outbox(); track item.id) {
                  <li class="py-2.5 flex flex-wrap items-center justify-between gap-2">
                    <div class="space-y-0.5">
                      <div class="font-medium">{{ item.subject }}</div>
                      <div class="text-neutral-600">
                        {{ item.recipient_email }} · {{ item.trigger_type }} · Tentativas: {{ item.attempts }}
                      </div>
                      @if (item.last_error) {
                        <div class="text-red-800">{{ item.last_error }}</div>
                      }
                    </div>
                    <div class="flex items-center gap-2">
                      <span
                        class="rounded px-2 py-0.5 font-medium"
                        [class.bg-red-100]="item.status === 'FAILED_FINAL'"
                        [class.text-red-900]="item.status === 'FAILED_FINAL'"
                        [class.bg-emerald-100]="item.status === 'SENT'"
                        [class.text-emerald-900]="item.status === 'SENT'"
                        [class.bg-amber-100]="item.status === 'PENDING'"
                      >
                        {{ item.status }}
                      </span>
                      @if (item.status !== 'SENT') {
                        <button
                          mat-stroked-button
                          type="button"
                          [disabled]="busy()"
                          (click)="resendOutbox(item.id)"
                        >
                          Reenviar
                        </button>
                      }
                    </div>
                  </li>
                }
              </ul>
            }
          </section>
        </div>
      </div>
    </section>
  `,
})
export class AdminSupportPage implements OnInit {
  private readonly ops = inject(AdminOperationsService);

  protected readonly tickets = signal<SupportTicketDto[]>([]);
  protected readonly selectedTicket = signal<SupportTicketDto | null>(null);
  protected readonly outbox = signal<EmailOutboxRecordDto[]>([]);
  protected readonly busy = signal(false);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly feedbackMessage = signal<string | null>(null);

  protected replyBody = '';
  protected notifyTrigger: EmailNotificationTrigger | '' = '';
  protected resolutionSummary = '';

  async ngOnInit(): Promise<void> {
    await this.loadAll();
  }

  protected async loadAll(): Promise<void> {
    this.errorMessage.set(null);
    try {
      const [tResp, oResp] = await Promise.all([
        this.ops.listTickets(),
        this.ops.listEmailOutbox(),
      ]);
      this.tickets.set(tResp.items);
      this.outbox.set(oResp.items);
      const current = this.selectedTicket();
      if (current) {
        this.selectedTicket.set(tResp.items.find((x) => x.id === current.id) ?? null);
      }
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    }
  }

  protected selectTicket(ticket: SupportTicketDto): void {
    this.selectedTicket.set(ticket);
    this.feedbackMessage.set(null);
  }

  protected async sendReply(ticketId: string): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      const resp = await this.ops.replyTicket(
        ticketId,
        this.replyBody.trim(),
        this.notifyTrigger || null,
      );
      this.replyBody = '';
      this.notifyTrigger = '';
      this.selectedTicket.set(resp.ticket);
      await this.loadAll();
      this.feedbackMessage.set(
        resp.enqueued_notification
          ? 'Resposta registrada e e-mail seletivo enfileirado no outbox.'
          : 'Resposta registrada na área do cliente (Meus Pedidos).',
      );
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }

  protected async resolveTicket(ticketId: string): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      const updated = await this.ops.updateTicketStatus(
        ticketId,
        'RESOLVED',
        this.resolutionSummary.trim(),
      );
      this.resolutionSummary = '';
      this.selectedTicket.set(updated);
      await this.loadAll();
      this.feedbackMessage.set('Ticket encerrado com resumo registrado.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }

  protected async resendOutbox(outboxId: string): Promise<void> {
    this.busy.set(true);
    this.errorMessage.set(null);
    try {
      await this.ops.resendEmailNotification(outboxId);
      await this.loadAll();
      this.feedbackMessage.set('Reenvio manual auditado reagendado no outbox.');
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busy.set(false);
    }
  }
}
