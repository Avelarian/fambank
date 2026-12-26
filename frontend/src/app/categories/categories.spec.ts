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
function stubFetch(
  handler: (url: string, init: RequestInit) => Response | Promise<Response>,
): FetchCall[] {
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

  describe('create form', () => {
    const transport: Category = {
      id: 'c9',
      name: 'Transport',
      type: 'expense',
      is_predefined: false,
      created_at: 1735862400,
    };

    function submitCreateForm(): void {
      const form: HTMLFormElement = fixture.nativeElement.querySelector('form.create-form');
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    }

    it('renders the create form with a name input, a type select and a submit button', async () => {
      await initWith([groceries]);

      const form: HTMLFormElement = fixture.nativeElement.querySelector('form.create-form');
      expect(form).toBeTruthy();
      expect(form.querySelector('input[formcontrolname="name"]')).toBeTruthy();
      expect(form.querySelector('select[formcontrolname="type"]')).toBeTruthy();
      expect(form.querySelector('button[type="submit"]')).toBeTruthy();
    });

    it('POSTs {name, type} with the bearer token, refreshes the list and resets the form', async () => {
      localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
      await initWith([groceries]);

      const calls = stubFetch((url, init) =>
        (init.method ?? 'GET') === 'POST'
          ? jsonResponse(transport, 201)
          : jsonResponse([groceries, transport]),
      );

      component.createForm.setValue({ name: '  Transport  ', type: 'expense' });
      fixture.detectChanges();
      submitCreateForm();
      await flushPromises();
      fixture.detectChanges();

      const post = calls.find((c) => (c.init.method ?? 'GET') === 'POST');
      expect(post).toBeDefined();
      expect(post!.url).toBe(`${API_BASE_URL}/categories`);
      expect(JSON.parse(String(post!.init.body))).toEqual({ name: 'Transport', type: 'expense' });
      const headers = post!.init.headers as Record<string, string>;
      expect(headers['Authorization']).toBe('Bearer jwt-123');
      expect(headers['Content-Type']).toBe('application/json');

      // The list is re-fetched via GET and the new category is rendered.
      expect(
        calls.some(
          (c) => c.url === `${API_BASE_URL}/categories` && (c.init.method ?? 'GET') === 'GET',
        ),
      ).toBe(true);
      expect(listItems().length).toBe(2);
      expect(fixture.nativeElement.textContent).toContain('Transport');

      // The form is reset.
      expect(component.createForm.controls.name.value).toBe('');
      expect(component.createForm.controls.type.value).toBe('expense');
      expect(component.creating()).toBe(false);
      expect(component.createError()).toBeNull();
    });

    it('sends no POST when the name is empty or blank', async () => {
      await initWith([groceries]);

      const calls = stubFetch(() => jsonResponse([groceries]));

      component.createForm.setValue({ name: '   ', type: 'income' });
      fixture.detectChanges();
      submitCreateForm();
      await flushPromises();
      fixture.detectChanges();

      expect(calls.length).toBe(0);
      expect(component.createForm.controls.name.touched).toBe(true);
    });

    it('surfaces the server error when the create request fails with 409', async () => {
      await initWith([groceries]);

      stubFetch((url, init) =>
        (init.method ?? 'GET') === 'POST'
          ? jsonResponse({ error: 'category name already exists' }, 409)
          : jsonResponse([groceries]),
      );

      component.createForm.setValue({ name: 'Groceries', type: 'expense' });
      fixture.detectChanges();
      submitCreateForm();
      await flushPromises();
      fixture.detectChanges();

      expect(component.creating()).toBe(false);
      expect(component.createError()).toBe('category name already exists');
      expect(fixture.nativeElement.textContent).toContain('category name already exists');
      expect(listItems().length).toBe(1);
    });
  });

  describe('inline rename', () => {
    function clickNameButton(): void {
      const button: HTMLButtonElement = fixture.nativeElement.querySelector(
        'li.category .name-button',
      );
      button.click();
      fixture.detectChanges();
    }

    function renameInput(): HTMLInputElement {
      return fixture.nativeElement.querySelector('li.category input.rename-input');
    }

    function typeRename(value: string): void {
      const input = renameInput();
      input.value = value;
      input.dispatchEvent(new Event('input'));
    }

    it('switches the category name to a text input when clicked', async () => {
      await initWith([groceries]);

      clickNameButton();

      const input = renameInput();
      expect(input).toBeTruthy();
      expect(input.value).toBe('Groceries');
      expect(component.editingId()).toBe('c1');
      expect(component.editingName()).toBe('Groceries');
    });

    it('saves the rename on blur via PUT /categories/{id} with the bearer token', async () => {
      localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
      await initWith([groceries]);

      const calls = stubFetch((url, init) =>
        init.method === 'PUT'
          ? jsonResponse({ ...groceries, name: 'Food' })
          : jsonResponse([groceries]),
      );

      clickNameButton();
      typeRename('Food');
      renameInput().dispatchEvent(new Event('blur'));
      await flushPromises();
      fixture.detectChanges();

      const puts = calls.filter((c) => c.init.method === 'PUT');
      expect(puts.length).toBe(1);
      expect(puts[0].url).toBe(`${API_BASE_URL}/categories/c1`);
      expect(JSON.parse(String(puts[0].init.body))).toEqual({ name: 'Food' });
      const headers = puts[0].init.headers as Record<string, string>;
      expect(headers['Authorization']).toBe('Bearer jwt-123');
      expect(headers['Content-Type']).toBe('application/json');

      // The row shows the updated name from the 200 response and the editor closes.
      expect(component.editingId()).toBeNull();
      expect(renameInput()).toBeNull();
      expect(listItems().length).toBe(1);
      expect(fixture.nativeElement.textContent).toContain('Food');
      expect(component.renameError()).toBeNull();
    });

    it('saves the rename on Enter and sends a single PUT', async () => {
      await initWith([groceries]);

      const calls = stubFetch((url, init) =>
        init.method === 'PUT'
          ? jsonResponse({ ...groceries, name: 'Food' })
          : jsonResponse([groceries]),
      );

      clickNameButton();
      typeRename('Food');
      renameInput().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
      await flushPromises();
      fixture.detectChanges();

      expect(calls.filter((c) => c.init.method === 'PUT').length).toBe(1);
      expect(component.editingId()).toBeNull();
      expect(fixture.nativeElement.textContent).toContain('Food');
    });

    it('cancels the rename on Escape without sending a PUT', async () => {
      await initWith([groceries]);

      const calls = stubFetch(() => jsonResponse([groceries]));

      clickNameButton();
      typeRename('Changed');
      renameInput().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
      fixture.detectChanges();
      await flushPromises();
      fixture.detectChanges();

      expect(calls.length).toBe(0);
      expect(component.editingId()).toBeNull();
      expect(renameInput()).toBeNull();
      expect(fixture.nativeElement.textContent).toContain('Groceries');
    });

    it('sends no PUT when the name is unchanged or blank', async () => {
      await initWith([groceries]);

      const calls = stubFetch(() => jsonResponse([groceries]));

      // Unchanged name: blur closes the editor without a request.
      clickNameButton();
      renameInput().dispatchEvent(new Event('blur'));
      await flushPromises();
      fixture.detectChanges();
      expect(calls.length).toBe(0);
      expect(component.editingId()).toBeNull();

      // Blank name: blur closes the editor without a request.
      clickNameButton();
      typeRename('   ');
      renameInput().dispatchEvent(new Event('blur'));
      await flushPromises();
      fixture.detectChanges();
      expect(calls.length).toBe(0);
      expect(component.editingId()).toBeNull();
      expect(fixture.nativeElement.textContent).toContain('Groceries');
    });

    it('keeps the old name and shows an error when the rename request fails', async () => {
      await initWith([groceries]);

      const calls = stubFetch((url, init) =>
        init.method === 'PUT'
          ? jsonResponse({ error: 'category not found' }, 404)
          : jsonResponse([groceries]),
      );

      clickNameButton();
      typeRename('Food');
      renameInput().dispatchEvent(new Event('blur'));
      await flushPromises();
      fixture.detectChanges();

      expect(calls.filter((c) => c.init.method === 'PUT').length).toBe(1);
      expect(component.editingId()).toBeNull();
      expect(component.renameError()).toBe('category not found');
      expect(fixture.nativeElement.textContent).toContain('category not found');
      expect(listItems().length).toBe(1);
      expect(fixture.nativeElement.textContent).toContain('Groceries');
    });
  });

  describe('delete', () => {
    function deleteButton(row: HTMLElement): HTMLButtonElement {
      return row.querySelector('button.delete') as HTMLButtonElement;
    }

    it('renders an enabled DELETE button on every category row', async () => {
      await initWith([groceries, hobbies, salary]);

      const items = listItems();
      expect(items.length).toBe(3);
      for (const item of Array.from(items)) {
        const button = deleteButton(item);
        expect(button).toBeTruthy();
        expect(button.disabled).toBe(false);
        expect(button.textContent).toContain('Delete');
      }
    });

    it('sends DELETE /categories/{id} with the bearer token and refreshes the list on 204', async () => {
      localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
      await initWith([groceries, hobbies]);

      const calls = stubFetch((url, init) => {
        if (init.method === 'DELETE') {
          return new Response(null, { status: 204 });
        }
        return jsonResponse([groceries]);
      });

      deleteButton(listItems()[1]).click();
      await flushPromises();
      fixture.detectChanges();

      const deletes = calls.filter((c) => c.init.method === 'DELETE');
      expect(deletes.length).toBe(1);
      expect(deletes[0].url).toBe(`${API_BASE_URL}/categories/c2`);
      const headers = deletes[0].init.headers as Record<string, string>;
      expect(headers['Authorization']).toBe('Bearer jwt-123');

      // The list is re-fetched and the deleted category is gone.
      expect(
        calls.some(
          (c) => c.url === `${API_BASE_URL}/categories` && (c.init.method ?? 'GET') === 'GET',
        ),
      ).toBe(true);
      expect(listItems().length).toBe(1);
      expect(fixture.nativeElement.textContent).toContain('Groceries');
      expect(fixture.nativeElement.textContent).not.toContain('Hobbies');
      expect(component.deletingId()).toBeNull();
      expect(component.deleteError()).toBeNull();
    });

    it('disables the button with an explanatory tooltip and shows the server error on 409 conflict', async () => {
      await initWith([groceries, hobbies]);

      const calls = stubFetch((url, init) =>
        init.method === 'DELETE'
          ? jsonResponse(
              { error: 'category is referenced by transactions and cannot be deleted' },
              409,
            )
          : jsonResponse([groceries, hobbies]),
      );

      const button = deleteButton(listItems()[0]);
      expect(button.disabled).toBe(false);
      button.click();
      await flushPromises();
      fixture.detectChanges();

      expect(calls.filter((c) => c.init.method === 'DELETE').length).toBe(1);
      expect(component.deleteError()).toBe(
        'category is referenced by transactions and cannot be deleted',
      );
      expect(fixture.nativeElement.textContent).toContain('referenced by transactions');

      const updatedButton = deleteButton(listItems()[0]);
      expect(updatedButton.disabled).toBe(true);
      expect(updatedButton.title).toContain('referenced by transactions');
      expect(component.isReferenced(groceries)).toBe(true);
      expect(component.isReferenced(hobbies)).toBe(false);
      // The category is still listed.
      expect(listItems().length).toBe(2);
      expect(component.deletingId()).toBeNull();
    });

    it('shows the server error and keeps the button enabled when the delete fails otherwise', async () => {
      await initWith([groceries]);

      stubFetch((url, init) =>
        init.method === 'DELETE'
          ? jsonResponse({ error: 'category not found' }, 404)
          : jsonResponse([groceries]),
      );

      deleteButton(listItems()[0]).click();
      await flushPromises();
      fixture.detectChanges();

      expect(component.deleteError()).toBe('category not found');
      expect(fixture.nativeElement.textContent).toContain('category not found');
      expect(deleteButton(listItems()[0]).disabled).toBe(false);
      expect(component.isReferenced(groceries)).toBe(false);
      expect(listItems().length).toBe(1);
    });

    it('sends only one DELETE while a delete is in flight', async () => {
      await initWith([groceries]);

      let resolveDelete: ((response: Response) => void) | null = null;
      const calls = stubFetch((url, init) => {
        if (init.method === 'DELETE') {
          return new Promise<Response>((resolve) => {
            resolveDelete = resolve;
          });
        }
        return jsonResponse([groceries]);
      });

      deleteButton(listItems()[0]).click();
      fixture.detectChanges();
      // The button is disabled while the request is in flight...
      expect(deleteButton(listItems()[0]).disabled).toBe(true);
      deleteButton(listItems()[0]).click();
      await flushPromises();
      expect(calls.filter((c) => c.init.method === 'DELETE').length).toBe(1);

      resolveDelete!(new Response(null, { status: 204 }));
      await flushPromises();
      fixture.detectChanges();
      expect(component.deletingId()).toBeNull();
    });
  });

  it('integration: list + create + rename + delete in one session', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');

    const transport: Category = {
      id: 'c9',
      name: 'Transport',
      type: 'expense',
      is_predefined: false,
      created_at: 1735862400,
    };
    let db = [groceries, hobbies];

    const calls = stubFetch((url, init) => {
      const method = init.method ?? 'GET';
      if (method === 'GET') {
        return jsonResponse(db);
      }
      if (method === 'POST') {
        const body = JSON.parse(String(init.body)) as { name: string; type: Category['type'] };
        const created: Category = { ...transport, name: body.name, type: body.type };
        db = [...db, created];
        return jsonResponse(created, 201);
      }
      if (method === 'PUT') {
        const id = url.split('/').pop()!;
        const body = JSON.parse(String(init.body)) as { name: string };
        db = db.map((c) => (c.id === id ? { ...c, name: body.name } : c));
        return jsonResponse(db.find((c) => c.id === id));
      }
      if (method === 'DELETE') {
        const id = url.split('/').pop()!;
        db = db.filter((c) => c.id !== id);
        return new Response(null, { status: 204 });
      }
      return jsonResponse({ error: 'unexpected request' }, 500);
    });

    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();
    expect(listItems().length).toBe(2);

    // Create a custom category.
    component.createForm.setValue({ name: 'Transport', type: 'expense' });
    fixture.detectChanges();
    const form: HTMLFormElement = fixture.nativeElement.querySelector('form.create-form');
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await flushPromises();
    fixture.detectChanges();
    expect(listItems().length).toBe(3);
    expect(fixture.nativeElement.textContent).toContain('Transport');

    // Rename "Hobbies" to "Fun".
    const hobbiesRow = Array.from(listItems()).find((li) => li.textContent?.includes('Hobbies'))!;
    (hobbiesRow.querySelector('.name-button') as HTMLButtonElement).click();
    fixture.detectChanges();
    const input: HTMLInputElement = fixture.nativeElement.querySelector(
      'li.category input.rename-input',
    );
    input.value = 'Fun';
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await flushPromises();
    fixture.detectChanges();
    expect(fixture.nativeElement.textContent).toContain('Fun');

    // Delete the renamed category.
    const funRow = Array.from(listItems()).find((li) => li.textContent?.includes('Fun'))!;
    (funRow.querySelector('button.delete') as HTMLButtonElement).click();
    await flushPromises();
    fixture.detectChanges();
    expect(listItems().length).toBe(2);
    expect(fixture.nativeElement.textContent).not.toContain('Fun');
    expect(fixture.nativeElement.textContent).toContain('Groceries');
    expect(fixture.nativeElement.textContent).toContain('Transport');

    const requests = calls.map((c) => `${c.init.method ?? 'GET'} ${c.url}`);
    expect(requests).toContain(`POST ${API_BASE_URL}/categories`);
    expect(requests).toContain(`PUT ${API_BASE_URL}/categories/c2`);
    expect(requests).toContain(`DELETE ${API_BASE_URL}/categories/c2`);
    for (const call of calls) {
      const headers = call.init.headers as Record<string, string>;
      expect(headers['Authorization']).toBe('Bearer jwt-123');
    }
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
