import { HttpClient, HttpErrorResponse } from '@angular/common/http';
import { Injectable, computed, inject, signal } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import {
  AuthConfigResponse,
  CustomerProfileDto,
  MeResponse,
  UserDto,
} from './auth.models';

const API_BASE = '/api/v1';

@Injectable({ providedIn: 'root' })
export class AuthService {
  private readonly http = inject(HttpClient);

  // Session state is kept strictly in memory via Signals — never persisted in localStorage (ADR-023).
  private readonly userState = signal<UserDto | null>(null);
  private readonly profileState = signal<CustomerProfileDto | null>(null);
  private readonly csrfTokenState = signal<string | null>(null);
  private readonly initializedState = signal(false);
  private inFlightSessionPromise: Promise<boolean> | null = null;

  readonly user = this.userState.asReadonly();
  readonly profile = this.profileState.asReadonly();
  readonly csrfToken = this.csrfTokenState.asReadonly();
  readonly initialized = this.initializedState.asReadonly();

  readonly isAuthenticated = computed(() => this.userState() !== null);
  readonly isStaff = computed(() => {
    const role = this.userState()?.role;
    return role === 'ADMIN' || role === 'MANAGER';
  });
  readonly isAdmin = computed(() => this.userState()?.role === 'ADMIN');

  async ensureSessionLoaded(): Promise<boolean> {
    if (this.initializedState()) {
      return this.isAuthenticated();
    }
    return this.loadSession();
  }

  async loadSession(): Promise<boolean> {
    if (this.inFlightSessionPromise) {
      return this.inFlightSessionPromise;
    }
    this.inFlightSessionPromise = (async () => {
      try {
        const response = await firstValueFrom(
          this.http.get<MeResponse>(`${API_BASE}/me`, { withCredentials: true }),
        );
        this.applySession(response);
        return true;
      } catch (error) {
        // Only finalize initialization on explicit 401; transient 5xx/offline stays retryable.
        if (error instanceof HttpErrorResponse && error.status === 401) {
          this.clearSession();
        }
        return false;
      } finally {
        this.inFlightSessionPromise = null;
      }
    })();
    return this.inFlightSessionPromise;
  }

  async getAuthConfig(): Promise<AuthConfigResponse> {
    return firstValueFrom(
      this.http.get<AuthConfigResponse>(`${API_BASE}/auth/config`),
    );
  }

  async loginWithGoogle(idToken: string, nonce?: string): Promise<MeResponse> {
    const response = await firstValueFrom(
      this.http.post<MeResponse>(
        `${API_BASE}/auth/google`,
        { id_token: idToken, nonce: nonce ?? null },
        { withCredentials: true },
      ),
    );
    this.applySession(response);
    return response;
  }

  async logout(): Promise<void> {
    try {
      await firstValueFrom(
        this.http.post<void>(`${API_BASE}/auth/logout`, {}, { withCredentials: true }),
      );
    } finally {
      this.clearSession();
    }
  }

  private applySession(response: MeResponse): void {
    this.userState.set(response.user);
    this.profileState.set(response.profile);
    this.csrfTokenState.set(response.csrf_token);
    this.initializedState.set(true);
  }

  private clearSession(): void {
    this.userState.set(null);
    this.profileState.set(null);
    this.csrfTokenState.set(null);
    this.initializedState.set(true);
  }
}
