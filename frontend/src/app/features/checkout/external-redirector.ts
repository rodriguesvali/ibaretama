import { InjectionToken } from '@angular/core';

export const EXTERNAL_REDIRECTOR = new InjectionToken<(url: string) => void>(
  'EXTERNAL_REDIRECTOR',
  {
    providedIn: 'root',
    factory: () => (url: string) => {
      if (typeof window !== 'undefined') {
        window.location.assign(url);
      }
    },
  },
);
