import { Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import { extractProblemDetail, standStatusLabel } from '../../../shared/format-brl';
import { AdminStandDto, StandStatus } from '../../stands/stands.models';
import { StandsService } from '../../stands/stands.service';

@Component({
  selector: 'app-admin-stands-list',
  imports: [RouterLink, FormsModule, MatButtonModule],
  template: `
    <section class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-2xl font-semibold m-0">Stands Virtuais</h1>
          <p class="text-sm text-neutral-600 mt-1 mb-0">
            Crie vitrines temáticas, ordene produtos manualmente e compartilhe o link público.
          </p>
        </div>

        <a mat-flat-button routerLink="/admin/stands/novo">Novo stand</a>
      </div>

      <div class="flex flex-wrap items-center gap-3 rounded-lg border border-black/10 bg-white p-3">
        <label class="flex items-center gap-2 text-xs font-medium text-neutral-700">
          Status:
          <select
            [(ngModel)]="statusFilter"
            (change)="loadStands()"
            class="rounded border border-neutral-300 px-3 py-1.5 text-sm bg-white"
          >
            <option value="">Todos</option>
            <option value="DRAFT">Rascunho</option>
            <option value="PUBLISHED">Publicado</option>
            <option value="SUSPENDED">Suspenso</option>
            <option value="CLOSED">Encerrado</option>
          </select>
        </label>
      </div>

      @if (loading()) {
        <div role="status" aria-busy="true" class="space-y-3">
          @for (item of [1, 2]; track item) {
            <div class="h-24 rounded-lg bg-neutral-200 animate-pulse"></div>
          }
        </div>
      } @else if (errorMessage()) {
        <div
          role="alert"
          class="rounded-lg border border-red-300 bg-red-50 p-4 text-sm text-red-900 space-y-2"
        >
          <p class="m-0">{{ errorMessage() }}</p>
          <button mat-stroked-button type="button" (click)="loadStands()">
            Tentar novamente
          </button>
        </div>
      } @else if (stands().length === 0) {
        <div
          role="status"
          class="rounded-lg border border-dashed border-neutral-300 bg-white p-8 text-center space-y-2"
        >
          <p class="text-sm font-medium m-0">Nenhum stand cadastrado.</p>
          <p class="text-xs text-neutral-600 m-0">
            Crie um stand rascunho para reunir plantas de um vídeo ou coleção especial.
          </p>
        </div>
      } @else {
        <ul role="list" class="list-none p-0 m-0 grid grid-cols-1 md:grid-cols-2 gap-3">
          @for (stand of stands(); track stand.id) {
            <li
              class="rounded-lg border border-black/10 bg-white p-3 flex gap-3 items-start justify-between"
            >
              <div class="flex gap-3 min-w-0">
                @if (stand.cover_url_300; as cover) {
                  <img
                    [src]="cover"
                    [alt]="stand.title"
                    class="w-20 h-16 rounded object-cover shrink-0 bg-neutral-100"
                    loading="lazy"
                  />
                } @else {
                  <div
                    class="w-20 h-16 rounded bg-neutral-100 border border-neutral-200 flex items-center justify-center text-[11px] text-neutral-500 shrink-0 text-center px-1"
                  >
                    Sem capa
                  </div>
                }

                <div class="min-w-0 space-y-1">
                  <span
                    class="inline-block rounded px-2 py-0.5 text-xs font-medium bg-emerald-50 text-emerald-900 border border-emerald-200"
                  >
                    {{ statusText(stand.status) }}
                  </span>
                  <h2 class="text-base font-medium m-0 truncate">{{ stand.title }}</h2>
                  <p class="text-xs text-neutral-600 m-0 truncate">/stands/{{ stand.slug }}</p>
                  <p class="text-xs text-neutral-700 m-0">{{ stand.items.length }} produto(s)</p>
                </div>
              </div>

              <a mat-stroked-button [routerLink]="['/admin/stands', stand.id]" class="shrink-0">
                Abrir
              </a>
            </li>
          }
        </ul>
      }
    </section>
  `,
})
export class AdminStandsList implements OnInit {
  private readonly standsService = inject(StandsService);

  protected readonly stands = signal<AdminStandDto[]>([]);
  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);
  protected statusFilter: '' | StandStatus = '';

  protected readonly statusText = standStatusLabel;

  async ngOnInit(): Promise<void> {
    await this.loadStands();
  }

  protected async loadStands(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      this.stands.set(
        await this.standsService.listAdminStands(this.statusFilter || undefined),
      );
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
