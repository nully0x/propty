# Architecture

Propty is one binary that serves an API and an embedded UI, with PostgreSQL
behind them. The code is a Cargo workspace of small crates that follow
hexagonal architecture: the business rules sit in the middle, frameworks sit
at the edges, and nothing in the middle knows a framework.

## The rule

Dependencies point inward, never sideways and never outward.

```
adapters  ──▶  service  ──▶  domain  ──▶  core
   │             │
   └──── ports ──┘   (traits the adapters implement and the services call)
```

- `core` imports no framework: no `axum`, no `sqlx`, no web server, no
  database driver.
- Every domain crate has the same four parts: `domain`, `ports`, `service`,
  `adapters`. The first three import no framework either.
- `adapters` is the only place that names a framework.
- `crates/server` is the only crate that builds concrete adapters and hands
  them to services. It is the composition root.
- `crates/http` is the one crate below `server` that two modules share. It
  renders the error contract and owns the extractors, so no module has its
  own copy of either.

A test enforces the first two rules
(`crates/identity/tests/architecture.rs`). It fails the build when a framework
import appears in `core`, `domain`, `ports`, or `service`, when an inner layer
reaches into `adapters`, or when the routing table does more than wiring.

## Workspace

```
crates/core/        ids.rs      typed ids: UserId, WorkspaceId, ProjectId, TransactionId, AssetId, LeaseId, …
                    types.rs    Role, ScopeType, Currency, Money
                    error.rs    AppError, with the status, code, and message the client sees
crates/identity/    Slice 01: auth, workspaces, roles, scoped invitations
crates/projects/    Slice 02: projects, milestones, progress updates with media
crates/http/        the HTTP contract every module shares: error body, Json, Path, Query, the session token
crates/ledger/      Slice 03: two-way payment ledger; Slice 04: budget rollup and audit-pack data (UI renders CSV/PDF)
crates/storage/     the shared StoragePort with LocalDisk and S3 adapters
crates/assets/      Slice 05: handover vault and completed units   (reserved)
crates/leasing/     Slice 06: tenants, leases, rent, maintenance   (reserved)
crates/server/      the binary: config, pool, migrations, wiring, static assets
migrations/         the SQLx migrations, one file per slice
ui/                 the Svelte app; ui/dist is embedded into the binary
```

## One domain crate

```
src/domain/         entities, invariants, validation. Pure functions and data.
src/ports/          inbound.rs   the use-case trait the delivery layer calls
                    outbound.rs  the repository, hasher, and token traits the
                                 services need, plus the transaction
src/service/        the workflows. Depends on ports only.
src/adapters/       crypto/      Argon2 hashing, random tokens
                    postgres/    one file per repository, all over one transaction
                    http/        routes.rs (wiring), handlers.rs (translation),
                                 dto.rs (wire contracts), extractors.rs
                    storage/     LocalDisk (a folder), S3 (an S3-compatible bucket)
```

### Domain

Entities carry ids from `core`, the chrono types for time, and nothing else.
Invariants are functions that return `AppError`: the invitation matrix,
the scope rules, acceptability, and the validators. They have unit tests
and need no database.

### Ports

`inbound.rs` holds `IdentityUseCases` and the request and result types it
uses. `outbound.rs` holds one trait per repository, `PasswordHasher`,
`TokenGenerator`, and the transaction:

- `Transactor::begin()` opens a unit of work and returns a `Transaction`.
- `Transaction` is all four repositories over one database transaction, plus
  `commit`. A workflow that returns early drops it, and the database rolls
  back every write the workflow made. This is what keeps accept-invitation
  atomic while the service stays free of SQL.

### Service

`IdentityService` implements `IdentityUseCases`. Each workflow opens a
transaction, validates through the domain functions, reads and writes through
the ports, and commits. It never sees a row, a request, or a response.

### Adapters

- `postgres/` maps rows to entities and entities to SQL. Enum columns cross
  the boundary as text (`role::text`, `$n::membership_role`). Constraint
  violations keep their meaning: a unique violation is `Conflict`, a foreign
  key violation is `NotFound`, everything else is `Internal`.
- `crypto/` runs Argon2 off the async runtime and makes 32-byte base64url
  tokens; the database stores only their SHA-256.
- `http/` is thin. `routes.rs` only wires paths to handlers and adds the
  cookie layer. `handlers.rs` extracts DTOs and the session, calls the use
  case, sets or clears the cookie, and returns DTOs. `dto.rs` holds every
  request and response struct; domain types are never serialized directly.
  `extractors.rs` holds `Json`, `Path`, and `CurrentUser`. Their rejection is
  `Rejection`, the HTTP form of `AppError`, so a body that does not parse is
  a 400 in the error contract and a path argument that is not a UUID is a
  404.

## Across crates

- A domain crate never queries another domain crate's tables and never
  depends on another domain crate. When two modules must cooperate, the
  consumer defines a narrow port and `server` fills it from the other
  module's inbound port. `projects` and `ledger` ask `WorkspaceAccessPort`
  for workspace access and the roles covering one project or asset, and
  `SessionResolver` for the user behind a token. `server/src/access.rs`
  implements these over `IdentityUseCases`, filtering memberships by scope
  and exposing the workspace owner's `owner_role` on their projects.
  Identity asks `ScopeDirectoryPort` whether a project or asset scope
  exists; `server` fills it from the project and asset directories.
  Assets asks `ProjectHandoverPort` for completed-project metadata and
  client members, and `MembershipGrantPort` to grant asset client scope. A test in `crates/projects` or `crates/ledger` fails when the
  crate names identity anywhere.
- Each slice adds its own migration file (`0001_identity_init.sql`,
  `0002_projects_init.sql`, …). Migrations are embedded at compile time and
  run at startup, before the listener binds.
- The error contract is app-wide: `{"error":{"code":"…","message":"…"}}`.
  `core` owns the status, code, and message; `http` renders it. A 500 carries
  the fixed message `internal server error`; the cause goes to the log.

## The composition root

`crates/server` reads the environment (`config.rs`), connects the pool and
runs the migrations (`main.rs`), builds the adapters, injects them into the
services, fills the ports between modules (`access.rs`), and stores the use
cases in `AppState` (`state.rs`). The router
mounts each module's routing table under `/api/v1/<module>` and attaches the
static asset handler (`static_assets.rs`) as the fallback. Nothing else in
the workspace knows a concrete adapter type.

## Tests

| Suite | Runs through | Needs |
| --- | --- | --- |
| `core` unit tests | the types and the error table | nothing |
| `domain` and `service` unit tests | the service over in-memory repositories | nothing |
| `tests/api.rs` | routing table, extractors, service, crypto, in-memory repositories | nothing |
| `tests/architecture.rs` | the source tree | nothing |
| `tests/postgres.rs` | the repositories over one real transaction | Postgres |
| `scripts/e2e.sh` | the running binary | Postgres |

Every test is written before the code it proves and fails first. The seam
tests walk decision tables: the session gate, the invitation matrix, the
accept outcomes, the revoke permissions, the validation errors.

## Adding a slice

1. Create the crate with `domain/`, `ports/`, `service/`, and `adapters/`,
   and mirror `identity`. The `http` adapter takes `Json`, `Path`, `Query`,
   `Rejection`, and `token_from` from `propty-http`; it writes its own
   `CurrentUser` over a session port.
2. Add the ids and types the slice needs to `core`.
3. Add the migration as the next numbered file.
4. Write the domain tests, then the domain. Write the service tests over an
   in-memory store, then the service.
5. Add the Postgres adapter and `tests/postgres.rs`.
6. Add the HTTP adapter and `tests/api.rs`.
7. In `server`, add the use case to `AppState`, mount the routing table, and
   extend `scripts/e2e.sh`.
