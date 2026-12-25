import { API_BASE_URL } from '../auth/api';
import { TOKEN_STORAGE_KEY } from '../auth/auth.service';
import { ApiError, apiFetch } from './api-client';

interface FetchCall {
  url: string;
  init: RequestInit;
}

/** Stubs the global fetch and records every call. */
function stubFetch(handler: (url: string, init: RequestInit) => Response): FetchCall[] {
  const calls: FetchCall[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: unknown, init?: RequestInit) => {
      const url = String(input);
      const call: FetchCall = { url, init: init ?? {} };
      calls.push(call);
      return handler(url, call.init);
    }),
  );
  return calls;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('apiFetch', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  it('prefixes the path with the API base URL and defaults to GET', async () => {
    const calls = stubFetch(() => jsonResponse([]));

    await apiFetch('/categories');

    expect(calls.length).toBe(1);
    expect(calls[0].url).toBe(`${API_BASE_URL}/categories`);
    expect(calls[0].init.method ?? 'GET').toBe('GET');
  });

  it('attaches the stored JWT as a bearer token on every request', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'test-jwt');
    const calls = stubFetch(() => jsonResponse([]));

    await apiFetch('/categories');

    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers['Authorization']).toBe('Bearer test-jwt');
  });

  it('omits the Authorization header when no token is stored', async () => {
    const calls = stubFetch(() => jsonResponse([]));

    await apiFetch('/categories');

    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers['Authorization']).toBeUndefined();
  });

  it('serializes an object body as JSON with a JSON content type', async () => {
    const calls = stubFetch(() => jsonResponse({}, 201));

    await apiFetch('/categories', { method: 'POST', body: { name: 'Food', type: 'expense' } });

    expect(calls[0].init.method).toBe('POST');
    expect(calls[0].init.body).toBe(JSON.stringify({ name: 'Food', type: 'expense' }));
    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers['Content-Type']).toBe('application/json');
  });

  it('returns the parsed JSON body on success', async () => {
    stubFetch(() => jsonResponse([{ id: 'c1' }]));

    const result = await apiFetch<{ id: string }[]>('/categories');

    expect(result).toEqual([{ id: 'c1' }]);
  });

  it('returns undefined on 204 No Content', async () => {
    stubFetch(() => new Response(null, { status: 204 }));

    const result = await apiFetch('/categories/c1', { method: 'DELETE' });

    expect(result).toBeUndefined();
  });

  it('throws an ApiError with the server message on non-2xx responses', async () => {
    stubFetch(() => jsonResponse({ error: 'missing bearer token' }, 401));

    const error = await apiFetch('/categories').catch((err: unknown) => err);

    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(401);
    expect((error as ApiError).message).toBe('missing bearer token');
  });

  it('falls back to a generic message when the error body has none', async () => {
    stubFetch(() => new Response(null, { status: 500 }));

    const error = await apiFetch('/categories').catch((err: unknown) => err);

    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(500);
    expect((error as ApiError).message).toContain('500');
  });
});
