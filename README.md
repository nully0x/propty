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

Create a `.env` file at the repository root and start from `.env.example`.
The password inside `DATABASE_URL` must match `POSTGRES_PASSWORD` in
`compose.yaml`. `.env` is git-ignored. Do not commit it.

The server reads that file at startup, so `cargo run` needs no other step.
It looks for `.env` in its working directory and then in each parent
directory. The database tests read it too, when they compile. Docker
Compose does not read it; `compose.yaml` sets the credentials of the
containers.

| Variable       | Purpose                                              |
| -------------- | ---------------------------------------------------- |
| `DATABASE_URL` | Connection string the server and the tests use       |
| `REDIS_URL`    | Connection string for later slices; unused for now   |
| `HOST`         | Server IP address to listen on; `0.0.0.0` is every interface |
| `PORT`         | Server port; `4000`                                  |
| `STORAGE_BACKEND` | `local` (default) or `s3`                         |
| `UPLOAD_DIR`   | Folder for the `local` backend; `./data/uploads`      |
| `S3_ENDPOINT`  | S3 API address; `http://127.0.0.1:9000` for RustFS    |
| `S3_BUCKET`    | Bucket name; `propty`; created when it is missing     |
| `S3_REGION`    | Region name; `us-east-1`                              |
| `S3_ACCESS_KEY` | S3 access key                                        |
| `S3_SECRET_KEY` | S3 secret key                                        |

The password appears twice: in `compose.yaml` and inside `DATABASE_URL`.
Keep the two equal.

The server also reads `PROPTY_DB_MAX_CONNECTIONS` (default `10`). Each server
variable has a matching flag: `--database-url`, `--host`, `--port`,
`--db-max-connections`. A flag overrides the variable:
`just dev --host 127.0.0.1 --port 4000`. A variable that is already in the
environment keeps its value, so the order is flag, then environment, then
`.env`, then the default.

Uploads go to `UPLOAD_DIR` (`./data/uploads` by default, or `--upload-dir`),
one file per attachment. `.gitignore` leaves `data/` out of the repository.
To keep uploads in the RustFS service instead, set `STORAGE_BACKEND=s3` with
the `S3_*` values from `.env.example`; the bucket is created on startup when
it does not exist. `S3_ENDPOINT`, `S3_ACCESS_KEY`, and `S3_SECRET_KEY` are
required for `s3`; the others have defaults.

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

Postgres, Redis, and RustFS run from `compose.yaml` (the credentials in it
are literal development values):

```bash
docker compose up -d --wait       # start, and wait for their healthchecks
docker compose down               # stop; the volumes are kept
docker compose down --volumes     # stop and delete the volumes
```

Postgres publishes port 5333 on every interface, Redis publishes
`127.0.0.1:6380`, and RustFS publishes 9000 (S3 API) and 9001 (console on
`http://127.0.0.1:9001`, credentials `propty` / `propty-dev`). The data lives
in the volumes `propty_postgres-data`, `propty_redis-data`, and
`propty_rustfs-data`.

## Build and run

```bash
docker compose up -d --wait             # Postgres and Redis
yarn --cwd ui install
yarn --cwd ui run build                # writes ui/dist
cargo build --release -p propty-server   # embeds ui/dist
./target/release/propty-server       # reads .env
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
docker compose up -d --wait       # once
just dev                        # :4000; cargo run -p propty-server is the same
just dev-ui                     # :5173 on every interface, proxies /api to :4000
```

Open <http://127.0.0.1:5173>, or `http://<host address>:5173` from another
device. In a debug build the server reads `ui/dist`
from disk at request time, so a UI rebuild needs no Rust rebuild.

The UI is installed and run with yarn 1; `yarn --cwd ui <script>` is what
the `ui-*` recipes run. `ui/.yarnrc` turns engine checks off, as npm did, so
the install works on Node 24 (`nix develop`) and on Node 25.

## Verify

```bash
just verify        # fmt, clippy, cargo test, svelte-check, vitest
just e2e           # identity, projects, ledger, budget audit, and asset vault flows against a running server on :4000
```

The identity, projects, and ledger tests need a Postgres server. They read
`DATABASE_URL` from `.env` when they compile, and each test gets a fresh
database on that server, which it drops afterwards. The two `propty-core`
tests still read `TEST_DATABASE_URL`.

The S3 storage tests need RustFS. They run when `TEST_S3_ENDPOINT`,
`TEST_S3_ACCESS_KEY`, and `TEST_S3_SECRET_KEY` are set:

```bash
TEST_S3_ENDPOINT=http://127.0.0.1:9000 \
TEST_S3_ACCESS_KEY=propty TEST_S3_SECRET_KEY=propty-dev \
just test
```

`just e2e` registers users named `e2e-<timestamp>@example.com` in the
database of the server it tests.

## Layout

Every domain crate has the same four parts: `domain`, `ports`, `service`,
`adapters`. See [docs/architecture.md](docs/architecture.md).

```
crates/core/       ids, types, AppError. No framework imports.
crates/identity/   Slice 01: auth, workspaces, roles, scoped invitations
crates/projects/   Slice 02: projects, milestones, progress updates with media
crates/ledger/     Slice 03: two-way payment ledger; Slice 04: budget rollup and audit-pack data
crates/assets/     Slice 05: asset handover vault, external properties, vault documents
crates/storage/    the shared storage port with LocalDisk and S3 adapters
crates/http/       the shared HTTP contract: error body, extractors, session token
crates/server/     the binary: config, state, pool and migrations, wiring, static assets
crates/assets,leasing/   reserved for Slices 05 and 06
migrations/        SQLx migrations, one file per slice
ui/                Svelte 5 + Vite; ui/dist is embedded
docs/              api.md, architecture.md, ui.md, checkpoints/
```

## API

`GET /api/v1/health` answers `{"status":"ok"}`. Identity lives under
`/api/v1/identity`: register, login, logout, me, and the invitation routes
(create, list, revoke, accept). Sessions are bearer tokens or the
`propty_session` cookie. [docs/api.md](docs/api.md) lists every endpoint with
its request and response shapes, its errors, the invitation matrix, and a
curl walkthrough.


Handlers take the signed-in user as `CurrentUser` and the request body as
`propty_core::extract::Json<T>`; a body that does not parse is a 400 in the
error contract, and a path argument that is not a UUID is a 404.

## Conventions

- Every API error has the body `{"error":{"code":"...","message":"..."}}`
  and one status of 400, 401, 403, 404, 409, or 500. A 500 carries the fixed
  message `internal server error`; the cause goes to the log. Return
  `AppError` from `propty_core`; the HTTP adapter renders it.
- An unmatched path under `/api` answers a JSON 404, never HTML. Every other
  unmatched path answers the app, except a missing `/assets/*` file, a
  trailing slash, and any path with a `.` or `..` segment, which answer 404.
- A request body that does not parse is a 400 `bad_request` with the parser's
  message, and a path argument that is not a UUID is a 404 `route not found`.
  Use `Json`, `Path`, and `CurrentUser` from the HTTP adapter
  (`adapters::http::extractors`) so this holds.
