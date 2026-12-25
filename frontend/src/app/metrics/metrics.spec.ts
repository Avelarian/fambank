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
import { Category } from '../categories/category.service';
import {
  CategorySpending,
  CategoryTrendPoint,
  MonthlyOverview,
  SavingsRate,
} from './metrics.service';
import { Metrics } from './metrics';

/** The current month in `YYYY-MM` (UTC), matching the component default. */
const CURRENT_MONTH = new Date().toISOString().slice(0, 7);

/** The month `n` months before the current one, `YYYY-MM` (UTC). */
function previousMonth(n: number): string {
  const date = new Date();
  date.setUTCMonth(date.getUTCMonth() - n);
  return date.toISOString().slice(0, 7);
}

const food: Category = {
  id: 'c1',
  name: 'Food',
  type: 'expense',
  is_predefined: true,
  created_at: 1735689600,
};

const transport: Category = {
  id: 'c2',
  name: 'Transport',
  type: 'expense',
  is_predefined: true,
  created_at: 1735689600,
};

const salary: Category = {
  id: 'c3',
  name: 'Salary',
  type: 'income',
  is_predefined: true,
  created_at: 1735689600,
};

const categories: Category[] = [food, transport, salary];

const spending: CategorySpending[] = [
  {
    category_id: 'c1',
    name: 'Food',
    type: 'expense',
    total_cents: -3000,
    amount: '-30.00',
    transaction_count: 5,
  },
  {
    category_id: 'c2',
    name: 'Transport',
    type: 'expense',
    total_cents: -1000,
    amount: '-10.00',
    transaction_count: 2,
  },
  {
    category_id: 'c3',
    name: 'Salary',
    type: 'income',
    total_cents: 100000,
    amount: '1000.00',
    transaction_count: 1,
  },
];

const savings: SavingsRate = {
  month: CURRENT_MONTH,
  income_cents: 100000,
  income: '1000.00',
  expense_cents: -4000,
  expense: '-40.00',
  net_cents: 96000,
  net: '960.00',
  savings_rate_percent: 96,
};

const overview: MonthlyOverview = {
  month: CURRENT_MONTH,
  income_cents: 100000,
  income: '1000.00',
  expense_cents: -4000,
  expense: '-40.00',
  net_cents: 96000,
  net: '960.00',
  transaction_count: 8,
};

const trends: CategoryTrendPoint[] = [
  { month: previousMonth(2), total_cents: -1000, amount: '-10.00', transaction_count: 1 },
  { month: previousMonth(1), total_cents: -1500, amount: '-15.00', transaction_count: 2 },
  { month: CURRENT_MONTH, total_cents: -3000, amount: '-30.00', transaction_count: 5 },
];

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

/** Default handler serving all metrics endpoints plus the category list. */
function defaultHandler(url: string): Response {
  if (url.startsWith(`${API_BASE_URL}/metrics/spending-by-category`)) {
    return jsonResponse(spending);
  }
  if (url.startsWith(`${API_BASE_URL}/metrics/savings-rate`)) {
    return jsonResponse(savings);
  }
  if (url.startsWith(`${API_BASE_URL}/metrics/monthly-overview`)) {
    return jsonResponse(overview);
  }
  if (url.startsWith(`${API_BASE_URL}/metrics/category-trends`)) {
    return jsonResponse(trends);
  }
  if (url.startsWith(`${API_BASE_URL}/categories`)) {
    return jsonResponse(categories);
  }
  return jsonResponse({ error: `unexpected request: ${url}` }, 500);
}

describe('Metrics', () => {
  let fixture: ComponentFixture<Metrics>;
  let component: Metrics;

  beforeEach(async () => {
    localStorage.clear();
    await TestBed.configureTestingModule({
      imports: [Metrics],
      providers: [provideRouter(routes)],
    }).compileComponents();
    fixture = TestBed.createComponent(Metrics);
    component = fixture.componentInstance;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  /** Triggers change detection (runs ngOnInit) and flushes the fetch chains. */
  async function initWith(
    handler: (url: string, init: RequestInit) => Response = defaultHandler,
  ): Promise<FetchCall[]> {
    const calls = stubFetch(handler);
    fixture.detectChanges();
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();
    return calls;
  }

  function spendingRows(): NodeListOf<HTMLElement> {
    return fixture.nativeElement.querySelectorAll('li.spending-row');
  }

  function trendRows(): NodeListOf<HTMLElement> {
    return fixture.nativeElement.querySelectorAll('li.trend-row');
  }

  it('fetches all metrics endpoints and the category list for the current month on init', async () => {
    const calls = await initWith();

    const urls = calls.map((c) => c.url);
    expect(urls).toContain(`${API_BASE_URL}/metrics/spending-by-category?month=${CURRENT_MONTH}`);
    expect(urls).toContain(`${API_BASE_URL}/metrics/savings-rate?month=${CURRENT_MONTH}`);
    expect(urls).toContain(`${API_BASE_URL}/metrics/monthly-overview?month=${CURRENT_MONTH}`);
    expect(urls).toContain(
      `${API_BASE_URL}/metrics/category-trends?category_id=c1&months=3&month=${CURRENT_MONTH}`,
    );
    expect(urls).toContain(`${API_BASE_URL}/categories`);
    for (const call of calls) {
      expect(call.init.method ?? 'GET').toBe('GET');
    }
    expect(component.loading()).toBe(false);
    expect(component.error()).toBeNull();
    expect(component.month()).toBe(CURRENT_MONTH);
  });

  it('sends the stored JWT as a bearer token with every metrics request', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');

    const calls = await initWith();

    expect(calls.length).toBeGreaterThanOrEqual(5);
    for (const call of calls) {
      const headers = call.init.headers as Record<string, string>;
      expect(headers['Authorization']).toBe('Bearer jwt-123');
    }
  });

  it('sends no Authorization header when no token is stored', async () => {
    const calls = await initWith();

    for (const call of calls) {
      const headers = call.init.headers as Record<string, string>;
      expect(headers['Authorization']).toBeUndefined();
    }
  });

  it('shows a month selector defaulting to the current month', async () => {
    await initWith();

    const input: HTMLInputElement = fixture.nativeElement.querySelector('input.month-selector');
    expect(input).toBeTruthy();
    expect(input.type).toBe('month');
    expect(input.value).toBe(CURRENT_MONTH);
    expect(component.month()).toBe(CURRENT_MONTH);
  });

  it('renders the spending-by-category breakdown with € amounts and percentages', async () => {
    await initWith();

    const rows = spendingRows();
    expect(rows.length).toBe(3);
    expect(rows[0].textContent).toContain('Food');
    expect(rows[0].textContent).toContain('-€30.00');
    expect(rows[0].textContent).toContain('75.0 %');
    expect(rows[1].textContent).toContain('Transport');
    expect(rows[1].textContent).toContain('-€10.00');
    expect(rows[1].textContent).toContain('25.0 %');
    // Income rows show the amount but no expense percentage.
    expect(rows[2].textContent).toContain('Salary');
    expect(rows[2].textContent).toContain('€1000.00');
    expect(rows[2].textContent).toContain('—');
  });

  it('renders the savings rate with income, expenses, net € and savings %', async () => {
    await initWith();

    const panel: HTMLElement = fixture.nativeElement.querySelector('.savings-panel');
    expect(panel.textContent).toContain('Savings rate');
    expect(panel.querySelector('.savings-income')?.textContent).toContain('€1000.00');
    expect(panel.querySelector('.savings-expense')?.textContent).toContain('-€40.00');
    expect(panel.querySelector('.savings-net')?.textContent).toContain('€960.00');
    expect(panel.querySelector('.savings-rate')?.textContent).toContain('96.0 %');
  });

  it('renders the savings rate as a dash when the month has no income', async () => {
    await initWith((url) =>
      url.startsWith(`${API_BASE_URL}/metrics/savings-rate`)
        ? jsonResponse({
            ...savings,
            income_cents: 0,
            income: '0.00',
            net_cents: -4000,
            net: '-40.00',
            savings_rate_percent: null,
          })
        : defaultHandler(url),
    );

    expect(fixture.nativeElement.querySelector('.savings-rate')?.textContent).toContain('—');
  });

  it('renders the monthly overview as summary cards', async () => {
    await initWith();

    const panel: HTMLElement = fixture.nativeElement.querySelector('.overview-panel');
    expect(panel.textContent).toContain(CURRENT_MONTH);
    expect(panel.querySelector('.card-income .card-value')?.textContent).toContain('€1000.00');
    expect(panel.querySelector('.card-expense .card-value')?.textContent).toContain('-€40.00');
    expect(panel.querySelector('.card-net .card-value')?.textContent).toContain('€960.00');
    expect(panel.querySelector('.card-count .card-value')?.textContent).toContain('8');
  });

  it('renders the category trends as a per-month comparison', async () => {
    await initWith();

    const rows = trendRows();
    expect(rows.length).toBe(3);
    expect(rows[0].textContent).toContain(previousMonth(2));
    expect(rows[0].textContent).toContain('-€10.00');
    expect(rows[2].textContent).toContain(CURRENT_MONTH);
    expect(rows[2].textContent).toContain('-€30.00');
    expect(component.trends()).toEqual(trends);
    expect(component.trendCategoryId()).toBe('c1');
  });

  it('shows an empty state when there is no spending for the month', async () => {
    await initWith((url) =>
      url.startsWith(`${API_BASE_URL}/metrics/spending-by-category`)
        ? jsonResponse([])
        : defaultHandler(url),
    );

    expect(spendingRows().length).toBe(0);
    expect(fixture.nativeElement.textContent).toContain(`No spending in ${CURRENT_MONTH}`);
  });

  it('reloads every metric for the newly selected month', async () => {
    const calls = await initWith();
    expect(calls.length).toBe(5);

    const reloadCalls = stubFetch(defaultHandler);
    const input: HTMLInputElement = fixture.nativeElement.querySelector('input.month-selector');
    input.value = '2025-01';
    input.dispatchEvent(new Event('change'));
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();

    expect(component.month()).toBe('2025-01');
    const urls = reloadCalls.map((c) => c.url);
    expect(urls).toContain(`${API_BASE_URL}/metrics/spending-by-category?month=2025-01`);
    expect(urls).toContain(`${API_BASE_URL}/metrics/savings-rate?month=2025-01`);
    expect(urls).toContain(`${API_BASE_URL}/metrics/monthly-overview?month=2025-01`);
    expect(urls).toContain(
      `${API_BASE_URL}/metrics/category-trends?category_id=c1&months=3&month=2025-01`,
    );
    const updated: HTMLInputElement = fixture.nativeElement.querySelector('input.month-selector');
    expect(updated.value).toBe('2025-01');
  });

  it('ignores a malformed month value in the selector', async () => {
    const calls = await initWith();

    stubFetch(defaultHandler);
    const input: HTMLInputElement = fixture.nativeElement.querySelector('input.month-selector');
    input.value = 'not-a-month';
    input.dispatchEvent(new Event('change'));
    await flushPromises();
    fixture.detectChanges();

    expect(component.month()).toBe(CURRENT_MONTH);
    expect(calls.length).toBe(5);
  });

  it('shifts the month with the previous/next buttons', async () => {
    await initWith();

    stubFetch(defaultHandler);
    const prev: HTMLButtonElement = fixture.nativeElement.querySelector('button.prev-month');
    prev.click();
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();
    expect(component.month()).toBe(previousMonth(1));

    const next: HTMLButtonElement = fixture.nativeElement.querySelector('button.next-month');
    next.click();
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();
    expect(component.month()).toBe(CURRENT_MONTH);
  });

  it('reloads the trends when another category or month count is selected', async () => {
    await initWith();

    const trendCalls = stubFetch(defaultHandler);
    const categorySelect: HTMLSelectElement =
      fixture.nativeElement.querySelector('select.trend-category');
    categorySelect.value = 'c2';
    categorySelect.dispatchEvent(new Event('change'));
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();

    expect(component.trendCategoryId()).toBe('c2');
    expect(trendCalls.some((c) => c.url.includes('category-trends?category_id=c2&months=3'))).toBe(
      true,
    );

    const monthsSelect: HTMLSelectElement =
      fixture.nativeElement.querySelector('select.trend-months');
    monthsSelect.value = '6';
    monthsSelect.dispatchEvent(new Event('change'));
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();

    expect(component.trendMonths()).toBe(6);
    expect(trendCalls.some((c) => c.url.includes('category-trends?category_id=c2&months=6'))).toBe(
      true,
    );
  });

  it('shows a session-expired error when a metrics request fails with 401', async () => {
    await initWith((url) =>
      url.includes('/metrics/')
        ? jsonResponse({ error: 'missing bearer token' }, 401)
        : defaultHandler(url),
    );

    expect(component.loading()).toBe(false);
    expect(component.error()).toContain('session has expired');
    const alert: HTMLElement | null = fixture.nativeElement.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain('session has expired');
  });

  it('shows a generic error when a metrics request fails otherwise', async () => {
    await initWith(() => new Response(null, { status: 500 }));

    expect(component.error()).toBe('Could not load metrics. Please try again.');
    expect(fixture.nativeElement.textContent).toContain('Could not load metrics');
  });

  it('shows a trends error when the category-trends request fails', async () => {
    await initWith((url) =>
      url.includes('category-trends')
        ? jsonResponse({ error: 'category not found' }, 404)
        : defaultHandler(url),
    );

    expect(component.loading()).toBe(false);
    expect(component.error()).toBeNull();
    expect(component.trendsError()).toBe('category not found');
    expect(trendRows().length).toBe(0);
    expect(fixture.nativeElement.textContent).toContain('category not found');
  });

  it('reloads all metrics when Refresh is clicked', async () => {
    const calls = await initWith();
    expect(calls.length).toBe(5);

    const reloadCalls = stubFetch(defaultHandler);
    const button: HTMLButtonElement = fixture.nativeElement.querySelector('button.refresh');
    button.click();
    await flushPromises();
    await flushPromises();
    fixture.detectChanges();

    const urls = reloadCalls.map((c) => c.url);
    expect(urls).toContain(`${API_BASE_URL}/metrics/savings-rate?month=${CURRENT_MONTH}`);
  });
});

describe('metrics route', () => {
  beforeEach(() => {
    localStorage.clear();
    TestBed.configureTestingModule({ providers: [provideRouter(routes)] });
  });

  afterEach(() => {
    localStorage.clear();
  });

  function runGuard(): ReturnType<typeof authGuard> {
    const route = {} as ActivatedRouteSnapshot;
    const state = { url: '/metrics' } as RouterStateSnapshot;
    return TestBed.runInInjectionContext(() => authGuard(route, state));
  }

  it('registers /metrics with the Metrics component behind authGuard', () => {
    const route = routes.find((r) => r.path === 'metrics');
    expect(route).toBeDefined();
    expect(route?.component).toBe(Metrics);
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
