import { ComponentFixture, TestBed } from '@angular/core/testing';
import {
  ActivatedRouteSnapshot,
  provideRouter,
  Router,
  RouterStateSnapshot,
  UrlTree,
} from '@angular/router';
import { routes } from '../app.routes';
import { API_BASE_URL } from '../auth/api';
import { authGuard } from '../auth/auth.guard';
import { Categories } from './categories';
import { Category } from './category.service';

const food: Category = {
  id: 'c1',
  name: 'Food',
  type: 'expense',
  is_predefined: true,
  created_at: 1_735_689_600,
};

const salary: Category = {
  id: 'c2',
  name: 'Salary',
  type: 'income',
  is_predefined: true,
  created_at: 1_735_689_600,
};

const gifts: Category = {
  id: 'c3',
  name: 'Gifts',
  type: 'expense',
  is_predefined: false,
  created_at: 1_735_776_000,
};

function jsonResponse(body: unknown, status = 200): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as unknown as Response;
}

/** Lets the pending fetch promise chain settle, then runs change detection. */
async function settle(fixture: ComponentFixture<Categories>): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  fixture.detectChanges();
}

describe('Categories', () => {
  let fixture: ComponentFixture<Categories>;
  let component: Categories;
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(async () => {
    localStorage.clear();
    fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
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

  async function initWith(categories: Category[]): Promise<void> {
    fetchMock.mockResolvedValue(jsonResponse(categories));
    fixture.detectChanges();
    await settle(fixture);
  }

  function listItems(): NodeListOf<HTMLElement> {
    return fixture.nativeElement.querySelectorAll('li.category');
  }

  it('loads and lists all categories (predefined + custom) from GET /categories on init', async () => {
    await initWith([food, salary, gifts]);

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][0]).toBe(`${API_BASE_URL}/categories`);

    const items = listItems();
    expect(items.length).toBe(3);
    expect(items[0].textContent).toContain('Food');
    expect(items[0].textContent).toContain('expense');
    expect(items[0].textContent).toContain('predefined');
    expect(items[1].textContent).toContain('Salary');
    expect(items[1].textContent).toContain('income');
    expect(items[2].textContent).toContain('Gifts');
    expect(items[2].textContent).toContain('custom');
    expect(component.error()).toBeNull();
    expect(component.loading()).toBe(false);
  });

  it('attaches the JWT bearer token to the list request via the shared client', async () => {
    localStorage.setItem('fambank.jwt', 'jwt-abc');
    await initWith([food]);

    const init = fetchMock.mock.calls[0][1] as RequestInit;
    const headers = init.headers as Headers;
    expect(headers.get('Authorization')).toBe('Bearer jwt-abc');
  });

  it('sends no Authorization header when no token is stored', async () => {
    await initWith([food]);

    const init = fetchMock.mock.calls[0][1] as RequestInit;
    const headers = init.headers as Headers;
    expect(headers.get('Authorization')).toBeNull();
  });

  it('shows an empty state when there are no categories', async () => {
    await initWith([]);

    expect(listItems().length).toBe(0);
    expect(fixture.nativeElement.textContent).toContain('No categories yet');
  });

  it('shows an error when listing the categories fails', async () => {
    fetchMock.mockResolvedValue(jsonResponse({ error: 'missing bearer token' }, 401));
    fixture.detectChanges();
    await settle(fixture);

    expect(component.loading()).toBe(false);
    expect(component.error()).toBeTruthy();
    const alert: HTMLElement | null = fixture.nativeElement.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain(component.error()!);
  });

  it('reloads the list when Refresh is clicked', async () => {
    await initWith([food, salary]);

    fetchMock.mockResolvedValue(jsonResponse([food, salary, gifts]));
    const refresh: HTMLButtonElement = fixture.nativeElement.querySelector('button.refresh');
    refresh.click();
    await settle(fixture);

    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(listItems().length).toBe(3);
  });
});

describe('/categories route guard', () => {
  const route = {} as ActivatedRouteSnapshot;
  const state = { url: '/categories' } as RouterStateSnapshot;

  beforeEach(() => {
    localStorage.clear();
    TestBed.configureTestingModule({ providers: [provideRouter(routes)] });
  });

  afterEach(() => {
    localStorage.clear();
  });

  function runGuard(): ReturnType<typeof authGuard> {
    return TestBed.runInInjectionContext(() => authGuard(route, state));
  }

  it('protects the /categories route with the auth guard', () => {
    const categoriesRoute = routes.find((r) => r.path === 'categories');
    expect(categoriesRoute).toBeTruthy();
    expect(categoriesRoute?.canActivate).toContain(authGuard);
  });

  it('redirects to /login when no token is present', () => {
    const result = runGuard() as UrlTree;
    expect(TestBed.inject(Router).serializeUrl(result)).toBe('/login');
  });

  it('allows activation when a token is present', () => {
    localStorage.setItem('fambank.jwt', 'jwt-abc');
    expect(runGuard()).toBe(true);
  });
});
