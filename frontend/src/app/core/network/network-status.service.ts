import { Injectable, OnDestroy, signal } from '@angular/core';

/**
 * UX-06 / ADR-029: Honest connectivity state without PWA or optimistic offline writes.
 * Alerts users immediately when offline so actions never simulate success without server confirmation.
 */
@Injectable({ providedIn: 'root' })
export class NetworkStatusService implements OnDestroy {
  private readonly onlineState = signal<boolean>(
    typeof navigator === 'undefined' ? true : navigator.onLine,
  );
  readonly isOnline = this.onlineState.asReadonly();

  private readonly handleOnline = () => this.onlineState.set(true);
  private readonly handleOffline = () => this.onlineState.set(false);

  constructor() {
    if (typeof window !== 'undefined') {
      window.addEventListener('online', this.handleOnline);
      window.addEventListener('offline', this.handleOffline);
    }
  }

  ngOnDestroy(): void {
    if (typeof window !== 'undefined') {
      window.removeEventListener('online', this.handleOnline);
      window.removeEventListener('offline', this.handleOffline);
    }
  }

  /** Exposed strictly for deterministic unit tests. */
  setOnlineForTesting(online: boolean): void {
    this.onlineState.set(online);
  }
}
