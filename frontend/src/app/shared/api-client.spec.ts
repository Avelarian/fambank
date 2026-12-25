import { API_BASE_URL } from '../auth/api';
import { ApiError, apiFetch } from './api-client';

function jsonResponse(body: unknown, status = 200): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as Response;
}

describe('apiFetch', () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    localStorage.clear();
    fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  function lastCall(): { url: string; init: RequestInit } {
    const [url, init] = fetchMock.mock.calls.at(-1) as [string, RequestInit];
    return { url, init };
  }

  it('calls the backend base URL with the given path', async () => {
    fetchMock.mockResolvedValue(jsonResponse([]));
    await apiFetch('/categories');
    expect(lastCall().url).toBe(`${API_BASE_URL}/categories`);
  });

  it('attaches the stored JWT as a bearer token on every request', async () => {
    localStorage.setItem('fambank.jwt', 'jwt-abc');
    fetchMock.mockResolvedValue(jsonResponse([]));

    await apiFetch('/categories');

    const headers = lastCall().init.headers as Headers;
    expect(headers.get('Authorization')).toBe('Bearer jwt-abc');
  });

  it('sends no Authorization header when no token is stored', async () => {
    fetchMock.mockResolvedValue(jsonResponse([]));

    await apiFetch('/categories');

    const headers = lastCall().init.headers as Headers;
    expect(headers.get('Authorization')).toBeNull();
  });

  it('serializes an object body as JSON with a content-type header', async () => {
    fetchMock.mockResolvedValue(jsonResponse({}, 201));

    await apiFetch('/categories', { method: 'POST', body: { name: 'Gifts', type: 'expense' } });

    const { init } = lastCall();
    const headers = init.headers as Headers;
    expect(headers.get('Content-Type')).toBe('application/json');
    expect(init.body).toBe(JSON.stringify({ name: 'Gifts', type: 'expense' }));
  });

  it('returns the parsed JSON body on success', async () => {
    const categories = [{ id: 'c1', name: 'Food' }];
    fetchMock.mockResolvedValue(jsonResponse(categories));

    await expect(apiFetch('/categories')).resolves.toEqual(categories);
  });

  it('returns undefined for a 204 No Content response', async () => {
    fetchMock.mockResolvedValue(jsonResponse(undefined, 204));

    await expect(apiFetch('/categories/c1', { method: 'DELETE' })).resolves.toBeUndefined();
  });

  it('throws an ApiError with the server message on a non-2xx response', async () => {
    fetchMock.mockResolvedValue(jsonResponse({ error: 'missing bearer token' }, 401));

    const failure = await apiFetch('/categories').catch((err: unknown) => err);

    expect(failure).toBeInstanceOf(ApiError);
    expect((failure as ApiError).status).toBe(401);
    expect((failure as ApiError).message).toBe('missing bearer token');
  });

  it('throws an ApiError with a fallback message when the error body is not JSON', async () => {
    fetchMock.mockResolvedValue({
      ok: false,
      status: 500,
      json: async () => {
        throw new Error('not json');
      },
    } as unknown as Response);

    const failure = await apiFetch('/categories').catch((err: unknown) => err);

    expect(failure).toBeInstanceOf(ApiError);
    expect((failure as ApiError).status).toBe(500);
    expect((failure as ApiError).message).toContain('500');
  });
});
