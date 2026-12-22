import { Component, OnInit, inject, signal } from '@angular/core';
import {
  AbstractControl,
  FormBuilder,
  ReactiveFormsModule,
  ValidationErrors,
  Validators,
} from '@angular/forms';
import {
  CreateTransactionRequest,
  Transaction,
  TransactionService,
  TransactionType,
} from './transaction.service';

/** Validator: the amount must be a number greater than zero. */
function positiveAmount(control: AbstractControl): ValidationErrors | null {
  const value = control.value;
  return typeof value === 'number' && value > 0 ? null : { notPositive: true };
}

/** Today's date as `YYYY-MM-DD` (UTC), used as the default form date. */
function todayIso(): string {
  return new Date().toISOString().slice(0, 10);
}

interface HttpError {
  status?: number;
  error?: { error?: unknown };
}

/**
 * Transactions page: lists the authenticated user's transactions (newest
 * first, as returned by `GET /transactions`) and provides a form to create a
 * new transaction via `POST /transactions`.
 */
@Component({
  selector: 'app-transactions',
  imports: [ReactiveFormsModule],
  templateUrl: './transactions.html',
  styleUrl: './transactions.css',
})
export class Transactions implements OnInit {
  private readonly fb = inject(FormBuilder);
  private readonly transactionService = inject(TransactionService);

  /** The user's transactions, newest first. */
  readonly transactions = signal<Transaction[]>([]);

  /** Whether the initial/refresh list request is in flight. */
  readonly loading = signal(true);

  /** Error message for the list request, if any. */
  readonly error = signal<string | null>(null);

  /** Whether a create request is in flight. */
  readonly creating = signal(false);

  /** Error message for the create request, if any. */
  readonly createError = signal<string | null>(null);

  /** Form for a new transaction. */
  readonly form = this.fb.nonNullable.group({
    amount: [0, [Validators.required, positiveAmount]],
    category: ['', [Validators.required, Validators.maxLength(64)]],
    note: ['', [Validators.maxLength(500)]],
    date: [todayIso(), [Validators.required]],
    type: ['expense' as TransactionType, [Validators.required]],
  });

  ngOnInit(): void {
    this.load();
  }

  /** (Re)loads the transaction list. */
  load(): void {
    this.loading.set(true);
    this.error.set(null);
    this.transactionService.list().subscribe({
      next: (transactions) => {
        this.transactions.set(transactions);
        this.loading.set(false);
      },
      error: (err: HttpError) => {
        this.loading.set(false);
        this.error.set(
          err?.status === 401
            ? 'Your session has expired. Please log in again.'
            : 'Could not load transactions. Please try again.',
        );
      },
    });
  }

  /** Creates a transaction from the form and prepends it to the list. */
  submit(): void {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    const { amount, category, note, date, type } = this.form.getRawValue();
    const request: CreateTransactionRequest = { amount, category, note, date, type };
    this.creating.set(true);
    this.createError.set(null);
    this.transactionService.create(request).subscribe({
      next: (transaction) => {
        this.creating.set(false);
        // The list is newest first, so the fresh transaction goes on top.
        this.transactions.update((list) => [transaction, ...list]);
        this.form.reset({ amount: 0, category: '', note: '', date, type });
      },
      error: (err: HttpError) => {
        this.creating.set(false);
        const serverMessage = typeof err?.error?.error === 'string' ? err.error.error : null;
        this.createError.set(
          err?.status === 400
            ? (serverMessage ?? 'The transaction is invalid.')
            : err?.status === 401
              ? 'Your session has expired. Please log in again.'
              : 'Could not save the transaction. Please try again.',
        );
      },
    });
  }
}
