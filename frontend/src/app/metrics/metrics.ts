import { Component, OnInit, computed, inject, signal } from '@angular/core';
import { ApiError } from '../shared/api-client';
import { Category, CategoryService } from '../categories/category.service';
import {
  CategorySpending,
  CategoryTrend,
  DEFAULT_TREND_MONTHS,
  MetricsService,
  MonthlyOverview,
  SavingsRate,
} from './metrics.service';

/** The current UTC month in `YYYY-MM` format. */
function currentMonth(): string {
  const now = new Date();
  return `${now.getUTCFullYear()}-${String(now.getUTCMonth() + 1).padStart(2, '0')}`;
}

/** Shifts a `YYYY-MM` month string by `delta` months (handles year boundaries). */
function shiftMonth(month: string, delta: number): string {
  const [year, mon] = month.split('-').map(Number);
  const absolute = year * 12 + (mon - 1) + delta;
  const shiftedYear = Math.floor(absolute / 12);
  const shiftedMon = (((absolute % 12) + 12) % 12) + 1;
  return `${shiftedYear}-${String(shiftedMon).padStart(2, '0')}`;
}

/** A spending row enriched with its share of the month's total expenses. */
export interface SpendingRow {
  item: CategorySpending;
  /** Percentage of total expenses (0-100), or `null` for income rows / empty months. */
  percent: number | null;
}

/** A trend data point enriched with its bar width relative to the biggest month. */
export interface TrendRow {
  point: CategoryTrend;
  /** Bar width in percent (0-100). */
  barPercent: number;
}

/**
 * Metrics dashboard page: a month selector (defaulting to the current month)
 * plus four views fed by the metrics API: spending-by-category breakdown,
 * savings rate, monthly overview cards and per-category monthly trends.
 * The route is guarded by `authGuard`, which redirects to `/login` when no
 * JWT is stored.
 */
@Component({
  selector: 'app-metrics',
  imports: [],
  templateUrl: './metrics.html',
  styleUrl: './metrics.css',
})
export class Metrics implements OnInit {
  private readonly metricsService = inject(MetricsService);
  private readonly categoryService = inject(CategoryService);

  /** The selected month, `YYYY-MM`. */
  readonly month = signal('');

  /** Per-category totals for the selected month. */
  readonly spending = signal<CategorySpending[]>([]);

  /** Savings rate for the selected month. */
  readonly savings = signal<SavingsRate | null>(null);

  /** Monthly overview for the selected month. */
  readonly overview = signal<MonthlyOverview | null>(null);

  /** All categories, used for the trends category picker. */
  readonly categories = signal<Category[]>([]);

  /** Monthly totals of the selected trends category. */
  readonly trends = signal<CategoryTrend[]>([]);

  /** The category currently shown in the trends view. */
  readonly trendCategoryId = signal<string | null>(null);

  /** How many months the trends window covers. */
  readonly trendMonths = signal(DEFAULT_TREND_MONTHS);

  /** Whether the main (non-trends) requests are in flight. */
  readonly loading = signal(true);

  /** Error message for the main requests, if any. */
  readonly error = signal<string | null>(null);

  /** Error message for the trends request, if any. */
  readonly trendsError = signal<string | null>(null);

  /** Spending rows with their percentage of the month's total expenses. */
  readonly spendingRows = computed<readonly SpendingRow[]>(() => {
    const totalExpenses = Math.abs(this.totalExpensesCents());
    return this.spending().map((item) => ({
      item,
      percent:
        item.total_cents < 0 && totalExpenses > 0
          ? (Math.abs(item.total_cents) / totalExpenses) * 100
          : null,
    }));
  });

  /** Trend rows with bar widths relative to the biggest month in the window. */
  readonly trendRows = computed<readonly TrendRow[]>(() => {
    const points = this.trends();
    const max = points.reduce((acc, point) => Math.max(acc, Math.abs(point.total_cents)), 0);
    return points.map((point) => ({
      point,
      barPercent: max > 0 ? (Math.abs(point.total_cents) / max) * 100 : 0,
    }));
  });

  ngOnInit(): void {
    this.month.set(currentMonth());
    this.load();
  }

  /**
   * (Re)loads spending, savings rate, monthly overview and the category list
   * for the selected month, then the trends of the selected category.
   */
  load(): void {
    const month = this.month();
    this.loading.set(true);
    this.error.set(null);
    this.trendsError.set(null);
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
        const trendId = this.trendCategoryId() ?? categories[0]?.id ?? null;
        this.trendCategoryId.set(trendId);
        this.loading.set(false);
        if (trendId !== null) {
          this.loadTrends(trendId);
        }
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

  /** (Re)loads the trends of one category for the current window. */
  loadTrends(categoryId: string): void {
    this.trendsError.set(null);
    this.metricsService.categoryTrends(categoryId, this.trendMonths(), this.month()).then(
      (trends) => {
        this.trends.set(trends);
      },
      (err: unknown) => {
        this.trends.set([]);
        this.trendsError.set(
          err instanceof ApiError
            ? err.message
            : 'Could not load the category trends. Please try again.',
        );
      },
    );
  }

  /** Applies a new month from the month input (`YYYY-MM`). */
  onMonthChange(event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    if (/^\d{4}-\d{2}$/.test(value) && value !== this.month()) {
      this.month.set(value);
      this.load();
    }
  }

  /** Selects the previous month and reloads. */
  previousMonth(): void {
    this.shiftMonthBy(-1);
  }

  /** Selects the next month and reloads. */
  nextMonth(): void {
    this.shiftMonthBy(1);
  }

  /** Applies a new trends category from the select. */
  onTrendCategoryChange(event: Event): void {
    const id = (event.target as HTMLSelectElement).value;
    if (id !== '' && id !== this.trendCategoryId()) {
      this.trendCategoryId.set(id);
      this.loadTrends(id);
    }
  }

  /** The signed total of all expense rows (<= 0). */
  totalExpensesCents(): number {
    return this.spending().reduce((sum, item) => sum + Math.min(0, item.total_cents), 0);
  }

  /** Formats integer cents as a decimal EUR string, e.g. `-15.50 EUR`. */
  formatCents(cents: number): string {
    const sign = cents < 0 ? '-' : '';
    return `${sign}${(Math.abs(cents) / 100).toFixed(2)} EUR`;
  }

  /** Formats a percentage with one decimal, or `n/a` when unknown. */
  formatPercent(value: number | null): string {
    return value === null ? 'n/a' : `${value.toFixed(1)}%`;
  }

  /** Shifts the selected month by `delta` and reloads. */
  private shiftMonthBy(delta: number): void {
    this.month.set(shiftMonth(this.month(), delta));
    this.load();
  }
}
