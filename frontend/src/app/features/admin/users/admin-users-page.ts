import { DatePipe } from '@angular/common';
import { HttpClient } from '@angular/common/http';
import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { firstValueFrom } from 'rxjs';

import { Role } from '../../../core/auth/auth.models';
import { AuthService } from '../../../core/auth/auth.service';
import { extractProblemDetail } from '../../../shared/format-brl';

export interface AdminUserDto {
  id: string;
  role: Role;
  is_active: boolean;
  full_name: string;
  contact_email: string | null;
  created_at: string;
}

const API_BASE = '/api/v1';

@Component({
  selector: 'app-admin-users-page',
  imports: [DatePipe, MatButtonModule],
  template: `
    <section class="space-y-6">
      <header class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-2xl font-semibold m-0">Usuários e Perfis (ADMIN)</h1>
          <p class="text-sm text-neutral-600 m-0 mt-1">
            Gerencie permissões de acesso (ADR-006 / LOG-07). Ao alterar o perfil de um usuário,
            todas as sessões ativas dele são revogadas automaticamente e a alteração é auditada.
          </p>
        </div>

        <button mat-stroked-button type="button" [disabled]="loading()" (click)="loadUsers()">
          Atualizar lista
        </button>
      </header>

      <div class="rounded-lg border border-sky-200 bg-sky-50 p-3.5 text-xs text-sky-950 space-y-1">
        <p class="font-semibold m-0">Matriz de perfis (ADR-006):</p>
        <ul class="list-disc pl-5 m-0 space-y-0.5">
          <li><strong>CUSTOMER:</strong> compras e acompanhamento dos próprios pedidos.</li>
          <li><strong>MANAGER:</strong> catálogo, fotos, kits, stands, estoque, pedidos, expedição e atendimento (sem acesso a custos, financeiro, CSV ou autorização de estornos).</li>
          <li><strong>ADMIN:</strong> acesso integral, usuários, custos, financeiro operacional, CSV e autorização/execução de estornos.</li>
        </ul>
      </div>

      @if (feedbackMessage()) {
        <div
          role="status"
          data-testid="users-feedback"
          class="rounded border border-emerald-300 bg-emerald-50 p-3 text-xs text-emerald-950"
        >
          {{ feedbackMessage() }}
        </div>
      }

      @if (errorMessage()) {
        <div
          role="alert"
          data-testid="users-error"
          class="rounded border border-red-300 bg-red-50 p-3 text-xs text-red-900"
        >
          {{ errorMessage() }}
        </div>
      }

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-2">
          <div class="h-20 rounded-lg bg-neutral-200 animate-pulse"></div>
          <div class="h-20 rounded-lg bg-neutral-200 animate-pulse"></div>
        </div>
      } @else if (users().length === 0) {
        <p class="rounded-lg border border-black/10 bg-white p-4 text-sm text-neutral-600 m-0">
          Nenhum usuário encontrado.
        </p>
      } @else {
        <div class="space-y-3">
          @for (u of users(); track u.id) {
            <article
              data-testid="admin-user-card"
              class="rounded-lg border border-black/10 bg-white p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4"
            >
              <div class="space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <h2 class="text-base font-semibold m-0">{{ u.full_name }}</h2>
                  <span
                    data-testid="user-current-role"
                    class="rounded-full px-2.5 py-0.5 text-[11px] font-medium"
                    [class]="roleBadgeClass(u.role)"
                  >
                    {{ u.role }}
                  </span>
                  @if (isSelf(u.id)) {
                    <span class="rounded bg-neutral-100 border border-black/10 px-2 py-0.5 text-[11px] text-neutral-700">
                      Sua conta
                    </span>
                  }
                  @if (!u.is_active) {
                    <span class="rounded bg-red-100 text-red-900 px-2 py-0.5 text-[11px] font-medium">
                      Inativo
                    </span>
                  }
                </div>

                <p class="text-xs text-neutral-700 m-0">
                  {{ u.contact_email ?? 'E-mail não informado' }}
                </p>
                <p class="text-[11px] text-neutral-500 m-0">
                  Cadastrado em {{ u.created_at | date: 'dd/MM/yyyy HH:mm' }}
                </p>
              </div>

              <div class="flex flex-wrap items-center gap-2">
                <label class="sr-only" [attr.for]="'role-select-' + u.id">
                  Novo perfil para {{ u.full_name }}
                </label>
                <select
                  [id]="'role-select-' + u.id"
                  data-testid="user-role-select"
                  class="rounded border border-black/20 bg-white px-2.5 py-1.5 text-sm"
                  [disabled]="busyUserId() === u.id || isSelf(u.id)"
                  [value]="selectedRoleFor(u)"
                  (change)="onRoleDraftChange(u.id, $any($event.target).value)"
                >
                  <option value="CUSTOMER">CUSTOMER</option>
                  <option value="MANAGER">MANAGER</option>
                  <option value="ADMIN">ADMIN</option>
                </select>

                <button
                  mat-flat-button
                  type="button"
                  data-testid="save-user-role-btn"
                  [disabled]="
                    busyUserId() === u.id ||
                    isSelf(u.id) ||
                    selectedRoleFor(u) === u.role
                  "
                  (click)="saveRole(u)"
                >
                  {{ busyUserId() === u.id ? 'Salvando...' : 'Aplicar perfil' }}
                </button>
              </div>
            </article>
          }
        </div>
      }
    </section>
  `,
})
export class AdminUsersPage implements OnInit {
  private readonly http = inject(HttpClient);
  protected readonly auth = inject(AuthService);

  protected readonly users = signal<AdminUserDto[]>([]);
  protected readonly roleDrafts = signal<Record<string, Role>>({});
  protected readonly loading = signal(true);
  protected readonly busyUserId = signal<string | null>(null);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly feedbackMessage = signal<string | null>(null);

  async ngOnInit(): Promise<void> {
    await this.loadUsers();
  }

  protected async loadUsers(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      const list = await firstValueFrom(
        this.http.get<AdminUserDto[]>(`${API_BASE}/admin/users`, { withCredentials: true }),
      );
      this.users.set(list);
      const drafts: Record<string, Role> = {};
      for (const u of list) {
        drafts[u.id] = u.role;
      }
      this.roleDrafts.set(drafts);
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }

  protected isSelf(userId: string): boolean {
    return this.auth.user()?.id === userId;
  }

  protected selectedRoleFor(user: AdminUserDto): Role {
    return this.roleDrafts()[user.id] ?? user.role;
  }

  protected onRoleDraftChange(userId: string, role: string): void {
    if (role === 'ADMIN' || role === 'MANAGER' || role === 'CUSTOMER') {
      this.roleDrafts.update((curr) => ({ ...curr, [userId]: role }));
    }
  }

  protected async saveRole(user: AdminUserDto): Promise<void> {
    const targetRole = this.selectedRoleFor(user);
    if (targetRole === user.role) {
      return;
    }

    this.busyUserId.set(user.id);
    this.errorMessage.set(null);
    this.feedbackMessage.set(null);
    try {
      await firstValueFrom(
        this.http.patch(
          `${API_BASE}/admin/users/${user.id}/role`,
          { role: targetRole },
          { withCredentials: true },
        ),
      );
      this.users.update((list) =>
        list.map((item) => (item.id === user.id ? { ...item, role: targetRole } : item)),
      );
      this.feedbackMessage.set(
        `Perfil de ${user.full_name} atualizado para ${targetRole}. As sessões ativas desse usuário foram revogadas — basta entrar novamente com o Google.`,
      );
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.busyUserId.set(null);
    }
  }

  protected roleBadgeClass(role: Role): string {
    switch (role) {
      case 'ADMIN':
        return 'bg-emerald-900 text-white';
      case 'MANAGER':
        return 'bg-sky-100 text-sky-950 border border-sky-300';
      case 'CUSTOMER':
        return 'bg-neutral-100 text-neutral-800 border border-neutral-300';
    }
  }
}
