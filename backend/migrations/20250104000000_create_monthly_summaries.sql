-- Spec 002, ticket T4: pre-computed per-user, per-month, per-category
-- totals. The transaction repository updates this table atomically on every
-- transaction create/delete; the metrics endpoints read from this table
-- instead of running live GROUP BY queries over the transactions.
CREATE TABLE monthly_summaries (
    user_id           UUID   NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    month             TEXT   NOT NULL, -- 'YYYY-MM'
    category_id       UUID   REFERENCES categories (id) ON DELETE CASCADE,
    total_cents       BIGINT NOT NULL,
    transaction_count BIGINT NOT NULL CHECK (transaction_count > 0)
    -- category_id is NULL for uncategorized transactions.
);

-- One summary row per (user, month, category). NULL category_id rows must
-- upsert correctly too, so uniqueness lives in an expression index that
-- maps NULL to a fixed sentinel UUID.
CREATE UNIQUE INDEX monthly_summaries_user_month_category_uidx
    ON monthly_summaries (
        user_id,
        month,
        COALESCE(category_id, '00000000-0000-0000-0000-000000000000'::uuid)
    );

-- Lookups for the metrics endpoints.
CREATE INDEX monthly_summaries_user_month_idx ON monthly_summaries (user_id, month);
CREATE INDEX monthly_summaries_category_idx ON monthly_summaries (category_id);
