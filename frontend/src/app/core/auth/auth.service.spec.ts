import { HttpClient, provideHttpClient, withInterceptors } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { firstValueFrom } from 'rxjs';

import { AuthService } from './auth.service';
import { MeResponse } from './auth.models';
import { csrfInterceptor } from '../http/csrf.interceptor';

const MOCK_ADMIN_SESSION: MeResponse = {
  user: {
    id: '11111111-1111-1111-1111-111111111111',
    role: 'ADMIN',
    is_active: true,
    created_at: '2026-12-20T12:00:00Z',
  },
  profile: {
    id: '22222222-2222-2222-2222-222222222222',
    full_name: 'Cida do Vale',
    contact_email: 'cida@example.com',
    phone: null,
  },
  csrf_token: 'csrf-secret-token-123',
};

describe('AuthService and csrfInterceptor', () => {
  let auth: AuthService;
  let http: HttpClient;
  let httpMock: HttpTestingController;

  beforeEach(() => {
    localStorage.clear();
    sessionStorage.clear();

    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(withInterceptors([csrfInterceptor])),
        provideHttpClientTesting(),
      ],
    });

    auth = TestBed.inject(AuthService);
    http = TestBed.inject(HttpClient);
    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('signs in via Google ID token in memory without touching localStorage or sessionStorage', async () => {
    const loginPromise = auth.loginWithGoogle('fake-google-jwt');

    const req = httpMock.expectOne('/api/v1/auth/google');
    expect(req.request.method).toBe('POST');
    expect(req.request.withCredentials).toBe(true);
    req.flush(MOCK_ADMIN_SESSION);

    await loginPromise;

    expect(auth.isAuthenticated()).toBe(true);
    expect(auth.isStaff()).toBe(true);
    expect(auth.isAdmin()).toBe(true);
    expect(auth.csrfToken()).toBe('csrf-secret-token-123');
    expect(localStorage.length).toBe(0);
    expect(sessionStorage.length).toBe(0);
  });

  it('attaches X-CSRF-Token only to same-origin /api mutations and never to external URLs', async () => {
    const loginPromise = auth.loginWithGoogle('fake-google-jwt');
    httpMock.expectOne('/api/v1/auth/google').flush(MOCK_ADMIN_SESSION);
    await loginPromise;

    // 1. Same-origin POST /api/v1/* gets X-CSRF-Token and withCredentials
    const postPromise = firstValueFrom(http.post('/api/v1/me/addresses', { number: '10' }));
    const postReq = httpMock.expectOne('/api/v1/me/addresses');
    expect(postReq.request.headers.get('X-CSRF-Token')).toBe('csrf-secret-token-123');
    expect(postReq.request.withCredentials).toBe(true);
    postReq.flush({});
    await postPromise;

    // 2. Same-origin GET /api/v1/* does NOT send X-CSRF-Token
    const getPromise = firstValueFrom(http.get('/api/v1/me/addresses'));
    const getReq = httpMock.expectOne('/api/v1/me/addresses');
    expect(getReq.request.headers.has('X-CSRF-Token')).toBe(false);
    expect(getReq.request.withCredentials).toBe(true);
    getReq.flush([]);
    await getPromise;

    // 3. Cross-origin POST NEVER receives X-CSRF-Token or credentials
    const extPromise = firstValueFrom(http.post('https://third-party.example/collect', {}));
    const extReq = httpMock.expectOne('https://third-party.example/collect');
    expect(extReq.request.headers.has('X-CSRF-Token')).toBe(false);
    expect(extReq.request.withCredentials).toBe(false);
    extReq.flush({});
    await extPromise;
  });

  it('clears in-memory session state on logout', async () => {
    const loginPromise = auth.loginWithGoogle('fake-google-jwt');
    httpMock.expectOne('/api/v1/auth/google').flush(MOCK_ADMIN_SESSION);
    await loginPromise;

    const logoutPromise = auth.logout();
    const logoutReq = httpMock.expectOne('/api/v1/auth/logout');
    expect(logoutReq.request.headers.get('X-CSRF-Token')).toBe('csrf-secret-token-123');
    logoutReq.flush(null, { status: 204, statusText: 'No Content' });
    await logoutPromise;

    expect(auth.isAuthenticated()).toBe(false);
    expect(auth.csrfToken()).toBeNull();
  });
});
