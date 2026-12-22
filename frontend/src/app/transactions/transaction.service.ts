import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';
import { API_BASE_URL } from '../auth/api';

/** Whether a transaction is income or an expense (wire representation). */
export type TransactionType = 'income' | 'expense';

/** A transaction as returned by `GET/POST /transactions` (see backend `TransactionDto`). */
export interface Transaction {
  id: string;
  user_id: string;
  /** Signed amount in decimal units, e.g. `"-12.34"` (positive = income). */
  amount: string;
  /** Signed amount in integer cents, e.g. `-1234`. */
  amount_cents: number;
  category: string;
  note: string;
  /** ISO date, `YYYY-MM-DD`. */
  date: string;
  type: TransactionType;
}

/** Body of `POST /transactions`. */
export interface CreateTransactionRequest {
  /** Positive amount in major units; the sign is derived from `type`. */
  amount: number;
  category: string;
  note: string;
  /** ISO date, `YYYY-MM-DD`. */
  date: string;
  type: TransactionType;
}

/**
 * API client for the transactions endpoints. The JWT is attached by
 * `authInterceptor`.
 */
@Injectable({ providedIn: 'root' })
export class TransactionService {
  private readonly http = inject(HttpClient);

  /** Lists the authenticated user's transactions, newest first. */
  list(): Observable<Transaction[]> {
    return this.http.get<Transaction[]>(`${API_BASE_URL}/transactions`);
  }

  /** Creates a transaction for the authenticated user. */
  create(request: CreateTransactionRequest): Observable<Transaction> {
    return this.http.post<Transaction>(`${API_BASE_URL}/transactions`, request);
  }
}
