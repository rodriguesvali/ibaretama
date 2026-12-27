import { Routes } from '@angular/router';

import { adminOnlyGuard } from '../../core/auth/auth.guards';
import { AdminDashboard } from './admin-dashboard';
import { AdminInventoryPage } from './inventory/admin-inventory-page';
import { AdminFinancialPage } from './operations/admin-financial-page';
import { AdminOrdersPage } from './operations/admin-orders-page';
import { AdminSupportPage } from './operations/admin-support-page';
import { AdminProductForm } from './products/admin-product-form';
import { AdminProductsList } from './products/admin-products-list';
import { AdminStandForm } from './stands/admin-stand-form';
import { AdminStandsList } from './stands/admin-stands-list';
import { AdminUsersPage } from './users/admin-users-page';
import { AdminLayout } from '../../layouts/admin/admin-layout';

export const ADMIN_ROUTES: Routes = [
  {
    path: '',
    component: AdminLayout,
    children: [
      {
        path: '',
        pathMatch: 'full',
        title: 'Painel — Ibaretama Admin',
        component: AdminDashboard,
      },
      {
        path: 'pedidos',
        title: 'Pedidos e Expedição — Ibaretama Admin',
        component: AdminOrdersPage,
      },
      {
        path: 'expedicao',
        title: 'Expedição — Ibaretama Admin',
        component: AdminOrdersPage,
      },
      {
        path: 'atendimento',
        title: 'Atendimento — Ibaretama Admin',
        component: AdminSupportPage,
      },
      {
        path: 'financeiro',
        title: 'Financeiro — Ibaretama Admin',
        canActivate: [adminOnlyGuard],
        component: AdminFinancialPage,
      },
      {
        path: 'usuarios',
        title: 'Usuários — Ibaretama Admin',
        canActivate: [adminOnlyGuard],
        component: AdminUsersPage,
      },
      {
        path: 'estoque',
        title: 'Estoque — Ibaretama Admin',
        component: AdminInventoryPage,
      },
      {
        path: 'produtos',
        title: 'Produtos — Ibaretama Admin',
        component: AdminProductsList,
      },
      {
        path: 'produtos/novo',
        title: 'Novo Produto — Ibaretama Admin',
        component: AdminProductForm,
      },
      {
        path: 'produtos/:id',
        title: 'Editar Produto — Ibaretama Admin',
        component: AdminProductForm,
      },
      {
        path: 'stands',
        title: 'Stands — Ibaretama Admin',
        component: AdminStandsList,
      },
      {
        path: 'stands/novo',
        title: 'Novo Stand — Ibaretama Admin',
        component: AdminStandForm,
      },
      {
        path: 'stands/:id',
        title: 'Editar Stand — Ibaretama Admin',
        component: AdminStandForm,
      },
    ],
  },
];
