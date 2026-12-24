-- Spec 002, ticket T2: transactions reference a category via `category_id`
-- foreign key instead of the free-text `category` column.
--
-- Existing rows are backfilled by case-insensitive name matching against the
-- predefined categories; rows with no match stay NULL (uncategorized).
-- Deleting a category that transactions reference is blocked (RESTRICT).

ALTER TABLE transactions
    ADD COLUMN category_id UUID REFERENCES categories (id) ON DELETE RESTRICT;

UPDATE transactions AS t
SET category_id = c.id
FROM categories AS c
WHERE c.is_predefined
  AND lower(btrim(t.category)) = lower(c.name);

ALTER TABLE transactions
    DROP COLUMN category;

-- Supports metrics queries filtering by category.
CREATE INDEX transactions_category_id_idx ON transactions (category_id);
