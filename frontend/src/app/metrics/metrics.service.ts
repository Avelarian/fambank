import { Injectable } from '@angular/core';
import { ApiError, apiFetch } from '../shared/api-client';

/** Whether a category groups income or expense transactions (wire representation). */
export type MetricCategoryType = 'income' | 'expense';

/** One row of `GET /metrics/spending-by-category` (see backend `CategorySpendingDto`). */
export interface CategorySpending {
  category_id: string;
  name: string;
  type: MetricCategoryType;
  /** The signed total in integer cents (negative for expenses). */
  total_cents: number;
  /** The signed total in decimal units, e.g. `"-15.50"`. */
  amount: string;
  transaction_count: number;
}

/** Response body of `GET /metrics/savings-rate` (see backend `SavingsRateDto`). */
export interface SavingsRate {
  /** The month, `YYYY-MM`. */
  month: string;
  income_cents: number;
  income: string;
  /** Expense total in cents (negative). */
  expense_cents: number;
  expense: string;
  /** Net savings in cents (income + expenses). */
  net_cents: number;
  net: string;
  /** Savings rate in percent, or `null` when the month has no income. */
  savings_rate_percent: number | null;
}

/** Response body of `GET /metrics/monthly-overview` (see backend `MonthlyOverviewDto`). */
export interface MonthlyOverview {
  month: string;
  income_cents: number;
  income: string;
  expense_cents: number;
  expense: string;
  net_cents: number;
  net: string;
  transaction_count: number;
}

/** One month of `GET /metrics/category-trends` (see backend `CategoryTrendDto`). */
export interface CategoryTrend {
  month: string;
  total_cents: number;
  amount: string;
  transaction_count: number;
}

/** Default number of months in the category trends window. */
export const DEFAULT_TREND_MONTHS = 3;

/** Builds the `?month=YYYY-MM` query string, or an empty string when omitted. */
function monthQuery(month?: string): string {
  return month ? `?month=${encodeURIComponent(month)}` : '';
}

/**
 * API client for the metrics endpoints. Requests go through the shared
 * {@link apiFetch} wrapper, which attaches the JWT bearer token. All values
 * are read server-side from the pre-computed monthly summaries.
 */
@Injectable({ providedIn: 'root' })
export class MetricsService {
  /** Per-category totals for the month via `GET /metrics/spending-by-category`. */
  async spendingByCategory(month?: string): Promise<CategorySpending[]> {
    const spending = await apiFetch<CategorySpending[]>(
      `/metrics/spending-by-category${monthQuery(month)}`,
    );
    return spending ?? [];
  }

  /** Income/expense/net savings for the month via `GET /metrics/savings-rate`. */
  async savingsRate(month?: string): Promise<SavingsRate> {
    const rate = await apiFetch<SavingsRate>(`/metrics/savings-rate${monthQuery(month)}`);
    if (rate === undefined) {
      throw new ApiError(502, 'The server returned an empty response.');
    }
    return rate;
  }

  /** Income, expenses, net and transaction count via `GET /metrics/monthly-overview`. */
  async monthlyOverview(month?: string): Promise<MonthlyOverview> {
    const overview = await apiFetch<MonthlyOverview>(
      `/metrics/monthly-overview${monthQuery(month)}`,
    );
    if (overview === undefined) {
      throw new ApiError(502, 'The server returned an empty response.');
    }
    return overview;
  }

  /**
   * Monthly totals of one category over the last `months` months (default 3),
   * ending at `month` (default: the current month), via
   * `GET /metrics/category-trends`.
   */
  async categoryTrends(
    categoryId: string,
    months: number = DEFAULT_TREND_MONTHS,
    month?: string,
  ): Promise<CategoryTrend[]> {
    const params = new URLSearchParams({
      category_id: categoryId,
      months: String(months),
    });
    if (month) {
      params.set('month', month);
    }
    const trends = await apiFetch<CategoryTrend[]>(`/metrics/category-trends?${params}`);
    return trends ?? [];
  }
}
