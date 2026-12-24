-- Categories: predefined (seeded below) plus user-defined custom categories.
-- Transactions will reference a category via `category_id` (spec 002, T2).
CREATE TABLE categories (
    id            UUID    PRIMARY KEY,
    name          TEXT    NOT NULL UNIQUE,
    type          TEXT    NOT NULL CHECK (type IN ('income', 'expense')),
    is_predefined BOOLEAN NOT NULL DEFAULT FALSE,
    created_at    BIGINT  NOT NULL -- unix timestamp, seconds
);

-- Predefined categories, seeded at migration time with fixed ids so tests
-- and later migrations can reference them deterministically:
-- 8 expense categories + 1 income category.
INSERT INTO categories (id, name, type, is_predefined, created_at) VALUES
    ('00000000-0000-0000-0000-000000000001', 'Food',      'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000002', 'Transport', 'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000003', 'Clothes',   'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000004', 'Housing',   'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000005', 'Leisure',   'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000006', 'Health',    'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000007', 'Education', 'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000008', 'Other',     'expense', TRUE, 0),
    ('00000000-0000-0000-0000-000000000009', 'Salary',    'income',  TRUE, 0);
