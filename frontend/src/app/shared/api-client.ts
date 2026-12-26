import { API_BASE_URL } from '../auth/api';
import { TOKEN_STORAGE_KEY } from '../auth/auth.service';

/** Error thrown by {@link apiFetch} for any non-2xx response. */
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

/** Options for {@link apiFetch}. */
export interface ApiFetchOptions {
  /** HTTP method, defaults to `GET`. */
  method?: string;
  /** Request body; objects are serialized as JSON. */
  body?: unknown;
}

/** Reads the persisted JWT, or `null` when logged out / storage unavailable. */
function readToken(): string | null {
  try {
    return localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

/** Extracts a human-readable message from an error response body. */
function errorMessage(body: unknown, status: number): string {
  if (body !== null && typeof body === 'object' && 'error' in body) {
    const message = (body as { error: unknown }).error;
    if (typeof message === 'string' && message.length > 0) {
      return message;
    }
  }
  return `Request failed with status ${status}`;
}

/**
 * Shared fetch wrapper for the fambank backend API.
 *
 * Prefixes `path` with {@link API_BASE_URL} and attaches the stored JWT as
 * an `Authorization: Bearer <token>` header on every request. Object bodies
 * are serialized as JSON. Returns the parsed JSON body, or `undefined` for
 * `204 No Content`; throws an {@link ApiError} for any non-2xx response.
 */
export async function apiFetch<T>(
  path: string,
  options: ApiFetchOptions = {},
): Promise<T | undefined> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  const token = readToken();
  if (token !== null) {
    headers['Authorization'] = `Bearer ${token}`;
  }
  const init: RequestInit = { method: options.method ?? 'GET', headers };
  if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(options.body);
  }

  const response = await fetch(`${API_BASE_URL}${path}`, init);
  if (response.status === 204) {
    return undefined;
  }
  const text = await response.text();
  const data: unknown = text.length > 0 ? JSON.parse(text) : null;
  if (!response.ok) {
    throw new ApiError(response.status, errorMessage(data, response.status));
  }
  return data as T;
}
