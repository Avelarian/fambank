---
spec_id: "002"
---

# Tickets

## T1: Category domain model, repository, and seed

- scope: backend/src/domain/category*.rs, backend/src/adapters/postgres/category*.rs, backend/src/adapters/postgres/migrations/*_create_categories.sql, backend/src/main.rs
- blocked_by: []
- checks: [backend]
- done_when: Category entity (id, name, type: income|expense, is_predefined, created_at) exists with full CRUD repository. Migration creates the categories table and seeds 8 predefined expense categories (Food, Transport, Clothes, Housing, Leisure, Health, Education, Other) and 1 income category (Salary). All repository methods have unit tests. `cargo test` passes.

## T2: Link Transaction to Category via foreign key

- scope: backend/src/domain/transaction*.rs, backend/src/adapters/postgres/transaction*.rs, backend/src/adapters/postgres/migrations/*_link_transaction_category.sql, backend/src/application/transaction*.rs, backend/src/adapters/http/transactions*.rs, backend/tests/transactions*.rs
- blocked_by: [T1]
- checks: [backend]
- done_when: transactions table has category_id FK referencing categories(id). The free-text category column is removed. Migration backfills existing transactions by matching category name to predefined categories (case-insensitive), NULL for unmatched. Transaction domain model uses category_id instead of category string. POST /transactions accepts category_id in the request body. All existing transaction tests updated and passing. `cargo test` passes.

## T3: Category management REST endpoints

- scope: backend/src/adapters/http/categories*.rs, backend/src/adapters/http/mod.rs, backend/src/application/category*.rs, backend/src/main.rs, backend/tests/categories*.rs
- blocked_by: [T1]
- checks: [backend]
- done_when: GET /categories returns all categories (predefined + custom) with 200. POST /categories creates a custom category with 201, rejects duplicate names with 409. PUT /categories/{id} renames a category with 200 (transactions referencing it automatically show the new name via FK). DELETE /categories/{id} returns 204 if unreferenced, 409 if transactions reference it. All endpoints require valid JWT (401 without). All endpoints have integration tests. `cargo test` passes.

## T4: Metrics REST endpoints with MonthlySummary

- scope: backend/src/domain/monthly_summary*.rs, backend/src/adapters/postgres/monthly_summary*.rs, backend/src/adapters/postgres/migrations/*_create_monthly_summaries.sql, backend/src/application/metrics*.rs, backend/src/adapters/http/metrics*.rs, backend/src/adapters/http/mod.rs, backend/src/main.rs, backend/tests/metrics*.rs
- blocked_by: [T2]
- checks: [backend]
- done_when: MonthlySummary table (user_id, month, category_id, total_cents, transaction_count) created by migration. Summary updated atomically on transaction create/delete. GET /metrics/spending-by-category?month=YYYY-MM returns per-category totals with 200. GET /metrics/savings-rate?month=YYYY-MM returns income, expenses, net (€ and %). GET /metrics/monthly-overview?month=YYYY-MM returns income, expenses, net, count. GET /metrics/category-trends?category_id={id}&months={n} returns monthly totals for the category. All endpoints require valid JWT (401 without). All endpoints scope data to the authenticated user. All endpoints have integration tests. `cargo test` passes.

## T5: Frontend category management page

- scope: frontend/src/app/categories/**, frontend/src/app/app.routes.ts, frontend/src/app/app.config.ts
- blocked_by: [T3]
- checks: [backend, frontend]
- done_when: /categories route displays all categories in a list. Users can create a custom category via a form (name + type). Users can rename any category inline (click to edit, save on blur/enter). DELETE button shown but disabled with tooltip when category is referenced. All API calls include the JWT bearer token. Page is guard-protected (redirects to /login without token). Component has unit tests. `npm test` passes.

## T6: Frontend metrics dashboard page

- scope: frontend/src/app/metrics/**, frontend/src/app/app.routes.ts
- blocked_by: [T4]
- checks: [backend, frontend]
- done_when: /metrics route displays a month selector (defaults to current month). Spending-by-category shows a breakdown list with € amounts and percentages. Savings rate shows income, expenses, net € and savings %. Monthly overview shows summary cards. Category trends shows a per-category monthly comparison. All data fetched from the metrics API with JWT. Page is guard-protected. Component has unit tests. `npm test` passes.
