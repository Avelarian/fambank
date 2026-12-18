-- Transactions owned by a user. Amounts are integer cents (signed:
-- positive = income, negative = expense).
CREATE TABLE transactions (
    id           UUID   PRIMARY KEY,
    user_id      UUID   NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    amount_cents BIGINT NOT NULL,
    category     TEXT   NOT NULL,
    note         TEXT   NOT NULL,
    date         DATE   NOT NULL,
    type         TEXT   NOT NULL CHECK (type IN ('income', 'expense'))
);

-- Supports "list my transactions, newest first".
CREATE INDEX transactions_user_date_idx ON transactions (user_id, date DESC, id DESC);
