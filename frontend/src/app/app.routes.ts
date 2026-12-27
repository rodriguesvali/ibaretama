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
        title: 'Ibaretama — Jardim das Suculentas',
        loadComponent: () =>
          import('./features/storefront/storefront-home').then((m) => m.StorefrontHome),
      },
      {
        path: 'catalogo',
        title: 'Catálogo — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/catalog-list').then((m) => m.CatalogList),
      },
      {
        path: 'stands/:slug',
        title: 'Stand — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/stand-detail').then((m) => m.StandDetail),
      },
      {
        path: 'produtos/:slug',
        title: 'Produto — Ibaretama',
        loadComponent: () =>
          import('./features/storefront/product-detail').then((m) => m.ProductDetail),
      },
      {
        path: 'carrinho',
        title: 'Carrinho — Ibaretama',
        loadComponent: () =>
          import('./features/checkout/cart-page').then((m) => m.CartPage),
      },
      {
        path: 'checkout',
        canActivate: [authGuard],
        title: 'Checkout — Ibaretama',
        loadComponent: () =>
          import('./features/checkout/checkout-page').then((m) => m.CheckoutPage),
      },
      {
        path: 'checkout/retorno',
        canActivate: [authGuard],
        title: 'Retorno do pagamento — Ibaretama',
        loadComponent: () =>
          import('./features/checkout/checkout-return-page').then(
            (m) => m.CheckoutReturnPage,
          ),
      },
      {
        path: 'meus-pedidos',
        canActivate: [authGuard],
        title: 'Meus pedidos — Ibaretama',
        loadComponent: () =>
          import('./features/orders/my-orders-page').then((m) => m.MyOrdersPage),
      },
      {
        path: 'meus-pedidos/:id',
        canActivate: [authGuard],
        title: 'Detalhes do pedido — Ibaretama',
        loadComponent: () =>
          import('./features/orders/order-detail-page').then((m) => m.OrderDetailPage),
      },
      {
        path: 'entrar',
        title: 'Entrar — Ibaretama',
        loadComponent: () =>
          import('./features/auth/login-page').then((m) => m.LoginPage),
      },
      {
        path: 'politica-devolucao',
        title: 'Envio e Devoluções — Ibaretama',
        loadComponent: () =>
          import('./features/institutional/return-policy-page').then(
            (m) => m.ReturnPolicyPage,
          ),
      },
      {
        path: 'privacidade',
        title: 'Privacidade (LGPD) — Ibaretama',
        loadComponent: () =>
          import('./features/institutional/privacy-page').then((m) => m.PrivacyPage),
      },
      {
        path: 'ajuda-acesso',
        title: 'Ajuda de Acesso — Ibaretama',
        loadComponent: () =>
          import('./features/institutional/access-help-page').then((m) => m.AccessHelpPage),
      },
      {
        path: 'conta',
        redirectTo: 'meus-pedidos',
        pathMatch: 'full',
      },
    ],
  },
  {
    path: '**',
    redirectTo: '',
  },
];
