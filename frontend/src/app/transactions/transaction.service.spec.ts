import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { API_BASE_URL } from '../auth/api';
import { CreateTransactionRequest, Transaction, TransactionService } from './transaction.service';

const older: Transaction = {
  id: 't1',
  user_id: 'u1',
  amount: '2500.00',
  amount_cents: 250000,
  category: 'salary',
  note: '',
  date: '2026-03-01',
  type: 'income',
};

const newest: Transaction = {
  id: 't2',
  user_id: 'u1',
  amount: '-12.34',
  amount_cents: -1234,
  category: 'groceries',
  note: 'weekly shop',
  date: '2026-03-02',
  type: 'expense',
};

describe('TransactionService', () => {
  let service: TransactionService;
  let http: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting()],
    });
    service = TestBed.inject(TransactionService);
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    http.verify();
  });

  it('lists the caller transactions with GET /transactions', () => {
    let result: Transaction[] | undefined;
    service.list().subscribe((transactions) => (result = transactions));

    const req = http.expectOne(`${API_BASE_URL}/transactions`);
    expect(req.request.method).toBe('GET');
    req.flush([newest, older]);

    expect(result).toEqual([newest, older]);
  });

  it('creates a transaction with POST /transactions and returns it', () => {
    const request: CreateTransactionRequest = {
      amount: 12.5,
      category: 'groceries',
      note: 'weekly shop',
      date: '2026-03-02',
      type: 'expense',
    };
    let created: Transaction | undefined;
    service.create(request).subscribe((transaction) => (created = transaction));

    const req = http.expectOne(`${API_BASE_URL}/transactions`);
    expect(req.request.method).toBe('POST');
    expect(req.request.body).toEqual(request);
    req.flush(newest);

    expect(created).toEqual(newest);
  });

  it('propagates errors from the backend', () => {
    let status: number | undefined;
    service.list().subscribe({ error: (err: { status?: number }) => (status = err.status) });

    http
      .expectOne(`${API_BASE_URL}/transactions`)
      .flush({ error: 'missing bearer token' }, { status: 401, statusText: 'Unauthorized' });

    expect(status).toBe(401);
  });
});
