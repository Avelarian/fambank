---
spec_id: "002"
title: "Spending analytics: categories and metrics dashboard"
status: "draft"
---

# Spec 002 — Spending Analytics: Categories and Metrics Dashboard

## Context

fambank currently tracks transactions (spec 001: auth + create/list transactions).
The macro vision is: import card PDF statements → automatically categorize spending
(food, transport, clothes, etc.) → track savings over time.

Spec 002 builds the foundation: a reliable category system and a metrics dashboard.
PDF import is explicitly out of scope — that comes in a later spec.

## Functional requirements

1. **Categories.** A `Category` entity with predefined categories (seeded at migration)
   and support for user-defined custom categories. Categories have a name and a type
   (income|expense). Renaming a category automatically applies to all transactions
   referencing it (foreign key, not string matching). Deleting a category that is
   referenced by transactions is blocked.

2. **Transaction categorization.** Transactions reference a category via `category_id`
   foreign key. The existing free-text `category` column is replaced. Existing
   transactions are backfilled: mapped to the closest predefined category by name
   matching, or left uncategorized (NULL) if no match.

3. **Category management API.**
   - `GET /categories` — list all categories (predefined + custom)
   - `POST /categories` — create a custom category
   - `PUT /categories/{id}` — rename a category (transactions auto-update via FK)
   - `DELETE /categories/{id}` — delete (blocked if referenced by transactions)

4. **Metrics API.** All endpoints accept an optional `month` query parameter
   (format: `YYYY-MM`, defaults to current month).
   - `GET /metrics/spending-by-category` — total € spent per category for the month
   - `GET /metrics/savings-rate` — income total, expense total, net savings (€ and %)
   - `GET /metrics/monthly-overview` — income, expenses, net, transaction count
   - `GET /metrics/category-trends?category_id={id}&months={n}` — monthly totals
     for a specific category over the last n months (default 3)

5. **Pre-computed summaries.** A `MonthlySummary` table stores per-user, per-month,
   per-category totals. Updated atomically on each transaction create/delete.
   Metrics endpoints read from this table (not live GROUP BY queries).

6. **Frontend — Category management page.** List all categories, create custom
   categories, rename categories inline. Accessible from the main navigation.

7. **Frontend — Metrics dashboard.** Month selector, spending-by-category breakdown,
   savings rate display, monthly overview cards, category trends view.

## Out of scope (explicitly deferred)

- PDF statement import and parsing.
- Automatic transaction categorization (ML/rules-based).
- Budget limits and alerts per category.
- Multi-currency support.
- Export/report generation.

## Suggested ticket breakdown

1. Category domain model, repository, migration, and predefined category seed
2. Link Transaction to Category via foreign key with backfill migration
3. Category management REST endpoints (GET/POST/PUT/DELETE /categories)
4. Metrics REST endpoints with MonthlySummary pre-computed table
5. Frontend category management page (list, create, rename)
6. Frontend metrics dashboard page (month selector, all four metric views)
