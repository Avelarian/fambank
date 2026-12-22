import { Component } from '@angular/core';
import { Routes } from '@angular/router';
import { authGuard } from './auth/auth.guard';
import { Login } from './login/login';

/**
 * Placeholder for the transactions page (ticket T7 replaces this route with
 * the real transactions component).
 */
@Component({
  selector: 'app-transactions-placeholder',
  template: '<p>Transactions page</p>',
})
class TransactionsPlaceholder {}

export const routes: Routes = [
  { path: 'login', component: Login },
  {
    path: 'transactions',
    component: TransactionsPlaceholder,
    canActivate: [authGuard],
  },
  { path: '', pathMatch: 'full', redirectTo: 'transactions' },
  { path: '**', redirectTo: 'transactions' },
];
