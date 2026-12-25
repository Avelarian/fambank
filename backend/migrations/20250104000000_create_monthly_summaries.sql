-- Spec 002, ticket T4: pre-computed per-user, per-month, per-category
-- spending summaries. Metrics endpoints read from this table instead of
-- running live GROUP BY queries over `transactions`.
--
-- The table is maintained atomically together with the transaction itself
-- (same database transaction on create/delete). `category_id` is NULL for
-- uncategorized transactions; those rows still feed the income/expense
-- totals but never appear in the per-category breakdown.
CREATE TABLE monthly_summaries (
    user_id           UUID   NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    month             TEXT   NOT NULL CHECK (month ~ '^[0-9]{4}-(0[1-9]|1[0-2])$'), -- YYYY-MM
    category_id       UUID   REFERENCES categories (id) ON DELETE CASCADE, -- NULL = uncategorized
    total_cents       BIGINT NOT NULL,        -- signed: positive = income, negative = expense
    transaction_count BIGINT NOT NULL CHECK (transaction_count >= 0)
);

-- One row per (user, month, category). The COALESCE expression index makes
-- NULL category_ids (uncategorized) conflict too, on every Postgres version
-- (plain unique indexes treat NULLs as distinct).
CREATE UNIQUE INDEX monthly_summaries_user_month_category_uidx
    ON monthly_summaries (user_id, month, COALESCE(category_id, '00000000-0000-0000-0000-000000000000'::uuid));

-- Supports the month-scoped metrics lookups.
CREATE INDEX monthly_summaries_user_month_idx ON monthly_summaries (user_id, month);
-- Supports the per-category trends lookups.
CREATE INDEX monthly_summaries_user_category_idx ON monthly_summaries (user_id, category_id);
