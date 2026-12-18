# Spec 001 — questions / interpretation notes

## T3 (JWT auth gateway)

Q: Does "register/login endpoints" in T3's scope include the inbound HTTP
layer (axum router + binary), or only the gateway service?

Resolution (implemented): both. T3 adds `adapters::http` with
`POST /auth/register` and `POST /auth/login` (201/200 + JWT, 409 duplicate,
401 bad credentials, 400 invalid input) and a `main.rs` wiring Postgres +
argon2 + HS256 JWT + system clock. T4/T5 will extend the same router with
the transaction endpoints and bearer-token extraction.

Chosen defaults: HS256 with a shared secret (`JWT_SECRET` env, ephemeral
random fallback with a warning), argon2id hashing, 24 h token TTL, minimum
password length 8. Login returns the same 401 body for unknown email and
wrong password so the endpoint does not leak which emails are registered.
