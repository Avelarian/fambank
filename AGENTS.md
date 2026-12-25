# fambank — conventions for coding agents

Personal finance tracker: Rust backend + Angular frontend. This file is read
by the feature-coder chain and injected into the coder agent's prompt.

## Repository map

```
backend/            Rust workspace (Cargo.toml at backend/)
  src/domain/       Value objects and read models (no I/O)
  src/ports/        Repository/service traits (the ports)
  src/application/  Use-case services orchestrating ports
  src/adapters/     http/ (Axum routes), postgres/ (Pg* repos), memory.rs (in-memory repos for tests)
  migrations/       SQL migrations, named <timestamp>_<description>.sql
  tests/            Integration tests (HTTP + repository level)
frontend/           Angular 22 app (package.json at frontend/)
  src/app/          Feature folders: auth/, login/, transactions/
  src/app/app.routes.ts   Route table (authGuard protects authenticated pages)
specs/              Feature specs and tickets consumed by the feature-coder chain
```

## Backend conventions

- New modules must be registered in the parent `mod.rs` file.
- Migrations live in `backend/migrations/` (NOT behind `src/`). Never edit an
  already-applied migration; add a new one with a later timestamp.
- `backend/src/adapters/memory.rs` provides in-memory repository
  implementations for tests; keep them in sync with the Postgres adapters
  when a port gains a method.
- Tests that need Postgres read `DATABASE_URL`; when it is unset they skip
  themselves. CI runs the full suite against a fresh Postgres.
- Run checks from `backend/`: `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`.

## Frontend conventions

- Angular 22 standalone components (no NgModules). Use `inject()` for
  dependencies and signals for state.
- One feature per folder under `src/app/`; component logic in `<name>.ts`,
  template in `<name>.html` next to it.
- Tests are co-located as `<name>.spec.ts` and run with vitest
  (`npm test` = `ng test`).
- Add new pages to `src/app/app.routes.ts`; protect authenticated pages with
  `authGuard`.
- API calls go through a feature service (see `transactions/transaction.service.ts`),
  not directly from components.
- Run checks from `frontend/`: `npm run lint`,
  `npx tsc --noEmit -p tsconfig.app.json`,
  `npm test -- --no-watch --no-progress`.

## Tooling

- The feature-coder sandbox pre-installs dependencies and provides
  `fc-check backend|frontend`, which runs the checks above and prints a short
  summary; full logs are at `/tmp/fc-check/<project>.log`.
