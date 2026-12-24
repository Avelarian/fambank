-- Spec 002, ticket T2: transactions reference a category via foreign key
-- instead of the free-text `category` column.
--
-- `category_id` is nullable: transactions whose legacy free-text category
-- does not match any predefined category stay uncategorized (NULL).
ALTER TABLE transactions
    ADD COLUMN category_id UUID REFERENCES categories (id) ON DELETE RESTRICT;

-- Backfill existing rows: map the legacy free-text category to the closest
-- predefined category by case-insensitive name match; unmatched rows keep
-- NULL. Only predefined categories are considered, never custom ones.
UPDATE transactions AS t
SET category_id = c.id
FROM categories AS c
WHERE c.is_predefined
  AND lower(trim(t.category)) = lower(c.name);

-- The free-text column is replaced by the foreign key.
ALTER TABLE transactions
    DROP COLUMN category;

-- Supports lookups / joins by category (e.g. metrics per category).
CREATE INDEX transactions_category_id_idx ON transactions (category_id);
