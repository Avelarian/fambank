import { Injectable } from '@angular/core';
import { ApiError, apiFetch } from '../shared/api-client';
import { CategoryType } from '../categories/category.service';

/** One category's total in `GET /metrics/spending-by-category` (see backend `CategorySpendingDto`). */
export interface CategorySpending {
  category_id: string;
  name: string;
  type: CategoryType;
  /** Signed total in integer cents (negative for expenses). */
  total_cents: number;
  /** Signed total in decimal units, e.g. `"-15.50"`. */
  amount: string;
  transaction_count: number;
}

/** Response body of `GET /metrics/savings-rate` (see backend `SavingsRateDto`). */
export interface SavingsRate {
  /** The month, `YYYY-MM`. */
  month: string;
  income_cents: number;
  income: string;
  /** Negative. */
  expense_cents: number;
  expense: string;
  net_cents: number;
  net: string;
  /** `null` when the month has no income. */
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
export interface CategoryTrendPoint {
  /** The month, `YYYY-MM`. */
  month: string;
  total_cents: number;
  amount: string;
  transaction_count: number;
}

/** Default number of months in a category trend (mirrors the backend default). */
export const DEFAULT_TREND_MONTHS = 3;

/** Builds the `?month=YYYY-MM` query string, or an empty string when no month is given. */
function monthQuery(month?: string): string {
  return month === undefined || month === '' ? '' : `?month=${encodeURIComponent(month)}`;
}

/**
 * API client for the metrics endpoints. Requests go through the shared
 * {@link apiFetch} wrapper, which attaches the JWT bearer token.
 */
@Injectable({ providedIn: 'root' })
export class MetricsService {
  /** Total € spent per category for the month via `GET /metrics/spending-by-category`. */
  async spendingByCategory(month?: string): Promise<CategorySpending[]> {
    const spending = await apiFetch<CategorySpending[]>(
      `/metrics/spending-by-category${monthQuery(month)}`,
    );
    return spending ?? [];
  }

  /** Income, expenses, net savings and savings rate for the month. */
  async savingsRate(month?: string): Promise<SavingsRate> {
    const rate = await apiFetch<SavingsRate>(`/metrics/savings-rate${monthQuery(month)}`);
    if (rate === undefined) {
      throw new ApiError(502, 'The server returned an empty response.');
    }
    return rate;
  }

  /** Income, expenses, net and transaction count for the month. */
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
   * Monthly totals of one category over the last `months` months (ending at
   * `month`, default the current month) via `GET /metrics/category-trends`.
   */
  async categoryTrends(
    categoryId: string,
    months: number = DEFAULT_TREND_MONTHS,
    month?: string,
  ): Promise<CategoryTrendPoint[]> {
    const params = new URLSearchParams({
      category_id: categoryId,
      months: String(months),
    });
    if (month !== undefined && month !== '') {
      params.set('month', month);
    }
    const points = await apiFetch<CategoryTrendPoint[]>(`/metrics/category-trends?${params}`);
    return points ?? [];
  }
}
