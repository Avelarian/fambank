---
spec_id: "003"
---

# Tickets

## T1: Backend returns the category name in transaction DTOs

- scope: backend/src/**, backend/tests/**
- zone: backend-feature
- blocked_by: []
- checks: [backend]
- done_when: Transaction DTOs (GET /transactions list items and POST /transactions response) include the category NAME (e.g. "Food"), null when the transaction is uncategorized, resolved from category_id. category_id remains in the DTO and in the create request body. Existing transaction tests are UPDATED (not deleted, not skipped) to assert the category name for categorized transactions and null for uncategorized ones. `cargo test` passes.

## T2: Frontend transaction form uses the category contract

- scope: frontend/src/app/transactions/**, frontend/e2e/**
- zone: frontend-feature
- blocked_by: [T1]
- checks: [frontend, e2e]
- done_when: The transaction form's free-text category input is replaced by a dropdown populated from GET /categories (label shows the name, value is the id). Creating a transaction sends category_id. The transaction list displays the category name from the DTO (T1). The e2e smoke test is updated for the dropdown (`selectOption` by label instead of `fill`) and its category assertion is restored (the NOTE comment about the contract mismatch is removed and `await expect(list).toContainText('Food')` is re-added). Existing frontend unit tests are updated, not deleted. `npm test` passes and the e2e CI job is green.

## T3: Index on transactions(user_id, date)

- scope: backend/migrations/**
- zone: backend-feature
- requires_new_file: [backend/migrations/*.sql]
- blocked_by: []
- checks: [backend]
- done_when: A new migration file (timestamp later than 20250104000000) adds an index on transactions(user_id, date), e.g. `CREATE INDEX idx_transactions_user_date ON transactions(user_id, date);`. The migration is non-destructive: no existing data is modified or deleted. Migrations apply cleanly on a fresh Postgres (`cargo test` with DATABASE_URL passes). No Rust code changes are required for this ticket.

## T4: Migrate chrono to time (RUSTSEC-2026-0543)

- scope: backend/src/**, backend/tests/**, backend/Cargo.toml, Cargo.lock
- zone: backend-feature
- blocked_by: [T1, T2, T3]
- checks: [backend]
- done_when: The chrono crate is removed from Cargo.toml and all backend code; `time` is used instead (chrono::NaiveDate becomes time::Date, Datelike helpers become time equivalents, DateTime::from_timestamp usage in metrics is replaced). The sqlx feature flag switches from "chrono" to "time" (sqlx 0.8.6 has first-class time integration). `cargo test` passes and `cargo deny check advisories` no longer reports RUSTSEC-2026-0543. NOTE: this ticket touches Cargo.toml/Cargo.lock, so the dependency human trigger fires and blocks auto-merge — this is EXPECTED and requires human review of the dependency change.
