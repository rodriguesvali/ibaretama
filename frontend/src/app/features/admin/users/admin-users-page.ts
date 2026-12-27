import { DatePipe } from '@angular/common';
import { HttpClient, HttpParams } from '@angular/common/http';
import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { firstValueFrom } from 'rxjs';

import { Role } from '../../../core/auth/auth.models';
import { AuthService } from '../../../core/auth/auth.service';
import { extractProblemDetail } from '../../../shared/format-brl';

export type UserRoleFilter = 'STAFF' | 'ADMIN' | 'MANAGER' | 'CUSTOMER' | 'ALL';

export interface AdminUserDto {
  id: string;
  role: Role;
  is_active: boolean;
  full_name: string;
  contact_email: string | null;
  created_at: string;
}

const API_BASE = '/api/v1';
const PAGE_SIZE = 50;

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

      <!-- Filtros por perfil e busca no servidor (escala para milhares de clientes) -->
      <section
        aria-label="Filtros de usuários"
        class="rounded-lg border border-black/10 bg-white p-4 space-y-3"
      >
        <div class="flex flex-wrap gap-2" role="group" aria-label="Filtrar por perfil">
          @for (tab of filterTabs; track tab.value) {
            <button
              type="button"
              [attr.data-testid]="'filter-role-' + tab.value"
              [attr.aria-pressed]="roleFilter() === tab.value"
              class="rounded-full px-3 py-1.5 text-xs font-medium border transition cursor-pointer"
              [class.bg-emerald-900]="roleFilter() === tab.value"
              [class.text-white]="roleFilter() === tab.value"
              [class.border-emerald-900]="roleFilter() === tab.value"
              [class.bg-white]="roleFilter() !== tab.value"
              [class.text-neutral-800]="roleFilter() !== tab.value"
              [class.border-black/20]="roleFilter() !== tab.value"
              (click)="selectRoleFilter(tab.value)"
            >
              {{ tab.label }}
            </button>
          }
        </div>

        <form class="flex flex-col sm:flex-row gap-2" (submit)="onSearchSubmit($event)">
          <label for="users-search-input" class="sr-only">Buscar por nome ou e-mail</label>
          <input
            id="users-search-input"
            type="search"
            data-testid="users-search-input"
            placeholder="Buscar por nome ou e-mail (ex.: rodriguesvali@gmail.com)"
            class="flex-1 rounded border border-black/20 px-3 py-2 text-sm"
            [value]="searchInput()"
            (input)="searchInput.set($any($event.target).value)"
          />
          <div class="flex gap-2">
            <button
              mat-flat-button
              type="submit"
              data-testid="users-search-submit"
              [disabled]="loading()"
            >
              Buscar
            </button>
            @if (searchInput().trim() || appliedSearch()) {
              <button
                mat-stroked-button
                type="button"
                data-testid="users-search-clear"
                [disabled]="loading()"
                (click)="clearSearch()"
              >
                Limpar
              </button>
            }
          </div>
        </form>
      </section>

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
          Nenhum usuário encontrado para o filtro atual.
          @if (roleFilter() === 'STAFF') {
            Para localizar um cliente e promovê-lo, use a aba <strong>Clientes</strong> ou busque pelo e-mail acima.
          }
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

        <nav
          aria-label="Paginação de usuários"
          class="flex items-center justify-between pt-2 text-xs text-neutral-600"
        >
          <span>Exibindo {{ users().length }} registro(s) nesta página</span>
          <div class="flex gap-2">
            <button
              mat-stroked-button
              type="button"
              [disabled]="loading() || offset() === 0"
              (click)="previousPage()"
            >
              Anterior
            </button>
            <button
              mat-stroked-button
              type="button"
              [disabled]="loading() || users().length < pageSize"
              (click)="nextPage()"
            >
              Próxima
            </button>
          </div>
        </nav>
      }
    </section>
  `,
})
export class AdminUsersPage implements OnInit {
  private readonly http = inject(HttpClient);
  protected readonly auth = inject(AuthService);

  protected readonly pageSize = PAGE_SIZE;
  protected readonly filterTabs: ReadonlyArray<{ value: UserRoleFilter; label: string }> = [
    { value: 'STAFF', label: 'Equipe (ADMIN e MANAGER)' },
    { value: 'ADMIN', label: 'Somente ADMIN' },
    { value: 'MANAGER', label: 'Somente MANAGER' },
    { value: 'CUSTOMER', label: 'Clientes' },
    { value: 'ALL', label: 'Todos' },
  ];

  // Defaults to STAFF so administrative accounts stay separated from thousands of customers
  protected readonly roleFilter = signal<UserRoleFilter>('STAFF');
  protected readonly searchInput = signal('');
  protected readonly appliedSearch = signal('');
  protected readonly offset = signal(0);

  protected readonly users = signal<AdminUserDto[]>([]);
  protected readonly roleDrafts = signal<Record<string, Role>>({});
  protected readonly loading = signal(true);
  protected readonly busyUserId = signal<string | null>(null);
  protected readonly errorMessage = signal<string | null>(null);
  protected readonly feedbackMessage = signal<string | null>(null);

  async ngOnInit(): Promise<void> {
    await this.loadUsers();
  }

  protected async selectRoleFilter(role: UserRoleFilter): Promise<void> {
    this.roleFilter.set(role);
    this.offset.set(0);
    await this.loadUsers();
  }

  protected async onSearchSubmit(event: Event): Promise<void> {
    event.preventDefault();
    const term = this.searchInput().trim();
    this.appliedSearch.set(term);
    // Searching by email/name switches from STAFF-only to ALL when user is looking up someone specific
    if (term && this.roleFilter() === 'STAFF') {
      this.roleFilter.set('ALL');
    }
    this.offset.set(0);
    await this.loadUsers();
  }

  protected async clearSearch(): Promise<void> {
    this.searchInput.set('');
    this.appliedSearch.set('');
    this.offset.set(0);
    await this.loadUsers();
  }

  protected async previousPage(): Promise<void> {
    this.offset.update((v) => Math.max(0, v - PAGE_SIZE));
    await this.loadUsers();
  }

  protected async nextPage(): Promise<void> {
    this.offset.update((v) => v + PAGE_SIZE);
    await this.loadUsers();
  }

  protected async loadUsers(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      let params = new HttpParams()
        .set('limit', String(PAGE_SIZE))
        .set('offset', String(this.offset()));
      if (this.roleFilter() !== 'ALL') {
        params = params.set('role', this.roleFilter());
      }
      if (this.appliedSearch()) {
        params = params.set('q', this.appliedSearch());
      }

      const list = await firstValueFrom(
        this.http.get<AdminUserDto[]>(`${API_BASE}/admin/users`, {
          withCredentials: true,
          params,
        }),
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
      this.feedbackMessage.set(
        `Perfil de ${user.full_name} atualizado para ${targetRole}. As sessões ativas desse usuário foram revogadas — basta entrar novamente com o Google.`,
      );
      await this.loadUsers();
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
