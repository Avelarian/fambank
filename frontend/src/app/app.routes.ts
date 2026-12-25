import { Routes } from '@angular/router';
import { authGuard } from './auth/auth.guard';
import { Categories } from './categories/categories';
import { Login } from './login/login';
import { Metrics } from './metrics/metrics';
import { Transactions } from './transactions/transactions';

export const routes: Routes = [
  { path: 'login', component: Login },
  {
    path: 'transactions',
    component: Transactions,
    canActivate: [authGuard],
  },
  {
    path: 'categories',
    component: Categories,
    canActivate: [authGuard],
  },
  {
    path: 'metrics',
    component: Metrics,
    canActivate: [authGuard],
  },
  { path: '', pathMatch: 'full', redirectTo: 'transactions' },
  { path: '**', redirectTo: 'transactions' },
];
