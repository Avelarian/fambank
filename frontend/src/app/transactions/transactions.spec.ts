import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { API_BASE_URL } from '../auth/api';
import { Transaction } from './transaction.service';
import { Transactions } from './transactions';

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

const created: Transaction = {
  id: 't3',
  user_id: 'u1',
  amount: '100.00',
  amount_cents: 10000,
  category: 'bonus',
  note: 'march bonus',
  date: '2026-03-05',
  type: 'income',
};

describe('Transactions', () => {
  let fixture: ComponentFixture<Transactions>;
  let component: Transactions;
  let http: HttpTestingController;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [Transactions],
      providers: [provideHttpClient(), provideHttpClientTesting()],
    }).compileComponents();
    fixture = TestBed.createComponent(Transactions);
    component = fixture.componentInstance;
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    http.verify();
  });

  /** Triggers change detection (runs ngOnInit -> GET) and flushes the list request. */
  function initWith(transactions: Transaction[]): void {
    fixture.detectChanges();
    const req = http.expectOne(`${API_BASE_URL}/transactions`);
    expect(req.request.method).toBe('GET');
    req.flush(transactions);
    fixture.detectChanges();
  }

  function listItems(): NodeListOf<HTMLElement> {
    return fixture.nativeElement.querySelectorAll('li.transaction');
  }

  function submitForm(): void {
    const form = fixture.nativeElement.querySelector('form');
    form.dispatchEvent(new Event('ngSubmit'));
    fixture.detectChanges();
  }

  it('loads and lists the transactions newest first on init', () => {
    initWith([newest, older]);

    const items = listItems();
    expect(items.length).toBe(2);
    expect(items[0].textContent).toContain('2026-03-02');
    expect(items[0].textContent).toContain('groceries');
    expect(items[0].textContent).toContain('-12.34');
    expect(items[1].textContent).toContain('2026-03-01');
    expect(items[1].textContent).toContain('salary');
    expect(items[1].textContent).toContain('2500.00');
    expect(component.error()).toBeNull();
    expect(component.loading()).toBe(false);
  });

  it('shows an empty state when the user has no transactions', () => {
    initWith([]);

    expect(listItems().length).toBe(0);
    expect(fixture.nativeElement.textContent).toContain('No transactions yet');
  });

  it('shows an error when listing the transactions fails', () => {
    fixture.detectChanges();
    http
      .expectOne(`${API_BASE_URL}/transactions`)
      .flush({ error: 'missing bearer token' }, { status: 401, statusText: 'Unauthorized' });
    fixture.detectChanges();

    expect(component.loading()).toBe(false);
    expect(component.error()).toBeTruthy();
    const alert: HTMLElement | null = fixture.nativeElement.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain(component.error()!);
  });

  it('creates a transaction from the form and shows it first in the list', () => {
    initWith([newest, older]);

    component.form.setValue({
      amount: 100,
      category: 'bonus',
      note: 'march bonus',
      date: '2026-03-05',
      type: 'income',
    });
    submitForm();

    const req = http.expectOne(`${API_BASE_URL}/transactions`);
    expect(req.request.method).toBe('POST');
    expect(req.request.body).toEqual({
      amount: 100,
      category: 'bonus',
      note: 'march bonus',
      date: '2026-03-05',
      type: 'income',
    });
    req.flush(created, { status: 201, statusText: 'Created' });
    fixture.detectChanges();

    const items = listItems();
    expect(items.length).toBe(3);
    expect(items[0].textContent).toContain('2026-03-05');
    expect(items[0].textContent).toContain('bonus');
    expect(items[0].textContent).toContain('100.00');
    expect(component.createError()).toBeNull();
    // The form is reset for the next entry.
    expect(component.form.controls.category.value).toBe('');
    expect(component.form.controls.amount.value).toBe(0);
  });

  it('does not call the API when the form is invalid', () => {
    initWith([older]);

    // amount defaults to 0, which the backend rejects: form must stay invalid.
    expect(component.form.invalid).toBe(true);
    submitForm();

    http.expectNone((req) => req.method === 'POST');
    expect(component.createError()).toBeNull();
  });

  it('rejects a negative amount without calling the API', () => {
    initWith([older]);

    component.form.setValue({
      amount: -5,
      category: 'groceries',
      note: '',
      date: '2026-03-03',
      type: 'expense',
    });
    expect(component.form.invalid).toBe(true);
    submitForm();

    http.expectNone((req) => req.method === 'POST');
  });

  it('shows an error and keeps the list when creation fails', () => {
    initWith([older]);

    component.form.setValue({
      amount: 10,
      category: 'groceries',
      note: '',
      date: '2026-03-03',
      type: 'expense',
    });
    submitForm();

    http
      .expectOne(`${API_BASE_URL}/transactions`)
      .flush(
        { error: 'transaction amount must be non-zero' },
        { status: 400, statusText: 'Bad Request' },
      );
    fixture.detectChanges();

    expect(component.createError()).toBeTruthy();
    expect(listItems().length).toBe(1);
    const alert: HTMLElement | null = fixture.nativeElement.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain(component.createError()!);
  });
});
