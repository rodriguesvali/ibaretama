import { Component } from '@angular/core';
import { MatCardModule } from '@angular/material/card';

@Component({
  selector: 'app-admin-dashboard',
  imports: [MatCardModule],
  template: `
    <section class="flex flex-col gap-4">
      <mat-card appearance="outlined" class="p-4">
        <mat-card-header>
          <mat-card-title>
            <h1 class="text-2xl font-medium m-0">Painel Administrativo</h1>
          </mat-card-title>
          <mat-card-subtitle>Área restrita — gestão mobile-first</mat-card-subtitle>
        </mat-card-header>

        <mat-card-content class="mt-4">
          <p class="text-sm">
            Layout administrativo carregado sob demanda (lazy loading). Controle de acesso RBAC será
            ativado no PR 1B.
          </p>
        </mat-card-content>
      </mat-card>
    </section>
  `,
})
export class AdminDashboard {}
