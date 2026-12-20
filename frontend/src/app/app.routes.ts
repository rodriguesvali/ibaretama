import { Routes } from '@angular/router';

import { authGuard, staffGuard } from './core/auth/auth.guards';

export const routes: Routes = [
  {
    path: 'admin',
    canActivate: [staffGuard],
    loadChildren: () =>
      import('./features/admin/admin.routes').then((m) => m.ADMIN_ROUTES),
  },
  {
    path: '',
    loadComponent: () =>
      import('./layouts/storefront/storefront-layout').then((m) => m.StorefrontLayout),
    children: [
      {
        path: '',
        pathMatch: 'full',
        title: 'Ibaretama — Suculentas',
        loadComponent: () =>
          import('./features/storefront/storefront-home').then((m) => m.StorefrontHome),
      },
      {
        path: 'catalogo',
        title: 'Catálogo — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/storefront-home').then((m) => m.StorefrontHome),
      },
      {
        path: 'stands/:slug',
        title: 'Stand — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/storefront-home').then((m) => m.StorefrontHome),
      },
      {
        path: 'produtos/:slug',
        title: 'Produto — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/storefront-home').then((m) => m.StorefrontHome),
      },
      {
        path: 'entrar',
        title: 'Entrar — Ibaretama',
        loadComponent: () =>
          import('./features/auth/login-page').then((m) => m.LoginPage),
      },
      {
        path: 'conta',
        canActivate: [authGuard],
        title: 'Minha conta — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/storefront-home').then((m) => m.StorefrontHome),
      },
    ],
  },
  {
    path: '**',
    redirectTo: '',
  },
];
