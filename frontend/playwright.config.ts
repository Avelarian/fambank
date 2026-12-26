import { defineConfig } from '@playwright/test';

/**
 * End-to-end smoke tests. Expects the backend on :8080 and the Angular dev
 * server on :4200 to be already running (CI starts both; locally use
 * `npm start` plus `cargo run` in ../backend).
 */
export default defineConfig({
  testDir: './e2e',
  testMatch: '**/*.e2e.ts',
  timeout: 30_000,
  retries: 0,
  workers: 1,
  use: {
    baseURL: 'http://localhost:4200',
    headless: true,
  },
  projects: [{ name: 'chromium', use: { browserName: 'chromium' } }],
});
