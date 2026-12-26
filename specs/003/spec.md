---
spec_id: "003"
title: "Transaction category contract fix and chrono migration"
status: "draft"
---

# Spec 003 — Transaction Category Contract Fix and chrono Migration

## Context

Spec 002 introduced categories and linked transactions to them via a
`category_id` foreign key (backend ticket T2). That ticket changed the
backend contract — transactions now speak `category_id` (UUID) — but no
ticket updated the frontend, which still sends and renders a free-text
category *name*.

The Playwright e2e smoke test (added after spec 002) caught the result:
transactions created from the UI are silently stored **uncategorized**
(serde ignores the unknown `category` field, so `category_id` arrives as
NULL), and the transaction list renders no category because the backend
never returns a name.

Spec 003 fixes this contract end-to-end, adds a small non-destructive
migration on an existing table, and migrates off chrono (RUSTSEC-2026-0543,
unmaintained) to the `time` crate.

This spec deliberately exercises what the feature-coder chain has never
done: **changing existing code and existing tests** (not just adding new
files).

## Functional requirements

1. **Backend returns the category name.** Transaction DTOs (list and create
   responses) include the category *name* (null when uncategorized), resolved
   from `category_id`. `category_id` remains in the DTO and in the create
   request. Existing transaction tests are updated — not deleted or skipped —
   to assert the name.

2. **Frontend uses the contract.** The transaction form's free-text category
   input becomes a dropdown populated from `GET /categories`; create sends
   `category_id`; the list displays the category name from the DTO. The e2e
   smoke test's category assertion (currently disabled with a NOTE comment)
   is restored.

3. **Non-destructive migration on an existing table.** A new migration adds
   an index on `transactions(user_id, date)` to back the metrics date-range
   queries. No data is modified or deleted.

4. **chrono → time.** Replace the unmaintained `chrono` crate (RUSTSEC-2026-0543)
   with `time` across domain, application, and adapter code. sqlx switches
   from its `chrono` feature to its `time` feature (sqlx 0.8.6 has first-class
   `time` integration; it has none for jiff, which is why `time` was chosen).
   This ticket touches `Cargo.toml`/`Cargo.lock`, so the dependency human
   trigger fires and blocks auto-merge — **expected**; a human reviews it.

## Out of scope (explicitly deferred)

- Editing or deleting transactions from the UI (candidate for spec 004).
- Automatic categorization rules or ML.
- Any new page or large UI work.
- New technologies beyond the `time` crate swap.
- PDF import, budgets, multi-currency (still deferred from spec 002).

## Suggested ticket breakdown

1. Backend: category name in transaction DTOs (existing tests updated)
2. Frontend: category dropdown, `category_id` on create, name in list, e2e assertion restored
3. Migration: index on transactions(user_id, date)
4. chrono → time migration (human trigger expected)
