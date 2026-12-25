import { Injectable } from '@angular/core';
import { apiFetch } from '../shared/api-client';

/** Whether a category groups income or expense transactions (wire representation). */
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

/** Body of `POST /categories`. */
export interface CreateCategoryRequest {
  /** The category name (non-empty, at most 64 chars). */
  name: string;
  /** `income` or `expense`. */
  type: CategoryType;
}

/**
 * API client for the category endpoints. Requests go through the shared
 * {@link apiFetch} wrapper, which attaches the JWT bearer token.
 */
@Injectable({ providedIn: 'root' })
export class CategoryService {
  /** Lists all categories (predefined + custom) via `GET /categories`. */
  async list(): Promise<Category[]> {
    const categories = await apiFetch<Category[]>('/categories');
    return categories ?? [];
  }

  /** Creates a custom category via `POST /categories` (201 + the created category). */
  async create(request: CreateCategoryRequest): Promise<Category> {
    const created = await apiFetch<Category>('/categories', {
      method: 'POST',
      body: request,
    });
    return created as Category;
  }

  /** Renames a category via `PUT /categories/{id}` (200 + the renamed category). */
  async rename(id: string, name: string): Promise<Category> {
    const updated = await apiFetch<Category>(`/categories/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: { name },
    });
    return updated as Category;
  }
}
