import { Component, OnInit, inject, signal } from '@angular/core';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { ApiError } from '../shared/api-client';
import { Category, CategoryService, CategoryType, CreateCategoryRequest } from './category.service';

/** Shape of the reactive "add a category" form. */
interface CreateCategoryForm {
  name: FormControl<string>;
  type: FormControl<CategoryType>;
}

/** Maximum length of a category name (mirrors the backend validation). */
const MAX_CATEGORY_NAME_LENGTH = 64;

/**
 * Categories page: lists all categories (predefined + custom) returned by
 * `GET /categories`, and lets the user create custom categories
 * (`POST /categories`) and rename categories inline (`PUT /categories/{id}`).
 * The route is guarded by `authGuard`, which redirects to `/login` when no
 * JWT is stored.
 */
@Component({
  selector: 'app-categories',
  imports: [ReactiveFormsModule],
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

  /** Reactive form for creating a custom category (name + type). */
  readonly createForm = new FormGroup<CreateCategoryForm>({
    name: new FormControl('', {
      nonNullable: true,
      validators: [Validators.required, Validators.maxLength(MAX_CATEGORY_NAME_LENGTH)],
    }),
    type: new FormControl<CategoryType>('expense', {
      nonNullable: true,
      validators: [Validators.required],
    }),
  });

  /** Whether the create request is in flight. */
  readonly creating = signal(false);

  /** Error message for the create request, if any. */
  readonly createError = signal<string | null>(null);

  /** Id of the category currently being renamed inline, or `null`. */
  readonly editingId = signal<string | null>(null);

  /** Current value of the inline rename input. */
  readonly editingName = signal('');

  /** Whether the rename request is in flight. */
  readonly savingRename = signal(false);

  /** Error message for the rename request, if any. */
  readonly renameError = signal<string | null>(null);

  /** Id of the category currently being deleted, or `null`. */
  readonly deletingId = signal<string | null>(null);

  /** Error message for the delete request, if any. */
  readonly deleteError = signal<string | null>(null);

  /**
   * Ids of categories the server reported as referenced by transactions
   * (DELETE answered 409). Their delete button stays disabled.
   */
  readonly referencedIds = signal<ReadonlySet<string>>(new Set());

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
        // Drop referenced markers for categories that no longer exist.
        this.referencedIds.update((ids) => {
          const kept = new Set<string>();
          for (const category of categories) {
            if (ids.has(category.id)) {
              kept.add(category.id);
            }
          }
          return kept;
        });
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

  /** Submits the create form: `POST /categories` with `{name, type}`, then refreshes the list. */
  submit(): void {
    const name = this.createForm.controls.name.value.trim();
    const type = this.createForm.controls.type.value;
    if (this.createForm.invalid || name === '') {
      this.createForm.markAllAsTouched();
      return;
    }
    const request: CreateCategoryRequest = { name, type };
    this.creating.set(true);
    this.createError.set(null);
    this.categoryService.create(request).then(
      () => {
        this.creating.set(false);
        this.createForm.reset({ name: '', type: 'expense' });
        this.load();
      },
      (err: unknown) => {
        this.creating.set(false);
        this.createError.set(
          err instanceof ApiError
            ? err.message
            : 'Could not create the category. Please try again.',
        );
      },
    );
  }

  /** Starts inline renaming of the given category. */
  startRename(category: Category): void {
    this.renameError.set(null);
    this.editingId.set(category.id);
    this.editingName.set(category.name);
  }

  /** Cancels inline renaming without sending a request. */
  cancelRename(): void {
    this.editingId.set(null);
    this.editingName.set('');
  }

  /** Keeps {@link editingName} in sync with the rename input. */
  onRenameInput(event: Event): void {
    this.editingName.set((event.target as HTMLInputElement).value);
  }

  /**
   * Saves the inline rename via `PUT /categories/{id}`. Triggered on blur or
   * Enter; guarded against double saves (blur after Enter) and against
   * empty/unchanged names, which just close the editor.
   */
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
    this.renameError.set(null);
    this.categoryService.rename(category.id, name).then(
      (updated) => {
        this.savingRename.set(false);
        this.editingId.set(null);
        this.editingName.set('');
        this.categories.update((list) => list.map((c) => (c.id === updated.id ? updated : c)));
      },
      (err: unknown) => {
        this.savingRename.set(false);
        this.editingId.set(null);
        this.editingName.set('');
        this.renameError.set(
          err instanceof ApiError
            ? err.message
            : 'Could not rename the category. Please try again.',
        );
      },
    );
  }

  /** Whether the category is referenced by transactions and therefore cannot be deleted. */
  isReferenced(category: Category): boolean {
    return this.referencedIds().has(category.id);
  }

  /**
   * Deletes a category via `DELETE /categories/{id}` and refreshes the list on
   * success. When the server answers 409 (the category is referenced by
   * transactions), the category is remembered as referenced so its delete
   * button renders disabled with an explanatory tooltip.
   */
  deleteCategory(category: Category): void {
    if (this.deletingId() !== null || this.isReferenced(category)) {
      return;
    }
    this.deletingId.set(category.id);
    this.deleteError.set(null);
    this.categoryService.remove(category.id).then(
      () => {
        this.deletingId.set(null);
        this.load();
      },
      (err: unknown) => {
        this.deletingId.set(null);
        if (err instanceof ApiError && err.status === 409) {
          this.referencedIds.update((ids) => {
            const next = new Set(ids);
            next.add(category.id);
            return next;
          });
          this.deleteError.set(err.message);
        } else {
          this.deleteError.set(
            err instanceof ApiError
              ? err.message
              : 'Could not delete the category. Please try again.',
          );
        }
      },
    );
  }
}
