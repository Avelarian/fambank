import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { Component } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter, Router } from '@angular/router';
import { AuthService } from '../auth/auth.service';
import { API_BASE_URL } from '../auth/api';
import { Login } from './login';

@Component({ template: '<p>transactions stub</p>' })
class TransactionsStub {}

describe('Login', () => {
  let fixture: ComponentFixture<Login>;
  let component: Login;
  let http: HttpTestingController;
  let router: Router;
  let auth: AuthService;

  beforeEach(async () => {
    localStorage.clear();
    await TestBed.configureTestingModule({
      imports: [Login],
      providers: [
        provideRouter([
          { path: 'login', component: Login },
          { path: 'transactions', component: TransactionsStub },
        ]),
        provideHttpClient(),
        provideHttpClientTesting(),
      ],
    }).compileComponents();
    fixture = TestBed.createComponent(Login);
    component = fixture.componentInstance;
    http = TestBed.inject(HttpTestingController);
    router = TestBed.inject(Router);
    auth = TestBed.inject(AuthService);
    fixture.detectChanges();
  });

  afterEach(() => {
    http.verify();
    localStorage.clear();
  });

  function fillForm(email: string, password: string) {
    component.form.setValue({ email, password });
  }

  function submit() {
    const form = fixture.nativeElement.querySelector('form');
    form.dispatchEvent(new Event('ngSubmit'));
    fixture.detectChanges();
  }

  it('renders the login form with email and password fields', () => {
    const el: HTMLElement = fixture.nativeElement;
    expect(el.querySelector('input[type="email"]')).toBeTruthy();
    expect(el.querySelector('input[type="password"]')).toBeTruthy();
    expect(el.querySelector('button[type="submit"]')).toBeTruthy();
  });

  it('does not call the API when the form is invalid', () => {
    submit();
    http.expectNone(`${API_BASE_URL}/auth/login`);
    expect(component.error()).toBeNull();
  });

  it('logs in with valid credentials, stores the JWT and redirects to /transactions', async () => {
    const navigateSpy = vi.spyOn(router, 'navigate');
    fillForm('mom@example.com', 'password123');
    submit();

    const req = http.expectOne(`${API_BASE_URL}/auth/login`);
    expect(req.request.method).toBe('POST');
    expect(req.request.body).toEqual({ email: 'mom@example.com', password: 'password123' });
    req.flush({
      token: 'jwt-abc',
      token_type: 'Bearer',
      expires_at: 1_900_000_000,
      user: { id: 'u1', email: 'mom@example.com' },
    });
    await fixture.whenStable();
    fixture.detectChanges();

    expect(auth.token()).toBe('jwt-abc');
    expect(auth.isAuthenticated()).toBe(true);
    expect(localStorage.getItem('fambank.jwt')).toBe('jwt-abc');
    expect(navigateSpy).toHaveBeenCalledWith(['/transactions']);
    expect(component.error()).toBeNull();
  });

  it('shows an authentication failure and does not navigate on invalid credentials', async () => {
    const navigateSpy = vi.spyOn(router, 'navigate');
    fillForm('mom@example.com', 'wrong-password');
    submit();

    const req = http.expectOne(`${API_BASE_URL}/auth/login`);
    req.flush({ error: 'invalid credentials' }, { status: 401, statusText: 'Unauthorized' });
    await fixture.whenStable();
    fixture.detectChanges();

    expect(navigateSpy).not.toHaveBeenCalled();
    expect(auth.token()).toBeNull();
    expect(component.error()).toBeTruthy();
    const el: HTMLElement = fixture.nativeElement;
    expect(el.textContent).toContain(component.error()!);
  });

  it('shows a generic failure when the server errors', async () => {
    fillForm('mom@example.com', 'password123');
    submit();

    const req = http.expectOne(`${API_BASE_URL}/auth/login`);
    req.flush({ error: 'boom' }, { status: 500, statusText: 'Server Error' });
    await fixture.whenStable();
    fixture.detectChanges();

    expect(component.error()).toBeTruthy();
    expect(auth.isAuthenticated()).toBe(false);
  });
});
