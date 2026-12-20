import { Routes } from '@angular/router';

import { AdminDashboard } from './admin-dashboard';
import { AdminInventoryPage } from './inventory/admin-inventory-page';
import { AdminProductForm } from './products/admin-product-form';
import { AdminProductsList } from './products/admin-products-list';
import { AdminStandForm } from './stands/admin-stand-form';
import { AdminStandsList } from './stands/admin-stands-list';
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
