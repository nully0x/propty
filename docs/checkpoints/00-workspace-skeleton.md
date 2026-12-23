# Checkpoint 00: Workspace and single-binary skeleton

Date: 2026-12-23.
Branch: `chore/axum-svelte-workspace-scaffold`, uncommitted when this was written.
Base: `main` at `a32b364`, an empty initial commit.

## Purpose

propty is one binary that serves an Axum API and an embedded Svelte app, with
PostgreSQL behind it. This checkpoint covers the workspace, the binary, the
database setup, the error contract, and the development stack. No domain
slice exists yet.

## What exists

```
crates/core/       propty-core     DbPool, connect with migrations, AppState, AppError
crates/identity/   propty-identity Router<AppState>, mounted at /api/v1/identity, no routes
crates/server/     propty-server   The binary: config, router, embedded UI, build.rs
crates/projects,ledger,assets,leasing   Empty reserved crates
migrations/        Empty; every .sql file here runs at startup
ui/                Svelte 5 app; ui/dist is embedded into the binary
compose.yaml       Postgres on 127.0.0.1:5333, Redis on 127.0.0.1:6380
scripts/e2e.sh     Routing checks against a running server
justfile           Every command; `just --list` shows them
flake.nix          Dev shell: Rust stable, Node, just
```

Resolved versions: axum 0.8.9, sqlx 0.9.1, rust-embed 8.14.0, clap 4.6.10,
tokio 1.55.0, Svelte 5.63.0, Vite 8.4.5, vitest 5.1.2, TypeScript 6.0.3.

## Configuration

`just setup` writes `.env` from `.env.example` with a random password. The
file is mode 600 and git-ignored. Two tools read it: Docker Compose and
`just`.

| Variable                    | Read by   | Default          | Purpose                          |
| --------------------------- | --------- | ---------------- | -------------------------------- |
| `POSTGRES_USER`             | compose   | `propty`         | Role that owns the schema        |
| `POSTGRES_PASSWORD`         | compose   | required         | Password of that role            |
| `POSTGRES_DB`               | compose   | `propty`         | Database name                    |
| `POSTGRES_PORT`             | compose   | `5333`           | Host port of the container       |
| `REDIS_PORT`                | compose   | `6380`           | Host port of the container       |
| `DATABASE_URL`              | server    | required         | Connection string                |
| `HOST`                      | server    | `127.0.0.1`      | IP address to listen on          |
| `PORT`                      | server    | `4000`           | Port to listen on, 1 to 65535    |
| `PROPTY_DB_MAX_CONNECTIONS` | server    | `10`             | Pool size, minimum 1             |
| `REDIS_URL`                 | nobody    | `redis://…:6380` | Prepared for later slices        |

Each server variable has a flag: `--database-url`, `--host`, `--port`,
`--db-max-connections`. A flag overrides the variable.

## Commands

| Command            | Effect                                                     |
| ------------------ | ---------------------------------------------------------- |
| `just setup`       | Write `.env`; refuses to replace an existing one           |
| `just stack-up`    | Start Postgres and Redis; wait for both healthchecks       |
| `just stack-down`  | Stop both; keep the volumes                                |
| `just stack-reset` | Stop both and delete the volumes                           |
| `just dev`         | Debug server on `:4000`; extra flags go to the server      |
| `just dev-ui`      | Vite on `:5173`, every interface; proxies `/api` to `:4000` |
| `just build`       | Build the UI, then the release binary                      |
| `just verify`      | fmt check, clippy, cargo test, svelte-check, vitest        |
| `just e2e [url]`   | Run `scripts/e2e.sh` against a running server              |

## Contracts

### Errors

Every handler returns `AppError` from `propty_core`. The response body is
`{"error":{"code":"…","message":"…"}}` with `application/json`.

| Variant                | Status | Code              | Message                                   |
| ---------------------- | ------ | ----------------- | ----------------------------------------- |
| `BadRequest(m)`        | 400    | `bad_request`     | `m`                                       |
| `Unauthorized`         | 401    | `unauthorized`    | `authentication required`                 |
| `Forbidden`            | 403    | `forbidden`       | `forbidden`                               |
| `NotFound(what)`       | 404    | `not_found`       | `<what> not found`                        |
| `Conflict(m)`          | 409    | `conflict`        | `m`                                       |
| `Database(RowNotFound)`| 404    | `not_found`       | `record not found`                        |
| unique violation       | 409    | `conflict`        | `a record with these values already exists` |
| any other error        | 500    | `internal_error`  | `internal server error`                   |

A 500 never carries the source error. The server logs the full error chain
at `error` level and returns the fixed message.

### Routing

| Request                             | Result                                        |
| ----------------------------------- | --------------------------------------------- |
| `GET /api/v1/health`                | 200 `{"status":"ok"}`                         |
| `POST /api/v1/health`               | 405                                           |
| `GET /api/v1/identity`, and deeper  | 404 JSON, `route not found`                   |
| any other path under `/api`         | 404 JSON, never HTML                          |
| `GET /` and `/index.html`           | 200 HTML, `cache-control: no-cache`           |
| `GET /assets/<file>`                | 200 with a MIME type, one year, `immutable`   |
| `GET /assets/<missing>`             | 404 JSON                                      |
| `GET /<client route>`               | 200, the entry page                           |
| `POST /<client route>`              | 405, `allow: GET, HEAD`                       |
| a trailing slash, a `.` or `..` segment, a backslash | 404 JSON                     |

Only plain relative file names reach the asset store.

### Startup and migrations

The server reads the configuration, connects the pool (5 s acquire
timeout), runs every pending file in `migrations/`, then binds the listener.
A failure at any step stops the server before it serves. With an unreachable
database, startup fails after about 5 s, because sqlx retries the connection
until the acquire timeout. The migrations are embedded at compile time. The
`_sqlx_migrations` table records the applied versions. No migration exists
yet.

### UI embedding

`build.rs` exports `PROPTY_UI_FOLDER`. When `ui/dist/index.html` exists, that
folder is embedded. When it is missing, a debug build embeds a placeholder
page that names the build command, and a release build fails. A debug binary
reads the folder from disk at request time, so a UI rebuild needs no Rust
rebuild. Run `cargo build` once after the first UI build, so the binary
points at `ui/dist`.

## Verification on 2026-12-23

- `just verify`: fmt and clippy clean with `-D warnings`; `propty-core` 5
  tests and `propty-server` 25 tests pass; `svelte-check` reports 0 errors and
  0 warnings; vitest 8 tests pass.
- `just e2e` against the release binary: 17 checks pass, through
  `127.0.0.1:4000` and through `192.168.100.2:4000`.
- A headless Firefox screenshot of the release binary shows the page with
  "Healthy".
- The database tests ran against a throwaway `postgres:17` container and
  against the compose Postgres. Without `TEST_DATABASE_URL` they print
  "skipped" and pass.
- `nix develop` builds and provides just, Node, and Rust.

Every test was written before its implementation and failed first.

## Decisions

| Decision                                                  | Reason                                                        |
| --------------------------------------------------------- | ------------------------------------------------------------- |
| `propty` is the prefix for packages, binary, env, compose | Owner's choice                                                 |
| Package `propty-core` in `crates/core`, not a bare `core` | A bare `core` package shadows the standard crate               |
| Handlers are `async fn`                                   | axum 0.8 implements `Handler` for async functions only         |
| The identity router is typed `Router<AppState>`           | axum 0.8 `nest` requires the state type of the outer router    |
| `build.rs` selects the embed folder                       | A release binary never ships a placeholder; cargo never writes into `ui/dist` |
| `HOST` and `PORT` are separate; `HOST` defaults to `127.0.0.1` | Separate values match common platforms; the server is private unless configured |
| Compose ports bind `127.0.0.1` only                       | Only the server needs to accept network connections            |
| Redis is in the stack and in `.env`, not in the server    | No consumer yet; a live connection in `AppState` would force every router test to connect |
| A unique violation maps to 409                            | The database is the backstop for a race that a handler check misses |
| An unmatched `/api` path returns the `AppError` 404       | The UI never answers for the API; one body shape everywhere    |
| Vitest runs from `vitest.config.ts`, not the Vite config   | Unit tests need no Svelte plugin                                |
| The flake mirrors the signet-sandbox dev shell            | The owner's environment is Nix                                 |

## Host prerequisites

The host firewall must admit ports 4000 and 5173 for LAN access, or trust
the LAN interface. Docker-published ports do not pass through the NixOS
firewall, so the compose ports would be reachable from the LAN if they bound
`0.0.0.0`. They bind `127.0.0.1`.

## Not built yet

- Authentication. Every `/api` route is open to any device that can reach the server.
- Any route under `/api/v1/identity`.
- Any migration or schema.
- A Redis client in the server.
- A readiness check that queries the database. `/api/v1/health` is liveness only.
- Request logging, rate limiting, CI, a license, deployment images.

## Next step

Slice 01, Identity: authentication, workspaces, roles, and invitations in
`crates/identity`, with their migrations.
