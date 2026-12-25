import { Component, OnInit, inject, signal } from '@angular/core';
import { ApiError } from '../shared/api-client';
import { Category, CategoryService } from './category.service';

/**
 * Categories page: lists all categories (predefined + custom) returned by
 * `GET /categories`. The route is guarded by `authGuard`, which redirects
 * to `/login` when no JWT is stored.
 */
@Component({
  selector: 'app-categories',
  templateUrl: './categories.html',
  styleUrl: './categories.css',
})
export class Categories implements OnInit {
  private readonly categoryService = inject(CategoryService);

  /** All categories (predefined + custom). */
  readonly categories = signal<Category[]>([]);

  /** Whether the initial/refresh list request is in flight. */
  readonly loading = signal(true);

  /** Error message for the list request, if any. */
  readonly error = signal<string | null>(null);

  ngOnInit(): void {
    this.load();
  }

  /** (Re)loads the category list via `GET /categories`. */
  load(): void {
    this.loading.set(true);
    this.error.set(null);
    this.categoryService.list().then(
      (categories) => {
        this.categories.set(categories);
        this.loading.set(false);
      },
      (err: unknown) => {
        this.loading.set(false);
        this.error.set(
          err instanceof ApiError && err.status === 401
            ? 'Your session has expired. Please log in again.'
            : 'Could not load categories. Please try again.',
        );
      },
    );
  }
}
