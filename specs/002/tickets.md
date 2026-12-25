---
spec_id: "002"
---

# Tickets

## T1: Category domain model, repository, and seed

- scope: backend/src/domain/**, backend/src/adapters/postgres/**, backend/src/main.rs, backend/tests/**, backend/migrations/**
- blocked_by: []
- checks: [backend]
- done_when: Category entity (id, name, type: income|expense, is_predefined, created_at) exists with full CRUD repository. Migration creates the categories table and seeds 8 predefined expense categories (Food, Transport, Clothes, Housing, Leisure, Health, Education, Other) and 1 income category (Salary). All repository methods have unit tests. `cargo test` passes.

## T2: Link Transaction to Category via foreign key

- scope: backend/src/domain/**, backend/src/adapters/postgres/**, backend/src/application/**, backend/src/adapters/http/**, backend/src/main.rs, backend/tests/**, backend/migrations/**
- blocked_by: [T1]
- checks: [backend]
- done_when: transactions table has category_id FK referencing categories(id). The free-text category column is removed. Migration backfills existing transactions by matching category name to predefined categories (case-insensitive), NULL for unmatched. Transaction domain model uses category_id instead of category string. POST /transactions accepts category_id in the request body. All existing transaction tests updated and passing. `cargo test` passes.

## T3: Category management REST endpoints

- scope: backend/src/adapters/http/**, backend/src/application/**, backend/src/domain/**, backend/src/adapters/postgres/**, backend/src/main.rs, backend/tests/**
- zone: backend-api
- blocked_by: [T1, T2]
- checks: [backend]
- done_when: GET /categories returns all categories (predefined + custom) with 200. POST /categories creates a custom category with 201, rejects duplicate names with 409. PUT /categories/{id} renames a category with 200 (transactions referencing it automatically show the new name via FK). DELETE /categories/{id} returns 204 if unreferenced, 409 if transactions reference it. All endpoints require valid JWT (401 without). All endpoints have integration tests. `cargo test` passes.

## T4: Metrics REST endpoints with MonthlySummary

- scope: backend/src/domain/**, backend/src/adapters/postgres/**, backend/src/application/**, backend/src/adapters/http/**, backend/src/main.rs, backend/tests/**, backend/migrations/**
- zone: backend-feature
- requires_new_file: [backend/migrations/*.sql]
- blocked_by: [T2]
- checks: [backend]
- done_when: MonthlySummary table (user_id, month, category_id, total_cents, transaction_count) created by migration. Summary updated atomically on transaction create/delete. GET /metrics/spending-by-category?month=YYYY-MM returns per-category totals with 200. GET /metrics/savings-rate?month=YYYY-MM returns income, expenses, net (€ and %). GET /metrics/monthly-overview?month=YYYY-MM returns income, expenses, net, count. GET /metrics/category-trends?category_id={id}&months={n} returns monthly totals for the category. All endpoints require valid JWT (401 without). All endpoints scope data to the authenticated user. All endpoints have integration tests. `cargo test` passes.

## T5a: Frontend category management page (Category page scaffold: route, auth guard, JWT API client, category list)

- scope: frontend/src/app/categories/** (new route) and a shared frontend API client helper. Establish the /categories page shell, route guard redirecting to /login without a token, and a fetch wrapper that attaches the JWT bearer token to every request. Render the list of all categories returned by GET /categories.
- zone: frontend-feature
- requires_new_file: [frontend/src/app/categories/page.tsx, frontend/src/app/categories/page.test.tsx, frontend/src/lib/api.ts, frontend/src/lib/auth-guard.ts]
- blocked_by: [T3]
- checks: [backend, frontend]
- done_when: /categories route displays all categories (predefined + custom) in a list fetched from GET /categories. Page redirects to /login when no token is present. All API calls include the JWT bearer token via the shared client. Component has unit tests covering list rendering and the auth guard. `npm test` passes.

## T5b: Frontend category management page (Create custom category form and inline rename)

- scope: frontend/src/app/categories/** — add the create-category form and inline rename interaction to the page scaffolded in T5a. Create form collects name + type (income|expense) and POSTs to /categories. Inline rename lets the user click a category name to edit it and saves on blur or Enter via PUT /categories/{id}.
- zone: frontend-feature
- requires_new_file: [frontend/src/app/categories/category-form.tsx, frontend/src/app/categories/category-form.test.tsx, frontend/src/app/categories/inline-edit.tsx, frontend/src/app/categories/inline-edit.test.tsx]
- blocked_by: [T5a]
- checks: [backend, frontend]
- done_when: Users can create a custom category via a form (name + type); the list refreshes after creation. Users can rename any category inline (click to edit, save on blur/enter) and the change is sent via PUT /categories/{id} with the JWT bearer token. Unit tests cover the create form submission and inline rename save. `npm test` passes.

## T5c: Frontend category management page (Delete category button with referenced guard and final polish)

- scope: frontend/src/app/categories/** — add the per-row DELETE action to the page built in T5a/T5b. The button calls DELETE /categories/{id} with the JWT bearer token; when the category is referenced by transactions (server returns 409/conflict or list data includes a referenced flag), the button is disabled and shows a tooltip explaining why. Final pass over the whole page.
- zone: frontend-feature
- requires_new_file: [frontend/src/app/categories/category-list.tsx, frontend/src/app/categories/category-list.test.tsx, frontend/src/app/categories/page.integration.test.tsx]
- blocked_by: [T5b]
- checks: [backend, frontend]
- done_when: Each category row shows a DELETE button that calls DELETE /categories/{id} with the JWT token and refreshes the list on success. When the category is referenced by transactions, the button is disabled with an explanatory tooltip. Full-page integration test covers list + create + rename + delete flows. `npm test` passes.

## T6: Frontend metrics dashboard page

- scope: frontend/src/app/**
- zone: frontend-feature
- blocked_by: [T4]
- checks: [backend, frontend]
- done_when: /metrics route displays a month selector (defaults to current month). Spending-by-category shows a breakdown list with € amounts and percentages. Savings rate shows income, expenses, net € and savings %. Monthly overview shows summary cards. Category trends shows a per-category monthly comparison. All data fetched from the metrics API with JWT. Page is guard-protected. Component has unit tests. `npm test` passes.
