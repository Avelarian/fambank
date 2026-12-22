import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { AuthService } from './auth.service';
import { API_BASE_URL } from './api';

describe('AuthService', () => {
  let service: AuthService;
  let http: HttpTestingController;

  beforeEach(() => {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting()],
    });
    service = TestBed.inject(AuthService);
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    http.verify();
    localStorage.clear();
  });

  it('starts unauthenticated when no token is stored', () => {
    expect(service.token()).toBeNull();
    expect(service.isAuthenticated()).toBe(false);
  });

  it('logs in with valid credentials, receives a JWT and stores it', () => {
    let response: unknown;
    service.login('mom@example.com', 'password123').subscribe((r) => (response = r));

    const req = http.expectOne(`${API_BASE_URL}/auth/login`);
    expect(req.request.method).toBe('POST');
    expect(req.request.body).toEqual({ email: 'mom@example.com', password: 'password123' });
    req.flush({
      token: 'jwt-token-123',
      token_type: 'Bearer',
      expires_at: 1_900_000_000,
      user: { id: 'user-1', email: 'mom@example.com' },
    });

    expect(response).toEqual({
      token: 'jwt-token-123',
      token_type: 'Bearer',
      expires_at: 1_900_000_000,
      user: { id: 'user-1', email: 'mom@example.com' },
    });
    expect(service.token()).toBe('jwt-token-123');
    expect(service.isAuthenticated()).toBe(true);
    expect(localStorage.getItem('fambank.jwt')).toBe('jwt-token-123');
  });

  it('does not store a token when login fails with 401', () => {
    let failed = false;
    service.login('mom@example.com', 'wrong-password').subscribe({
      error: () => (failed = true),
    });

    const req = http.expectOne(`${API_BASE_URL}/auth/login`);
    req.flush({ error: 'invalid credentials' }, { status: 401, statusText: 'Unauthorized' });

    expect(failed).toBe(true);
    expect(service.token()).toBeNull();
    expect(service.isAuthenticated()).toBe(false);
    expect(localStorage.getItem('fambank.jwt')).toBeNull();
  });

  it('logout clears the token from memory and storage', () => {
    service.login('mom@example.com', 'password123').subscribe();
    http.expectOne(`${API_BASE_URL}/auth/login`).flush({
      token: 'jwt-token-123',
      token_type: 'Bearer',
      expires_at: 1_900_000_000,
      user: { id: 'user-1', email: 'mom@example.com' },
    });
    expect(service.isAuthenticated()).toBe(true);

    service.logout();

    expect(service.token()).toBeNull();
    expect(service.isAuthenticated()).toBe(false);
    expect(localStorage.getItem('fambank.jwt')).toBeNull();
  });
});

describe('AuthService token rehydration', () => {
  beforeEach(() => {
    localStorage.clear();
    localStorage.setItem('fambank.jwt', 'persisted-token');
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting()],
    });
  });

  afterEach(() => {
    localStorage.clear();
  });

  it('restores a stored token on construction', () => {
    const service = TestBed.inject(AuthService);
    expect(service.token()).toBe('persisted-token');
    expect(service.isAuthenticated()).toBe(true);
  });
});
