import { HttpClient, provideHttpClient, withInterceptors } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { AuthService } from './auth.service';
import { authInterceptor } from './auth.interceptor';
import { API_BASE_URL } from './api';

describe('authInterceptor', () => {
  let http: HttpTestingController;
  let client: HttpClient;
  let auth: AuthService;

  beforeEach(() => {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(withInterceptors([authInterceptor])),
        provideHttpClientTesting(),
      ],
    });
    http = TestBed.inject(HttpTestingController);
    client = TestBed.inject(HttpClient);
    auth = TestBed.inject(AuthService);
  });

  afterEach(() => {
    http.verify();
    localStorage.clear();
  });

  it('attaches the stored JWT as a bearer token', () => {
    auth.login('a@b.co', 'password123').subscribe();
    http.expectOne(`${API_BASE_URL}/auth/login`).flush({
      token: 'the-jwt',
      token_type: 'Bearer',
      expires_at: 1,
      user: { id: 'u', email: 'a@b.co' },
    });

    let done = false;
    client.get(`${API_BASE_URL}/transactions`).subscribe(() => (done = true));

    const req = http.expectOne(`${API_BASE_URL}/transactions`);
    expect(req.request.headers.get('Authorization')).toBe('Bearer the-jwt');
    req.flush([]);
    expect(done).toBe(true);
  });

  it('sends no Authorization header when logged out', () => {
    let done = false;
    client.get(`${API_BASE_URL}/transactions`).subscribe(() => (done = true));

    const req = http.expectOne(`${API_BASE_URL}/transactions`);
    expect(req.request.headers.has('Authorization')).toBe(false);
    req.flush([]);
    expect(done).toBe(true);
  });
});
