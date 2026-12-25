import { Injectable } from '@angular/core';
import { apiFetch } from '../shared/api-client';

/** Whether a category is income or an expense (wire representation). */
export type CategoryType = 'income' | 'expense';

/** A category as returned by `GET /categories` (see backend `CategoryDto`). */
export interface Category {
  id: string;
  name: string;
  type: CategoryType;
  /** Whether the category was seeded by a migration (vs. user-defined). */
  is_predefined: boolean;
  /** Unix timestamp (seconds) of when the category was created. */
  created_at: number;
}

/**
 * API client for the categories endpoints. The JWT bearer token is attached
 * to every request by the shared `apiFetch` client.
 */
@Injectable({ providedIn: 'root' })
export class CategoryService {
  /** Lists all categories (predefined + custom). */
  list(): Promise<Category[]> {
    return apiFetch<Category[]>('/categories');
  }
}
