import { Routes } from '@angular/router';

import { AdminDashboard } from './admin-dashboard';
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
    ],
  },
];
