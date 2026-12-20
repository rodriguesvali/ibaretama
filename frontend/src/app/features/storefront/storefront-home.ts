import { Component } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatCardModule } from '@angular/material/card';
import { RouterLink } from '@angular/router';

@Component({
  selector: 'app-storefront-home',
  imports: [MatCardModule, MatButtonModule, RouterLink],
  template: `
    <section class="flex flex-col gap-4">
      <mat-card appearance="outlined" class="p-4">
        <mat-card-header>
          <mat-card-title>
            <h1 class="text-2xl font-medium m-0">Ibaretama — Suculentas</h1>
          </mat-card-title>
          <mat-card-subtitle>Vitrine de stands e catálogo em preparação</mat-card-subtitle>
        </mat-card-header>

        <mat-card-content class="mt-4">
          <p class="text-sm">
            Fundação da loja ativa. Catálogo, stands e autenticação Google serão disponibilizados
            nas próximas entregas.
          </p>
        </mat-card-content>

        <mat-card-actions class="mt-4">
          <a mat-flat-button routerLink="/catalogo">Explorar catálogo</a>
        </mat-card-actions>
      </mat-card>
    </section>
  `,
})
export class StorefrontHome {}
