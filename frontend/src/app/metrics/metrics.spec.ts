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
import { Metrics } from './metrics';
import {
  CategorySpending,
  CategoryTrend,
  MetricsService,
  MonthlyOverview,
  SavingsRate,
} from './metrics.service';

/** The current UTC month in `YYYY-MM` format, like the component default. */
function currentMonth(): string {
  const now = new Date();
  return `${now.getUTCFullYear()}-${String(now.getUTCMonth() + 1).padStart(2, '0')}`;
}

/** Shifts a `YYYY-MM` month string by `delta` months. */
function shiftMonth(month: string, delta: number): string {
  const [year, mon] = month.split('-').map(Number);
  const absolute = year * 12 + (mon - 1) + delta;
  return `${Math.floor(absolute / 12)}-${String((((absolute % 12) + 12) % 12) + 1).padStart(2, '0')}`;
}

const month = currentMonth();
const prevMonth = shiftMonth(month, -1);
const prevPrevMonth = shiftMonth(month, -2);

const groceries: Category = {
  id: 'c1',
  name: 'Groceries',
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

const spending: CategorySpending[] = [
  {
    category_id: 'c1',
    name: 'Groceries',
    type: 'expense',
    total_cents: -15000,
    amount: '-150.00',
    transaction_count: 4,
  },
  {
    category_id: 'c2',
    name: 'Transport',
    type: 'expense',
    total_cents: -5000,
    amount: '-50.00',
    transaction_count: 2,
  },
  {
    category_id: 'c3',
    name: 'Salary',
    type: 'income',
    total_cents: 300000,
    amount: '3000.00',
    transaction_count: 1,
  },
];

const savings: SavingsRate = {
  month,
  income_cents: 300000,
  income: '3000.00',
  expense_cents: -20000,
  expense: '-200.00',
  net_cents: 280000,
  net: '2800.00',
  savings_rate_percent: 93.3333,
};

const overview: MonthlyOverview = {
  month,
  income_cents: 300000,
  income: '3000.00',
  expense_cents: -20000,
  expense: '-200.00',
  net_cents: 280000,
  net: '2800.00',
  transaction_count: 7,
};

const trends: CategoryTrend[] = [
  { month: prevPrevMonth, total_cents: -4000, amount: '-40.00', transaction_count: 1 },
  { month: prevMonth, total_cents: -6000, amount: '-60.00', transaction_count: 2 },
  { month, total_cents: -5000, amount: '-50.00', transaction_count: 2 },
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

/** Default API stub answering all four metrics endpoints plus GET /categories. */
function stubApi(): FetchCall[] {
  return stubFetch((url) => {
    if (url.includes('/metrics/spending-by-category')) return jsonResponse(spending);
    if (url.includes('/metrics/savings-rate')) return jsonResponse(savings);
    if (url.includes('/metrics/monthly-overview')) return jsonResponse(overview);
    if (url.includes('/metrics/category-trends')) return jsonResponse(trends);
    if (url.includes('/categories')) return jsonResponse([groceries, transport, salary]);
    return jsonResponse({ error: 'not found' }, 404);
  });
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

  /** Triggers change detection (runs ngOnInit -> initial load) and flushes it. */
  async function initWithApi(): Promise<FetchCall[]> {
    const calls = stubApi();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();
    return calls;
  }

  function metricCalls(calls: FetchCall[], path: string): FetchCall[] {
    return calls.filter((c) => c.url.startsWith(`${API_BASE_URL}${path}`));
  }

  it('defaults the month selector to the current month', async () => {
    await initWithApi();

    expect(component.month()).toBe(month);
    const input: HTMLInputElement = fixture.nativeElement.querySelector('input.month-input');
    expect(input).toBeTruthy();
    expect(input.value).toBe(month);
  });

  it('fetches all four metrics endpoints and the categories with ?month= and the JWT', async () => {
    localStorage.setItem(TOKEN_STORAGE_KEY, 'jwt-123');
    const calls = await initWithApi();

    const spendingCalls = metricCalls(calls, '/metrics/spending-by-category');
    expect(spendingCalls.length).toBe(1);
    expect(spendingCalls[0].url).toBe(
      `${API_BASE_URL}/metrics/spending-by-category?month=${month}`,
    );

    const savingsCalls = metricCalls(calls, '/metrics/savings-rate');
    expect(savingsCalls[0].url).toBe(`${API_BASE_URL}/metrics/savings-rate?month=${month}`);

    const overviewCalls = metricCalls(calls, '/metrics/monthly-overview');
    expect(overviewCalls[0].url).toBe(`${API_BASE_URL}/metrics/monthly-overview?month=${month}`);

    const trendsCalls = metricCalls(calls, '/metrics/category-trends');
    expect(trendsCalls.length).toBe(1);
    expect(trendsCalls[0].url).toBe(
      `${API_BASE_URL}/metrics/category-trends?category_id=c1&months=3&month=${month}`,
    );

    const categoryCalls = metricCalls(calls, '/categories');
    expect(categoryCalls.length).toBe(1);

    for (const call of calls) {
      const headers = call.init.headers as Record<string, string>;
      expect(headers['Authorization']).toBe('Bearer jwt-123');
    }
    expect(component.loading()).toBe(false);
    expect(component.error()).toBeNull();
  });

  it('renders the spending-by-category breakdown with EUR amounts and percentages', async () => {
    await initWithApi();

    const rows = fixture.nativeElement.querySelectorAll('li.spending-row');
    expect(rows.length).toBe(3);
    expect(rows[0].textContent).toContain('Groceries');
    expect(rows[0].textContent).toContain('-150.00 EUR');
    expect(rows[0].textContent).toContain('75.0%');
    expect(rows[1].textContent).toContain('Transport');
    expect(rows[1].textContent).toContain('-50.00 EUR');
    expect(rows[1].textContent).toContain('25.0%');
    // Income rows have no spending percentage.
    expect(rows[2].textContent).toContain('Salary');
    expect(rows[2].textContent).toContain('3000.00 EUR');
    expect(rows[2].querySelector('.spending-percent')?.textContent?.trim()).toBe('-');

    expect(component.spendingRows()[0].percent).toBeCloseTo(75);
    expect(component.spendingRows()[1].percent).toBeCloseTo(25);
    expect(component.spendingRows()[2].percent).toBeNull();
  });

  it('renders the savings rate with income, expenses, net EUR and savings percent', async () => {
    await initWithApi();

    const panel: HTMLElement = fixture.nativeElement.querySelector('.savings-panel');
    expect(panel).toBeTruthy();
    expect(panel.textContent).toContain('3000.00 EUR');
    expect(panel.textContent).toContain('-200.00 EUR');
    expect(panel.textContent).toContain('2800.00 EUR');
    expect(panel.textContent).toContain('93.3%');
  });

  it('renders the monthly overview cards', async () => {
    await initWithApi();

    const cards = fixture.nativeElement.querySelectorAll('.overview-cards .card');
    expect(cards.length).toBe(4);
    const text = fixture.nativeElement.querySelector('.overview-panel').textContent;
    expect(text).toContain('Income');
    expect(text).toContain('3000.00 EUR');
    expect(text).toContain('Expenses');
    expect(text).toContain('-200.00 EUR');
    expect(text).toContain('Net');
    expect(text).toContain('2800.00 EUR');
    expect(text).toContain('Transactions');
    expect(text).toContain('7');
  });

  it('renders the category trends for the selected category', async () => {
    await initWithApi();

    expect(component.trendCategoryId()).toBe('c1');
    const rows = fixture.nativeElement.querySelectorAll('li.trend-row');
    expect(rows.length).toBe(3);
    expect(rows[0].textContent).toContain(prevPrevMonth);
    expect(rows[0].textContent).toContain('-40.00 EUR');
    expect(rows[1].textContent).toContain(prevMonth);
    expect(rows[1].textContent).toContain('-60.00 EUR');
    expect(rows[2].textContent).toContain(month);
    expect(rows[2].textContent).toContain('-50.00 EUR');
  });

  it('reloads all metrics with the new month when the month input changes', async () => {
    const calls = await initWithApi();
    const target = shiftMonth(month, -3);

    const input: HTMLInputElement = fixture.nativeElement.querySelector('input.month-input');
    input.value = target;
    input.dispatchEvent(new Event('change'));
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.month()).toBe(target);
    const later = calls.filter((c) => c.url.includes(`month=${target}`));
    expect(later.length).toBeGreaterThanOrEqual(4);
    expect(metricCalls(later, '/metrics/savings-rate')[0].url).toBe(
      `${API_BASE_URL}/metrics/savings-rate?month=${target}`,
    );
    expect(metricCalls(later, '/metrics/category-trends')[0].url).toContain(`month=${target}`);
  });

  it('shifts the month with the previous/next buttons and reloads', async () => {
    const calls = await initWithApi();

    (fixture.nativeElement.querySelector('button.month-prev') as HTMLButtonElement).click();
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.month()).toBe(prevMonth);
    expect(
      metricCalls(calls, '/metrics/monthly-overview').some((c) =>
        c.url.includes(`month=${prevMonth}`),
      ),
    ).toBe(true);

    (fixture.nativeElement.querySelector('button.month-next') as HTMLButtonElement).click();
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.month()).toBe(month);
  });

  it('reloads the trends with the new category when the trend select changes', async () => {
    const calls = await initWithApi();

    const select: HTMLSelectElement = fixture.nativeElement.querySelector('select.trend-category');
    expect(select).toBeTruthy();
    select.value = 'c2';
    select.dispatchEvent(new Event('change'));
    await flushPromises();
    fixture.detectChanges();

    expect(component.trendCategoryId()).toBe('c2');
    const trendCalls = metricCalls(calls, '/metrics/category-trends');
    expect(trendCalls.length).toBe(2);
    expect(trendCalls[1].url).toBe(
      `${API_BASE_URL}/metrics/category-trends?category_id=c2&months=3&month=${month}`,
    );
  });

  it('reloads everything when Refresh is clicked', async () => {
    const calls = await initWithApi();
    const before = calls.length;

    (fixture.nativeElement.querySelector('button.refresh') as HTMLButtonElement).click();
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(calls.length).toBeGreaterThan(before);
  });

  it('shows a session-expired error when a metrics request fails with 401', async () => {
    stubFetch(() => jsonResponse({ error: 'missing bearer token' }, 401));
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.loading()).toBe(false);
    expect(component.error()).toContain('session has expired');
    const alert: HTMLElement | null = fixture.nativeElement.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain(component.error()!);
  });

  it('shows a generic error when a metrics request fails otherwise', async () => {
    stubFetch((url) =>
      url.includes('/categories') ? jsonResponse([groceries]) : new Response(null, { status: 500 }),
    );
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.error()).toBe('Could not load metrics. Please try again.');
  });

  it('shows an empty spending state when there is no spending for the month', async () => {
    stubFetch((url) => {
      if (url.includes('/metrics/spending-by-category')) return jsonResponse([]);
      if (url.includes('/metrics/savings-rate'))
        return jsonResponse({ ...savings, savings_rate_percent: null });
      if (url.includes('/metrics/monthly-overview')) return jsonResponse(overview);
      if (url.includes('/metrics/category-trends')) return jsonResponse([]);
      if (url.includes('/categories')) return jsonResponse([groceries]);
      return jsonResponse({ error: 'not found' }, 404);
    });
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelectorAll('li.spending-row').length).toBe(0);
    expect(fixture.nativeElement.textContent).toContain('No spending recorded for this month');
    // A month without income shows n/a for the savings rate.
    expect(fixture.nativeElement.querySelector('.savings-panel').textContent).toContain('n/a');
  });

  it('keeps the main panels and shows a trends error when the trends request fails', async () => {
    stubFetch((url) => {
      if (url.includes('/metrics/category-trends'))
        return jsonResponse({ error: 'category not found' }, 404);
      if (url.includes('/metrics/spending-by-category')) return jsonResponse(spending);
      if (url.includes('/metrics/savings-rate')) return jsonResponse(savings);
      if (url.includes('/metrics/monthly-overview')) return jsonResponse(overview);
      if (url.includes('/categories')) return jsonResponse([groceries]);
      return jsonResponse({ error: 'not found' }, 404);
    });
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();
    await flushPromises();
    fixture.detectChanges();

    expect(component.error()).toBeNull();
    expect(component.trendsError()).toBe('category not found');
    expect(fixture.nativeElement.querySelectorAll('li.spending-row').length).toBe(3);
    expect(fixture.nativeElement.textContent).toContain('category not found');
  });

  describe('formatting helpers', () => {
    it('formats cents as an EUR string with two decimals and a sign', () => {
      expect(component.formatCents(-1550)).toBe('-15.50 EUR');
      expect(component.formatCents(280000)).toBe('2800.00 EUR');
      expect(component.formatCents(0)).toBe('0.00 EUR');
      expect(component.formatCents(5)).toBe('0.05 EUR');
    });

    it('formats percentages with one decimal, or n/a for null', () => {
      expect(component.formatPercent(93.3333)).toBe('93.3%');
      expect(component.formatPercent(0)).toBe('0.0%');
      expect(component.formatPercent(null)).toBe('n/a');
    });
  });
});

describe('MetricsService', () => {
  let service: MetricsService;

  beforeEach(() => {
    localStorage.clear();
    TestBed.configureTestingModule({});
    service = TestBed.inject(MetricsService);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  it('omits the query string entirely when no month is given', async () => {
    const calls = stubFetch(() => jsonResponse([]));

    await service.spendingByCategory();

    expect(calls.length).toBe(1);
    expect(calls[0].url).toBe(`${API_BASE_URL}/metrics/spending-by-category`);
  });

  it('appends ?month= when a month is given', async () => {
    const calls = stubFetch(() => jsonResponse(savings));

    const rate = await service.savingsRate('2025-01');

    expect(calls[0].url).toBe(`${API_BASE_URL}/metrics/savings-rate?month=2025-01`);
    expect(rate.month).toBe(month);
  });

  it('builds the category-trends query with category_id, months and month', async () => {
    const calls = stubFetch(() => jsonResponse(trends));

    const result = await service.categoryTrends('c9', 6, '2025-02');

    expect(calls[0].url).toBe(
      `${API_BASE_URL}/metrics/category-trends?category_id=c9&months=6&month=2025-02`,
    );
    expect(result).toEqual(trends);
  });

  it('defaults months to 3 in the category-trends query', async () => {
    const calls = stubFetch(() => jsonResponse([]));

    await service.categoryTrends('c1');

    expect(calls[0].url).toBe(`${API_BASE_URL}/metrics/category-trends?category_id=c1&months=3`);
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
