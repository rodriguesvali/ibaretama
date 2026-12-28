import { Routes } from '@angular/router';

import { adminOnlyGuard } from '../../core/auth/auth.guards';

export const ADMIN_ROUTES: Routes = [
  {
    path: '',
    loadComponent: () =>
      import('../../layouts/admin/admin-layout').then((m) => m.AdminLayout),
    children: [
      {
        path: '',
        pathMatch: 'full',
        title: 'Painel — Ibaretama Admin',
        loadComponent: () => import('./admin-dashboard').then((m) => m.AdminDashboard),
      },
      {
        path: 'pedidos',
        title: 'Pedidos e Expedição — Ibaretama Admin',
        loadComponent: () =>
          import('./operations/admin-orders-page').then((m) => m.AdminOrdersPage),
      },
      {
        path: 'expedicao',
        title: 'Expedição — Ibaretama Admin',
        loadComponent: () =>
          import('./operations/admin-orders-page').then((m) => m.AdminOrdersPage),
      },
      {
        path: 'atendimento',
        title: 'Atendimento — Ibaretama Admin',
        loadComponent: () =>
          import('./operations/admin-support-page').then((m) => m.AdminSupportPage),
      },
      {
        path: 'financeiro',
        title: 'Financeiro — Ibaretama Admin',
        canActivate: [adminOnlyGuard],
        loadComponent: () =>
          import('./operations/admin-financial-page').then((m) => m.AdminFinancialPage),
      },
      {
        path: 'usuarios',
        title: 'Usuários — Ibaretama Admin',
        canActivate: [adminOnlyGuard],
        loadComponent: () =>
          import('./users/admin-users-page').then((m) => m.AdminUsersPage),
      },
      {
        path: 'estoque',
        title: 'Estoque — Ibaretama Admin',
        loadComponent: () =>
          import('./inventory/admin-inventory-page').then((m) => m.AdminInventoryPage),
      },
      {
        path: 'produtos',
        title: 'Produtos — Ibaretama Admin',
        loadComponent: () =>
          import('./products/admin-products-list').then((m) => m.AdminProductsList),
      },
      {
        path: 'produtos/novo',
        title: 'Novo Produto — Ibaretama Admin',
        loadComponent: () =>
          import('./products/admin-product-form').then((m) => m.AdminProductForm),
      },
      {
        path: 'produtos/:id',
        title: 'Editar Produto — Ibaretama Admin',
        loadComponent: () =>
          import('./products/admin-product-form').then((m) => m.AdminProductForm),
      },
      {
        path: 'stands',
        title: 'Stands — Ibaretama Admin',
        loadComponent: () =>
          import('./stands/admin-stands-list').then((m) => m.AdminStandsList),
      },
      {
        path: 'stands/novo',
        title: 'Novo Stand — Ibaretama Admin',
        loadComponent: () =>
          import('./stands/admin-stand-form').then((m) => m.AdminStandForm),
      },
      {
        path: 'stands/:id',
        title: 'Editar Stand — Ibaretama Admin',
        loadComponent: () =>
          import('./stands/admin-stand-form').then((m) => m.AdminStandForm),
      },
    ],
  },
];
