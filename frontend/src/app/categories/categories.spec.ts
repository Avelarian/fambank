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

describe('Categories create form and inline rename', () => {
  let fixture: ComponentFixture<Categories>;
  let component: Categories;

  const created: Category = {
    id: 'c9',
    name: 'Hobbies',
    type: 'income',
    is_predefined: false,
    created_at: 1735862400,
  };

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

  function createForm(): HTMLFormElement {
    return fixture.nativeElement.querySelector('form[aria-label="Create category form"]');
  }

  function submitCreateForm(): void {
    createForm().dispatchEvent(new Event('ngSubmit'));
    fixture.detectChanges();
  }

  function renameInput(): HTMLInputElement {
    return fixture.nativeElement.querySelector('li.category input.rename-input');
  }

  function setInputValue(input: HTMLInputElement, value: string): void {
    input.value = value;
    input.dispatchEvent(new Event('input'));
  }

  it('creates a custom category via POST /categories and refreshes the list', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
    let getCount = 0;
    const calls = stubFetch((url, init) => {
      if (init.method === 'POST') {
        return jsonResponse(created, 201);
      }
      getCount += 1;
      return jsonResponse(getCount === 1 ? [groceries] : [groceries, created]);
    });
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    component.form.setValue({ name: 'Hobbies', type: 'income' });
    submitCreateForm();
    await flushPromises();
    fixture.detectChanges();

    const post = calls.find((c) => c.init.method === 'POST');
    expect(post).toBeDefined();
    expect(post!.url).toBe(`${API_BASE_URL}/categories`);
    expect(JSON.parse(String(post!.init.body))).toEqual({ name: 'Hobbies', type: 'income' });
    const headers = post!.init.headers as Record<string, string>;
    expect(headers['Authorization']).toBe('Bearer jwt-123');
    expect(headers['Content-Type']).toBe('application/json');

    // The list is re-fetched after creation and shows the new category.
    expect(calls.filter((c) => c.init.method === 'GET').length).toBe(2);
    const items = listItems();
    expect(items.length).toBe(2);
    expect(items[1].textContent).toContain('Hobbies');
    expect(items[1].textContent).toContain('custom');
    expect(items[1].textContent).toContain('income');

    // The form is reset for the next entry.
    expect(component.form.controls.name.value).toBe('');
    expect(component.form.controls.type.value).toBe('expense');
    expect(component.createError()).toBeNull();
    expect(component.creating()).toBe(false);
  });

  it('does not call POST /categories when the create form is invalid', async () => {
    const calls = await initWith([groceries]);

    component.form.setValue({ name: '', type: 'expense' });
    submitCreateForm();
    await flushPromises();

    expect(calls.filter((c) => c.init.method === 'POST').length).toBe(0);
    expect(component.form.controls.name.touched).toBe(true);
  });

  it('shows the server error when creating a category fails with 409', async () => {
    await initWith([groceries]);
    stubFetch((url, init) => {
      if (init.method === 'POST') {
        return jsonResponse({ error: 'a category with that name already exists' }, 409);
      }
      return jsonResponse([groceries]);
    });

    component.form.setValue({ name: 'Groceries', type: 'expense' });
    submitCreateForm();
    await flushPromises();
    fixture.detectChanges();

    expect(component.creating()).toBe(false);
    expect(component.createError()).toBe('a category with that name already exists');
    expect(listItems().length).toBe(1);
  });

  it('renames a category inline on blur via PUT /categories/{id} with the bearer token', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
    const renamed: Category = { ...groceries, name: 'Food' };
    const calls = stubFetch((url, init) => {
      if (init.method === 'PUT') {
        return jsonResponse(renamed);
      }
      return jsonResponse([groceries]);
    });
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    const nameButton: HTMLButtonElement =
      fixture.nativeElement.querySelector('li.category button.name');
    expect(nameButton).not.toBeNull();
    nameButton.click();
    fixture.detectChanges();

    const input = renameInput();
    expect(input).not.toBeNull();
    expect(input.value).toBe('Groceries');

    setInputValue(input, 'Food');
    input.dispatchEvent(new Event('blur'));
    await flushPromises();
    fixture.detectChanges();

    const put = calls.find((c) => c.init.method === 'PUT');
    expect(put).toBeDefined();
    expect(put!.url).toBe(`${API_BASE_URL}/categories/c1`);
    expect(JSON.parse(String(put!.init.body))).toEqual({ name: 'Food' });
    const headers = put!.init.headers as Record<string, string>;
    expect(headers['Authorization']).toBe('Bearer jwt-123');

    // The edit closes and the list shows the new name.
    expect(renameInput()).toBeNull();
    expect(listItems()[0].textContent).toContain('Food');
    expect(component.editingId()).toBeNull();
  });

  it('renames a category inline on Enter via PUT /categories/{id}', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
    const renamed: Category = { ...hobbies, name: 'Games' };
    const calls = stubFetch((url, init) => {
      if (init.method === 'PUT') {
        return jsonResponse(renamed);
      }
      return jsonResponse([hobbies]);
    });
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    const nameButton: HTMLButtonElement =
      fixture.nativeElement.querySelector('li.category button.name');
    nameButton.click();
    fixture.detectChanges();

    const input = renameInput();
    setInputValue(input, 'Games');
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await flushPromises();
    fixture.detectChanges();

    const puts = calls.filter((c) => c.init.method === 'PUT');
    expect(puts.length).toBe(1);
    expect(puts[0].url).toBe(`${API_BASE_URL}/categories/c2`);
    expect(JSON.parse(String(puts[0].init.body))).toEqual({ name: 'Games' });
    const headers = puts[0].init.headers as Record<string, string>;
    expect(headers['Authorization']).toBe('Bearer jwt-123');
    expect(listItems()[0].textContent).toContain('Games');
  });

  it('cancels the inline rename on Escape without calling PUT', async () => {
    const calls = await initWith([groceries]);

    const nameButton: HTMLButtonElement =
      fixture.nativeElement.querySelector('li.category button.name');
    nameButton.click();
    fixture.detectChanges();

    const input = renameInput();
    setInputValue(input, 'Food');
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    fixture.detectChanges();
    await flushPromises();

    expect(calls.filter((c) => c.init.method === 'PUT').length).toBe(0);
    expect(component.editingId()).toBeNull();
    expect(listItems()[0].textContent).toContain('Groceries');
  });

  it('does not call PUT when the name is unchanged or empty', async () => {
    const calls = await initWith([groceries]);

    // Unchanged name: blur without editing.
    fixture.nativeElement.querySelector('li.category button.name').click();
    fixture.detectChanges();
    renameInput().dispatchEvent(new Event('blur'));
    await flushPromises();

    // Empty name: clear the input and press Enter.
    fixture.nativeElement.querySelector('li.category button.name').click();
    fixture.detectChanges();
    const input = renameInput();
    setInputValue(input, '   ');
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await flushPromises();
    fixture.detectChanges();

    expect(calls.filter((c) => c.init.method === 'PUT').length).toBe(0);
    expect(component.editingId()).toBeNull();
    expect(listItems()[0].textContent).toContain('Groceries');
  });

  it('shows an error and keeps the old name when the rename fails', async () => {
    await initWith([groceries]);
    stubFetch((url, init) => {
      if (init.method === 'PUT') {
        return jsonResponse({ error: 'a category with that name already exists' }, 409);
      }
      return jsonResponse([groceries]);
    });

    fixture.nativeElement.querySelector('li.category button.name').click();
    fixture.detectChanges();
    const input = renameInput();
    setInputValue(input, 'Food');
    input.dispatchEvent(new Event('blur'));
    await flushPromises();
    fixture.detectChanges();

    expect(component.editingId()).toBeNull();
    expect(component.error()).toContain('Could not rename');
    expect(listItems()[0].textContent).toContain('Groceries');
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
