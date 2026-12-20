import { HttpInterceptorFn } from '@angular/common/http';
import { inject } from '@angular/core';

import { AuthService } from '../auth/auth.service';

const MUTATING_METHODS = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);

function isSameOriginApiRequest(url: string): boolean {
  return url.startsWith('/api/');
}

export const csrfInterceptor: HttpInterceptorFn = (req, next) => {
  if (!isSameOriginApiRequest(req.url)) {
    return next(req);
  }

  const authService = inject(AuthService);
  const csrfToken = authService.csrfToken();

  let cloned = req.clone({ withCredentials: true });
  if (MUTATING_METHODS.has(req.method.toUpperCase()) && csrfToken) {
    cloned = cloned.clone({
      setHeaders: {
        'X-CSRF-Token': csrfToken,
      },
    });
  }

  return next(cloned);
};
