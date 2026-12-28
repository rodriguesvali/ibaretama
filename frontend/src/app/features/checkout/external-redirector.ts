import { InjectionToken } from '@angular/core';

export const EXTERNAL_REDIRECTOR = new InjectionToken<(url: string) => void>(
  'EXTERNAL_REDIRECTOR',
  {
    providedIn: 'root',
    factory: () => (url: string) => {
      if (typeof window === 'undefined') {
        return;
      }
      const parsed = new URL(url);
      const isAllowedLocalHttp =
        parsed.protocol === 'http:' &&
        (parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1');
      if (parsed.protocol !== 'https:' && !isAllowedLocalHttp) {
        throw new Error('URL de redirecionamento externo inválida.');
      }
      window.location.assign(parsed.href);
    },
  },
);
