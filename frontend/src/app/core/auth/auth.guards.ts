import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';

import { AuthService } from './auth.service';

export const authGuard: CanActivateFn = async (_route, state) => {
  const auth = inject(AuthService);
  const router = inject(Router);

  const isLoggedIn = await auth.ensureSessionLoaded();
  if (isLoggedIn) {
    return true;
  }

  return router.createUrlTree(['/entrar'], {
    queryParams: { returnUrl: state.url },
  });
};

export const staffGuard: CanActivateFn = async (_route, state) => {
  const auth = inject(AuthService);
  const router = inject(Router);

  const isLoggedIn = await auth.ensureSessionLoaded();
  if (!isLoggedIn) {
    return router.createUrlTree(['/entrar'], {
      queryParams: { returnUrl: state.url },
    });
  }

  if (auth.isStaff()) {
    return true;
  }

  // Authenticated CUSTOMER has no access to /admin (backend enforces RBAC authoritatively).
  return router.createUrlTree(['/']);
};

export const adminOnlyGuard: CanActivateFn = async (_route, state) => {
  const auth = inject(AuthService);
  const router = inject(Router);

  const isLoggedIn = await auth.ensureSessionLoaded();
  if (!isLoggedIn) {
    return router.createUrlTree(['/entrar'], {
      queryParams: { returnUrl: state.url },
    });
  }

  if (auth.isAdmin()) {
    return true;
  }

  // Strictly ADMIN-only financial/cost routes: MANAGER redirects to /admin, CUSTOMER to /.
  return router.createUrlTree([auth.isStaff() ? '/admin' : '/']);
};
