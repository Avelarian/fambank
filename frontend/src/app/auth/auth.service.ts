import { HttpClient } from '@angular/common/http';
import { Injectable, computed, inject, signal } from '@angular/core';
import { Observable, tap } from 'rxjs';
import { API_BASE_URL } from './api';

/** The authenticated user as returned by the backend. */
export interface AuthUser {
  id: string;
  email: string;
}

/** Successful `POST /auth/login` (and `/auth/register`) response body. */
export interface AuthResponse {
  token: string;
  token_type: string;
  expires_at: number;
  user: AuthUser;
}

/** localStorage key under which the JWT is persisted. */
export const TOKEN_STORAGE_KEY = 'fambank.jwt';

/**
 * Holds the JWT for the current session.
 *
 * The token is kept in memory (a signal) and mirrored into localStorage so a
 * page reload keeps the session; it is sent as an `Authorization: Bearer`
 * token by `authInterceptor`.
 */
@Injectable({ providedIn: 'root' })
export class AuthService {
  private readonly http = inject(HttpClient);
  private readonly tokenSignal = signal<string | null>(AuthService.readStoredToken());

  /** The current JWT, or `null` when logged out. */
  readonly token = this.tokenSignal.asReadonly();

  /** Whether a JWT is currently held. */
  readonly isAuthenticated = computed(() => this.tokenSignal() !== null);

  /** Logs in with email + password and stores the returned JWT. */
  login(email: string, password: string): Observable<AuthResponse> {
    return this.http
      .post<AuthResponse>(`${API_BASE_URL}/auth/login`, { email, password })
      .pipe(tap((response) => this.setToken(response.token)));
  }

  /** Clears the JWT from memory and localStorage. */
  logout(): void {
    this.tokenSignal.set(null);
    try {
      localStorage.removeItem(TOKEN_STORAGE_KEY);
    } catch {
      // Storage unavailable (e.g. disabled cookies): the in-memory token is
      // already cleared, which is what matters.
    }
  }

  private setToken(token: string): void {
    this.tokenSignal.set(token);
    try {
      localStorage.setItem(TOKEN_STORAGE_KEY, token);
    } catch {
      // See logout(): in-memory state is authoritative.
    }
  }

  private static readStoredToken(): string | null {
    try {
      return localStorage.getItem(TOKEN_STORAGE_KEY);
    } catch {
      return null;
    }
  }
}
