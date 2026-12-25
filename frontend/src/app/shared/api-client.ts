import { API_BASE_URL } from '../auth/api';
import { TOKEN_STORAGE_KEY } from '../auth/auth.service';

/** Error thrown when the API answers with a non-2xx status. */
export class ApiError extends Error {
  constructor(
    /** The HTTP status code of the failed response. */
    readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

/** Reads the persisted JWT, or `null` when logged out. */
export function authToken(): string | null {
  try {
    return localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    // Storage unavailable (e.g. disabled cookies): behave as logged out.
    return null;
  }
}

/** Options for {@link apiFetch}; `body` is any JSON-serializable value. */
export interface ApiRequestInit extends Omit<RequestInit, 'body'> {
  body?: unknown;
}

/**
 * Shared API client: a `fetch` wrapper that prefixes the backend base URL and
 * attaches the stored JWT as an `Authorization: Bearer <token>` header on
 * every request. Object bodies are serialized as JSON.
 *
 * @throws {ApiError} when the response status is not 2xx.
 */
export async function apiFetch<T>(path: string, init: ApiRequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  headers.set('Accept', 'application/json');
  let body: BodyInit | undefined;
  if (init.body !== undefined) {
    headers.set('Content-Type', 'application/json');
    body = JSON.stringify(init.body);
  }
  const token = authToken();
  if (token !== null) {
    headers.set('Authorization', `Bearer ${token}`);
  }

  const response = await fetch(`${API_BASE_URL}${path}`, {
    ...init,
    headers,
    body,
  } as RequestInit);

  if (!response.ok) {
    let message = `Request failed with status ${response.status}`;
    try {
      const payload = (await response.json()) as { error?: unknown };
      if (typeof payload?.error === 'string') {
        message = payload.error;
      }
    } catch {
      // Error body was not JSON: keep the fallback message.
    }
    throw new ApiError(response.status, message);
  }
  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
}
