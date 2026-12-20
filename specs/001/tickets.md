---
spec_id: "001"
---

# Tickets

## T1: Domain types

- scope: Domain types (user, transaction, jwt claims) + unit tests.
- blocked_by: []

## T2: Postgres repository layer

- scope: Postgres repository layer (migrations, user + transaction tables).
- blocked_by: [T1]

## T3: JWT auth gateway

- scope: JWT auth gateway (register/login endpoints, hashing, token signing).
- blocked_by: [T2]

## T4: `POST /transactions` endpoint + validation.

- scope: backend/src/main.rs, backend/src/adapters/http/mod.rs, backend/src/adapters/http/transactions*.rs, backend/src/application/mod.rs, backend/src/application/transaction*.rs, backend/tests/transactions*.rs
- blocked_by: [T3]
- checks: [backend]
- done_when: A caller with a valid JWT can create a transaction with 201, missing or invalid JWTs receive 401, and invalid payloads are rejected, with tests in `backend/tests/transactions*.rs` passing.

## T5: `GET /transactions` endpoint

- scope: backend/src/main.rs, backend/src/adapters/http/mod.rs, backend/src/adapters/http/transactions*.rs, backend/src/application/mod.rs, backend/src/application/transaction*.rs, backend/tests/transactions*.rs
- blocked_by: [T4]
- checks: [backend]
- done_when: `GET /transactions` returns only the caller's transactions newest first with 200, rejects missing or invalid JWTs with 401, and has passing tests in `backend/tests/transactions*.rs`.

## T6: Angular login page.

- scope: frontend/src/app/app.config.ts, frontend/src/app/app.routes.ts, frontend/src/app/auth/**, frontend/src/app/login/**
- blocked_by: [T5]
- checks: [backend, frontend]
- done_when: A user can log in with valid credentials, receive a JWT, be redirected to `/transactions`, and see an authentication failure for invalid credentials, with frontend lint and headless tests passing.

## T7: Angular transactions page

- scope: frontend/src/app/app.config.ts, frontend/src/app/app.routes.ts, frontend/src/app/auth/**, frontend/src/app/transactions/**
- blocked_by: [T6]
- checks: [backend, frontend]
- done_when: An authenticated user can list only their transactions newest first and create a transaction from the Angular form, with frontend lint and headless tests passing.
