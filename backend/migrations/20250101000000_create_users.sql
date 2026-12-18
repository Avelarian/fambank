-- Users of the family bank: identity + hashed credentials.
CREATE TABLE users (
    id            UUID   PRIMARY KEY,
    email         TEXT   NOT NULL UNIQUE,
    password_hash TEXT   NOT NULL,
    created_at    BIGINT NOT NULL -- unix timestamp, seconds
);
