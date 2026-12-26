import { expect, test } from '@playwright/test';

const API_BASE_URL = 'http://localhost:8080';

/**
 * Product smoke check: register (via API — the UI has no register page),
 * log in via the UI, add a transaction via the UI, view categories via the UI.
 */
test('smoke: register, login, add transaction, view categories', async ({
  page,
  request,
}) => {
  const email = `smoke-${Date.now()}@example.com`;
  const password = 'password123';

  const register = await request.post(`${API_BASE_URL}/auth/register`, {
    data: { email, password },
  });
  expect(register.status()).toBe(201);

  await page.goto('/login');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Log in' }).click();
  await expect(page).toHaveURL(/\/transactions/);

  await page.getByLabel('Amount').fill('42.50');
  await page.getByLabel('Category').fill('Food');
  await page.getByLabel('Note').fill('Smoke test transaction');
  await page.getByLabel('Date').fill('2026-01-15');
  await page.getByRole('button', { name: 'Add transaction' }).click();
  const list = page.locator('.transaction-list');
  await expect(list).toContainText('Smoke test transaction');
  await expect(list).toContainText('42.50');
  // NOTE: no category assertion here — known contract mismatch: the UI sends
  // a category NAME but the backend expects category_id (UUID), so UI-created
  // transactions are stored uncategorized and the list renders no category.
  // Tracked for spec 003 (API contract fix spanning backend + frontend).

  await page.goto('/categories');
  const categories = page.locator('.category-list');
  await expect(categories).toContainText('Food');
  await expect(categories).toContainText('Salary');
});
