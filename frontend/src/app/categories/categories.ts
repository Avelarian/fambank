import { Component, OnInit, inject, signal } from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { ApiError } from '../shared/api-client';
import { Category, CategoryService, CategoryType } from './category.service';

/**
 * Categories page: lists all categories (predefined + custom) returned by
 * `GET /categories`, provides a form to create a custom category via
 * `POST /categories`, and supports inline renaming (click a name, save on
 * blur/Enter) via `PUT /categories/{id}`. The route is guarded by
 * `authGuard`, which redirects to `/login` when no JWT is stored.
 */
@Component({
  selector: 'app-categories',
  imports: [ReactiveFormsModule],
  templateUrl: './categories.html',
  styleUrl: './categories.css',
})
export class Categories implements OnInit {
  private readonly fb = inject(FormBuilder);
  private readonly categoryService = inject(CategoryService);

  /** All categories (predefined + custom). */
  readonly categories = signal<Category[]>([]);

  /** Whether the initial/refresh list request is in flight. */
  readonly loading = signal(true);

  /** Error message for the list/rename requests, if any. */
  readonly error = signal<string | null>(null);

  /** Whether a create request is in flight. */
  readonly creating = signal(false);

  /** Error message for the create request, if any. */
  readonly createError = signal<string | null>(null);

  /** Form for a new custom category. */
  readonly form = this.fb.nonNullable.group({
    name: ['', [Validators.required, Validators.maxLength(64)]],
    type: ['expense' as CategoryType, [Validators.required]],
  });

  /** Id of the category currently being renamed inline, if any. */
  readonly editingId = signal<string | null>(null);

  /** The in-progress rename value. */
  readonly editingName = signal('');

  /** Whether a rename request is in flight (guards against blur+Enter double saves). */
  readonly savingRename = signal(false);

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

  /** Creates a custom category from the form, then refreshes the list. */
  submit(): void {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    const { name, type } = this.form.getRawValue();
    this.creating.set(true);
    this.createError.set(null);
    this.categoryService.create({ name: name.trim(), type }).then(
      () => {
        this.creating.set(false);
        this.form.reset({ name: '', type: 'expense' });
        // Refresh so the new category appears in the list.
        this.load();
      },
      (err: unknown) => {
        this.creating.set(false);
        this.createError.set(
          err instanceof ApiError && err.status === 401
            ? 'Your session has expired. Please log in again.'
            : err instanceof ApiError && err.status === 409
              ? err.message
              : 'Could not save the category. Please try again.',
        );
      },
    );
  }

  /** Switches a category row into inline-edit mode. */
  startRename(category: Category): void {
    this.editingId.set(category.id);
    this.editingName.set(category.name);
  }

  /** Cancels the inline rename without calling the API. */
  cancelRename(): void {
    this.editingId.set(null);
    this.editingName.set('');
  }

  /** Saves the inline rename via `PUT /categories/{id}` (on blur or Enter). */
  saveRename(category: Category): void {
    if (this.savingRename() || this.editingId() !== category.id) {
      return;
    }
    const name = this.editingName().trim();
    if (name === '' || name === category.name) {
      this.cancelRename();
      return;
    }
    this.savingRename.set(true);
    this.categoryService.rename(category.id, name).then(
      (updated) => {
        this.savingRename.set(false);
        this.categories.update((list) => list.map((c) => (c.id === updated.id ? updated : c)));
        this.cancelRename();
      },
      (err: unknown) => {
        this.savingRename.set(false);
        this.cancelRename();
        this.error.set(
          err instanceof ApiError && err.status === 401
            ? 'Your session has expired. Please log in again.'
            : 'Could not rename the category. Please try again.',
        );
      },
    );
  }
}
