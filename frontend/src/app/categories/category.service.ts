import { Injectable } from '@angular/core';
import { ApiError, apiFetch } from '../shared/api-client';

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

/** Payload for `POST /categories` (see backend `CreateCategoryBody`). */
export interface CreateCategoryRequest {
  name: string;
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

  /** Creates a custom category via `POST /categories` (returns 201 + the created category). */
  async create(request: CreateCategoryRequest): Promise<Category> {
    const created = await apiFetch<Category>('/categories', { method: 'POST', body: request });
    if (created === undefined) {
      throw new ApiError(502, 'The server returned an empty response.');
    }
    return created;
  }

  /** Renames a category via `PUT /categories/{id}` (returns 200 + the updated category). */
  async rename(id: string, name: string): Promise<Category> {
    const updated = await apiFetch<Category>(`/categories/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: { name },
    });
    if (updated === undefined) {
      throw new ApiError(502, 'The server returned an empty response.');
    }
    return updated;
  }

  /**
   * Deletes a category via `DELETE /categories/{id}` (204 on success).
   * Throws an {@link ApiError} with status 409 when transactions still
   * reference the category, 404 on an unknown id.
   */
  async remove(id: string): Promise<void> {
    await apiFetch(`/categories/${encodeURIComponent(id)}`, { method: 'DELETE' });
  }
}
