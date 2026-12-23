# propty

One binary that serves an Axum API and a Svelte single-page app, with
PostgreSQL behind them. The UI build is embedded in the binary at compile
time, so the API and the app share one origin and one port.

## Prerequisites

- Rust stable. `rust-toolchain.toml` selects the channel.
- Node 20.19 or 22.12 and later. Vite 8 sets this minimum.
- PostgreSQL.
- `just`, to run the commands in the `justfile`. `nix develop` provides all
  of the above.

## Configure

`just setup` writes a `.env` file at the repository root from
`.env.example`, with a random database password. It refuses to replace an
existing `.env`. `.env` is git-ignored. Do not commit it.

Two tools read that file. Docker Compose uses `POSTGRES_USER`,
`POSTGRES_PASSWORD`, `POSTGRES_DB`, `POSTGRES_PORT`, and `REDIS_PORT` for the
containers. `just` loads `DATABASE_URL`, `REDIS_URL`, `HOST`, and `PORT` into
the environment of the server.

| Variable            | Purpose                                              |
| ------------------- | ---------------------------------------------------- |
| `POSTGRES_USER`     | Database role that owns the schema                   |
| `POSTGRES_PASSWORD` | Password of that role                                |
| `POSTGRES_DB`       | Database name                                        |
| `POSTGRES_PORT`     | Host port of the container; `5333`                   |
| `REDIS_PORT`        | Host port of the container; `6380`                   |
| `DATABASE_URL`      | Connection string the server uses                    |
| `REDIS_URL`         | Connection string for later slices; unused for now   |
| `HOST`              | Server IP address to listen on; `0.0.0.0` is every interface |
| `PORT`              | Server port; `4000`                                 |

The password appears twice: in `POSTGRES_PASSWORD` and inside `DATABASE_URL`.
Keep the two equal.

The server also reads `PROPTY_DB_MAX_CONNECTIONS` (default `10`). Each server
variable has a matching flag: `--database-url`, `--host`, `--port`,
`--db-max-connections`. A flag overrides the variable:
`just dev --host 127.0.0.1 --port 4000`.

### Network access

`HOST=0.0.0.0` makes the UI and the API reachable from other devices, for
example at `http://192.168.100.2:4000`. `HOST` must be an IP address. The API
has no authentication yet, so every device on that network can call it.
Without `HOST` the server listens on `127.0.0.1` and stays private. Postgres
and Redis stay on loopback; only the server needs to accept network
connections.

If the host runs a firewall, open ports 4000 and 5173 on it. 4000 is the
server and 5173 is the Vite dev server.

## Services

Postgres and Redis run from `compose.yaml`:

```bash
just stack-up       # start both and wait for their healthchecks
just stack-down     # stop both; the volumes are kept
just stack-reset    # stop both and delete the volumes
```

The containers publish `127.0.0.1:5333` (Postgres) and `127.0.0.1:6380`
(Redis) only. The data lives in the volumes `propty_postgres-data` and
`propty_redis-data`.

## Build and run

```bash
just setup                           # writes .env
just stack-up                       # Postgres and Redis
npm --prefix ui install
npm --prefix ui run build                # writes ui/dist
cargo build --release -p propty-server   # embeds ui/dist
set -a; . ./.env; set +a                # loads DATABASE_URL
./target/release/propty-server
```

Open <http://127.0.0.1:4000>. `GET /api/v1/health` returns
`{"status":"ok"}`.

A release build fails when `ui/dist/index.html` is missing, so a release
binary never ships without the real UI. A debug build without it serves a
placeholder page at `/` that names the build command.

## Migrations

The server applies every pending file in `migrations/` at startup, before it
binds the listener. A failed migration stops the server. Add migrations as
`<timestamp>_<name>.sql`; never edit a file that has run.

## Develop

Start the services once, then run the API in one terminal and the UI with hot
reload in another:

```bash
just stack-up                   # once
just dev                        # :4000
just dev-ui                     # :5173 on every interface, proxies /api to :4000
```

Open <http://127.0.0.1:5173>, or `http://<host address>:5173` from another
device. In a debug build the server reads `ui/dist`
from disk at request time, so a UI rebuild needs no Rust rebuild.

## Verify

```bash
just verify        # fmt, clippy, cargo test, svelte-check, vitest
just e2e           # routing checks and an identity flow, against a running server on :4000
```

The identity tests need a Postgres server. `just test` passes `DATABASE_URL`
from `.env` to them, and each test gets a fresh database on that server,
which it drops afterwards. Without `DATABASE_URL` these tests fail; they do
not skip. The two `propty-core` tests still read `TEST_DATABASE_URL`.

`just e2e` registers users named `e2e-<timestamp>@example.com` in the
database of the server it tests.

## Layout

```
crates/core/       AppState, DbPool, AppError, extractors, migrations
crates/identity/   auth, workspaces, memberships, invitations
crates/server/     the binary: config, router, embedded UI
crates/projects,ledger,assets,leasing/   reserved for later slices
migrations/        SQLx migrations
ui/                Svelte 5 + Vite; ui/dist is embedded
docs/checkpoints/  what has been built at each step
```

## Identity API

Every route lives under `/api/v1/identity` and answers JSON.

| Method | Path | Access | Result |
| --- | --- | --- | --- |
| POST | `auth/register` | open | 201, a session; 409 when the email is in use |
| POST | `auth/login` | open | 200, a session; 401 on a wrong email or password |
| GET | `auth/me` | session | the user |
| POST | `auth/logout` | session | 204, revokes this session |
| DELETE | `auth/sessions` | session | 204, revokes every session of the user |
| GET | `workspaces` | session | the user's workspaces with the user's role |
| POST | `workspaces` | session | 201; the creator becomes `developer`; 409 when the slug is in use |
| GET | `workspaces/{id}/members` | member | the members |
| GET | `workspaces/{id}/invitations` | developer | the pending invitations |
| POST | `workspaces/{id}/invitations` | developer | 201 with the raw token, shown once; 409 for a member or a second pending invitation |
| POST | `invitations/accept` | the invited user | 200, the workspace and the role |
| DELETE | `invitations/{id}` | developer | 204, revokes it; 404 when it is no longer pending |

A session is a 32-byte random token. Send it as `Authorization: Bearer
<token>` or in the `propty_session` cookie that `register` and `login` set.
The database stores only the SHA-256 of the token. A session lasts 7 days,
and so does an invitation. Passwords are hashed with Argon2id.

Roles are `developer`, `client`, `property_manager`, and `tenant`. Only a
`developer` invites, revokes, and lists invitations. A user who is not a
member of a workspace gets 404 `workspace not found` for every route under
it; a member without the role gets 403.

Handlers take the signed-in user as `CurrentUser` and the request body as
`propty_core::extract::Json<T>`; a body that does not parse is a 400 in the
error contract, and a path argument that is not a UUID is a 404.

## Conventions

- Every API error has the body `{"error":{"code":"...","message":"..."}}`
  and one status of 400, 401, 403, 404, 409, or 500. A 500 carries the fixed
  message `internal server error`; the cause goes to the log. Return
  `AppError` from `propty_core` and the mapping is automatic.
- An unmatched path under `/api` answers a JSON 404, never HTML. Every other
  unmatched path answers the app, except a missing `/assets/*` file, a
  trailing slash, and any path with a `.` or `..` segment, which answer 404.
- A request body that does not parse is a 400 `bad_request` with the parser's
  message, and a path argument that is not a UUID is a 404 `route not found`.
  Use `propty_core::extract::{Json, Path}` so this holds.
