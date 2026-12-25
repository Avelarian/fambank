import { Component, OnInit, inject, signal } from '@angular/core';
import { Category, CategoryService } from '../categories/category.service';
import { ApiError } from '../shared/api-client';
import {
  CategorySpending,
  CategoryTrendPoint,
  DEFAULT_TREND_MONTHS,
  MetricsService,
  MonthlyOverview,
  SavingsRate,
} from './metrics.service';

/** The current month in `YYYY-MM` (UTC), the default of the month selector. */
function currentMonth(): string {
  return new Date().toISOString().slice(0, 7);
}

/** Whether a string is a well-formed `YYYY-MM` month. */
function isMonth(value: string): boolean {
  return /^\d{4}-\d{2}$/.test(value);
}

/**
 * Metrics dashboard page: a month selector (defaulting to the current month)
 * plus the four metric views of spec 002 — spending by category, savings
 * rate, monthly overview and category trends. All data is fetched from the
 * `GET /metrics/*` endpoints with the JWT bearer token. The route is guarded
 * by `authGuard`, which redirects to `/login` when no JWT is stored.
 */
@Component({
  selector: 'app-metrics',
  templateUrl: './metrics.html',
  styleUrl: './metrics.css',
})
export class Metrics implements OnInit {
  private readonly metricsService = inject(MetricsService);
  private readonly categoryService = inject(CategoryService);

  /** The selected month, `YYYY-MM`; defaults to the current month. */
  readonly month = signal(currentMonth());

  /** Per-category totals for the selected month. */
  readonly spending = signal<CategorySpending[]>([]);

  /** Savings rate for the selected month. */
  readonly savings = signal<SavingsRate | null>(null);

  /** Monthly overview for the selected month. */
  readonly overview = signal<MonthlyOverview | null>(null);

  /** All categories (predefined + custom), used for the trends selector. */
  readonly categories = signal<Category[]>([]);

  /** Monthly totals of the selected trend category. */
  readonly trends = signal<CategoryTrendPoint[]>([]);

  /** The category the trends are shown for; defaults to the first category. */
  readonly trendCategoryId = signal<string | null>(null);

  /** How many months the trend covers (default 3). */
  readonly trendMonths = signal(DEFAULT_TREND_MONTHS);

  /** Whether the main metrics request is in flight. */
  readonly loading = signal(true);

  /** Error message for the main metrics request, if any. */
  readonly error = signal<string | null>(null);

  /** Whether the trends request is in flight. */
  readonly trendsLoading = signal(false);

  /** Error message for the trends request, if any. */
  readonly trendsError = signal<string | null>(null);

  ngOnInit(): void {
    this.loadAll();
  }

  /** (Re)loads the categories and every metric for the selected month. */
  loadAll(): void {
    this.loading.set(true);
    this.error.set(null);
    const month = this.month();
    Promise.all([
      this.metricsService.spendingByCategory(month),
      this.metricsService.savingsRate(month),
      this.metricsService.monthlyOverview(month),
      this.categoryService.list(),
    ]).then(
      ([spending, savings, overview, categories]) => {
        this.spending.set(spending);
        this.savings.set(savings);
        this.overview.set(overview);
        this.categories.set(categories);
        if (this.trendCategoryId() === null && categories.length > 0) {
          this.trendCategoryId.set(categories[0].id);
        }
        this.loading.set(false);
        this.loadTrends();
      },
      (err: unknown) => {
        this.loading.set(false);
        this.error.set(
          err instanceof ApiError && err.status === 401
            ? 'Your session has expired. Please log in again.'
            : 'Could not load metrics. Please try again.',
        );
      },
    );
  }

  /** Applies a new month from the month selector and reloads all metrics. */
  onMonthChange(event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    if (!isMonth(value) || value === this.month()) {
      return;
    }
    this.month.set(value);
    this.loadAll();
  }

  /** Moves the selected month by `delta` months (e.g. -1 / +1) and reloads. */
  shiftMonth(delta: number): void {
    const [year, month] = this.month().split('-').map(Number);
    const absolute = year * 12 + (month - 1) + delta;
    const nextYear = Math.floor(absolute / 12);
    const nextMonth = (absolute % 12) + 1;
    this.month.set(`${String(nextYear).padStart(4, '0')}-${String(nextMonth).padStart(2, '0')}`);
    this.loadAll();
  }

  /** Applies a new trend category and reloads the trends. */
  onTrendCategoryChange(event: Event): void {
    const value = (event.target as HTMLSelectElement).value;
    if (value === '' || value === this.trendCategoryId()) {
      return;
    }
    this.trendCategoryId.set(value);
    this.loadTrends();
  }

  /** Applies a new trend window (number of months) and reloads the trends. */
  onTrendMonthsChange(event: Event): void {
    const value = Number((event.target as HTMLSelectElement).value);
    if (!Number.isInteger(value) || value <= 0 || value === this.trendMonths()) {
      return;
    }
    this.trendMonths.set(value);
    this.loadTrends();
  }

  /** (Re)loads the category trends for the selected category, months and month. */
  loadTrends(): void {
    const categoryId = this.trendCategoryId();
    if (categoryId === null) {
      this.trends.set([]);
      return;
    }
    this.trendsLoading.set(true);
    this.trendsError.set(null);
    this.metricsService.categoryTrends(categoryId, this.trendMonths(), this.month()).then(
      (points) => {
        this.trends.set(points);
        this.trendsLoading.set(false);
      },
      (err: unknown) => {
        this.trendsLoading.set(false);
        this.trends.set([]);
        this.trendsError.set(
          err instanceof ApiError
            ? err.message
            : 'Could not load the category trends. Please try again.',
        );
      },
    );
  }

  /** Signed sum of the expense totals in the spending breakdown (<= 0). */
  totalExpenseCents(): number {
    return this.spending().reduce((sum, item) => sum + Math.min(item.total_cents, 0), 0);
  }

  /** Share of the total expenses (in %) a category total accounts for. */
  percentage(totalCents: number): number {
    const total = Math.abs(this.totalExpenseCents());
    if (total === 0) {
      return 0;
    }
    return (Math.abs(totalCents) / total) * 100;
  }

  /** Formats integer cents as a € amount, e.g. `-1550` -> `-€15.50`. */
  formatEur(cents: number): string {
    const sign = cents < 0 ? '-' : '';
    return `${sign}€${(Math.abs(cents) / 100).toFixed(2)}`;
  }

  /** Formats a savings rate percentage, or a dash when undefined. */
  formatPercent(value: number | null | undefined): string {
    return value === null || value === undefined ? '—' : `${value.toFixed(1)} %`;
  }
}
