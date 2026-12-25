import { ComponentFixture, TestBed } from '@angular/core/testing';
import {
  ActivatedRouteSnapshot,
  provideRouter,
  Router,
  RouterStateSnapshot,
  UrlTree,
} from '@angular/router';
import { API_BASE_URL } from '../auth/api';
import { TOKEN_STORAGE_KEY } from '../auth/auth.service';
import { authGuard } from '../auth/auth.guard';
import { routes } from '../app.routes';
import { Categories } from './categories';
import { Category } from './category.service';

const groceries: Category = {
  id: 'c1',
  name: 'Groceries',
  type: 'expense',
  is_predefined: true,
  created_at: 1735689600,
};

const hobbies: Category = {
  id: 'c2',
  name: 'Hobbies',
  type: 'expense',
  is_predefined: false,
  created_at: 1735776000,
};

const salary: Category = {
  id: 'c3',
  name: 'Salary',
  type: 'income',
  is_predefined: true,
  created_at: 1735689600,
};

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

/** Waits until all pending microtasks (the fetch promise chain) have run. */
function flushPromises(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('Categories', () => {
  let fixture: ComponentFixture<Categories>;
  let component: Categories;

  beforeEach(async () => {
    localStorage.clear();
    await TestBed.configureTestingModule({
      imports: [Categories],
      providers: [provideRouter(routes)],
    }).compileComponents();
    fixture = TestBed.createComponent(Categories);
    component = fixture.componentInstance;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  /** Triggers change detection (runs ngOnInit -> GET /categories) and flushes it. */
  async function initWith(categories: Category[]): Promise<FetchCall[]> {
    const calls = stubFetch(() => jsonResponse(categories));
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();
    return calls;
  }

  function listItems(): NodeListOf<HTMLElement> {
    return fixture.nativeElement.querySelectorAll('li.category');
  }

  it('loads GET /categories on init and renders predefined and custom categories', async () => {
    const calls = await initWith([groceries, hobbies, salary]);

    expect(calls.length).toBe(1);
    expect(calls[0].url).toBe(`${API_BASE_URL}/categories`);
    expect(calls[0].init.method ?? 'GET').toBe('GET');

    const items = listItems();
    expect(items.length).toBe(3);
    expect(items[0].textContent).toContain('Groceries');
    expect(items[0].textContent).toContain('predefined');
    expect(items[0].textContent).toContain('expense');
    expect(items[1].textContent).toContain('Hobbies');
    expect(items[1].textContent).toContain('custom');
    expect(items[2].textContent).toContain('Salary');
    expect(items[2].textContent).toContain('income');
    expect(component.error()).toBeNull();
    expect(component.loading()).toBe(false);
  });

  it('sends the stored JWT as a bearer token with the list request', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');

    const calls = await initWith([groceries]);

    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers['Authorization']).toBe('Bearer jwt-123');
  });

  it('sends no Authorization header when no token is stored', async () => {
    const calls = await initWith([groceries]);

    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers['Authorization']).toBeUndefined();
  });

  it('shows an empty state when there are no categories', async () => {
    await initWith([]);

    expect(listItems().length).toBe(0);
    expect(fixture.nativeElement.textContent).toContain('No categories yet');
  });

  it('shows a session-expired error when the list request fails with 401', async () => {
    stubFetch(() => jsonResponse({ error: 'missing bearer token' }, 401));
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.loading()).toBe(false);
    expect(component.error()).toContain('session has expired');
    const alert: HTMLElement | null = fixture.nativeElement.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain(component.error()!);
  });

  it('shows a generic error when the list request fails otherwise', async () => {
    stubFetch(() => new Response(null, { status: 500 }));
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.error()).toBe('Could not load categories. Please try again.');
    expect(listItems().length).toBe(0);
  });

  it('reloads the list when Refresh is clicked', async () => {
    await initWith([groceries]);

    const calls = stubFetch(() => jsonResponse([groceries, hobbies]));
    const button: HTMLButtonElement = fixture.nativeElement.querySelector('button.refresh');
    button.click();
    await flushPromises();
    fixture.detectChanges();

    expect(calls.length).toBe(1);
    expect(calls[0].url).toBe(`${API_BASE_URL}/categories`);
    expect(listItems().length).toBe(2);
  });
});

describe('categories route', () => {
  beforeEach(() => {
    localStorage.clear();
    TestBed.configureTestingModule({ providers: [provideRouter(routes)] });
  });

  afterEach(() => {
    localStorage.clear();
  });

  function runGuard(): ReturnType<typeof authGuard> {
    const route = {} as ActivatedRouteSnapshot;
    const state = { url: '/categories' } as RouterStateSnapshot;
    return TestBed.runInInjectionContext(() => authGuard(route, state));
  }

  it('registers /categories with the Categories component behind authGuard', () => {
    const route = routes.find((r) => r.path === 'categories');
    expect(route).toBeDefined();
    expect(route?.component).toBe(Categories);
    expect(route?.canActivate).toContain(authGuard);
  });

  it('redirects to /login when no token is present', () => {
    const router = TestBed.inject(Router);
    const result = runGuard() as UrlTree;
    expect(router.serializeUrl(result)).toBe('/login');
  });

  it('allows activation when a token is present', () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
    expect(runGuard()).toBe(true);
  });
});
