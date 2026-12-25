import { Component, OnInit, inject, signal } from '@angular/core';
import { ApiError } from '../shared/api-client';
import { Category, CategoryService } from './category.service';

/**
 * Categories page: lists all categories (predefined + custom) returned by
 * `GET /categories`. The route is protected by `authGuard`, which redirects
 * to `/login` when no JWT is present.
 */
@Component({
  selector: 'app-categories',
  imports: [],
  templateUrl: './categories.html',
  styleUrl: './categories.css',
})
export class Categories implements OnInit {
  private readonly categoryService = inject(CategoryService);

  /** All categories (predefined + custom). */
  readonly categories = signal<Category[]>([]);

  /** Whether the list request is in flight. */
  readonly loading = signal(true);

  /** Error message for the list request, if any. */
  readonly error = signal<string | null>(null);

  ngOnInit(): void {
    void this.load();
  }

  /** (Re)loads the category list. */
  async load(): Promise<void> {
    this.loading.set(true);
    this.error.set(null);
    try {
      this.categories.set(await this.categoryService.list());
    } catch (err) {
      this.error.set(
        err instanceof ApiError && err.status === 401
          ? 'Your session has expired. Please log in again.'
          : 'Could not load categories. Please try again.',
      );
    } finally {
      this.loading.set(false);
    }
  }
}
