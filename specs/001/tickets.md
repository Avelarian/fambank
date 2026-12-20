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

- scope: `POST /transactions` endpoint + validation.
- blocked_by: [T3]

## T5: `GET /transactions` endpoint

- scope: `GET /transactions` endpoint (scoped to caller, newest first).
- blocked_by: [T4]

## T6: Angular login page.

- scope: Angular login page.
- blocked_by: [T5]

## T7: Angular transactions page

- scope: Angular transactions page (list + create).
- blocked_by: [T6]
