# Checkpoint 03: Two-way payment ledger

> Access is superseded in part by [MVP: Scoped access](mvp-scoped-access.md):
> ledger access is checked against the project scope rather than workspace
> membership alone.

Date: 2026-12-29.
Branch: `feat/slice-03-ledger`, from `main` at `619fd7a` (PR #1 merged Slice 02).
Spec: the Slice 03 handoff (immutable maker-checker ledger with proof
evidence and an append-only audit trail). The architecture is in
[../architecture.md](../architecture.md) and the endpoints in
[../api.md](../api.md).

## Actionable units

Each unit is done when its tests pass and the unit before it is done.

- [x] 1. `core` and the ledger domain and ports. No framework import.
- [x] 2. The service over the in-memory store: roles and access, every
      transition, maker-checker, proof validation, feed filters, pagination,
      audit events, notifications.
- [x] 3. Migration `0003`, the Postgres repository with optimistic locking,
      the logging notification adapter, and shared storage adapters.
- [x] 4. The HTTP adapter, the server wiring, `api.md`, `e2e.sh`, and the
      curl run against the real server.
- [x] 5. The UI ledger tab, detail drawer, audit timeline, and the API client.
- [x] 6. The browser run against the real UI and the real server, including
      proof security and the release boot.

## What exists

```
crates/core/src/            ids.rs, types.rs (+ TransactionStatus, TransactionDirection,
                            LedgerScopeType, TransactionEventId), error.rs
crates/storage/src/         the shared StoragePort, LocalDisk and S3 adapters
crates/projects/src/        ports re-export StoragePort; adapters/storage removed
crates/ledger/src/
  domain/                   transaction.rs (state machine), proof.rs
  ports/                    inbound.rs (LedgerUseCases), outbound.rs (repositories, access,
                            project lookup, storage, notification, transaction)
  service/                  ledger_service.rs
  adapters/postgres/        mod.rs (transactor), transaction_repo.rs
  adapters/notify.rs        LogNotifications
  adapters/http/            routes, handlers, dto, extractors
  in_memory.rs              the store behind the fast tests (feature "testing")
crates/server/src/          state.rs, access.rs (identity and projects bridges), main.rs
migrations/0003_ledger_init.sql
ui/src/                     the ledger tab, transaction detail drawer, api client
```

## Schema

| Table | Keys and rules |
| --- | --- |
| `transactions` | `id` pk, `workspace_id` → workspaces (cascade), `scope_type`, `scope_id` uuid, nullable `milestone_id` → milestones (set null), `amount` numeric(15,2) > 0, `currency` char(3), `direction`, `payment_reference`, `description`, `paid_at` date, nullable proof columns (all present or all absent; allowed type; size 1 to 10485760), `status`, `created_by_user_id` → users, `created_by_role` developer or client, nullable acknowledgement columns (present iff verified), nullable `dispute_reason` (present iff disputed), timestamps |
| `transaction_events` | `id` pk, `transaction_id` → transactions (cascade), `event_type`, `actor_user_id` → users, `actor_role` developer or client, nullable `note`, `created_at`; append-only trigger refuses update and delete |

`transaction_status`, `transaction_direction`, `ledger_scope_type`, and
`transaction_event_type` are Postgres enum types. Indexes:
transactions by `(workspace_id, scope_type, scope_id, status)`;
events by `(transaction_id, created_at ASC)`. A trigger maintains
`updated_at` on transactions; a terminal-state trigger refuses update or
delete once `status` is `verified` or `voided`.

## Contracts

See [../api.md](../api.md) for every status and body. In one line each:
a developer or client logs a transaction in a project with an optional
proof receipt; either reads the project ledger filtered by status,
milestone, and direction, and one transaction with its events; the
counterparty verifies or disputes a pending entry; the creator voids a
pending entry or resubmits a disputed one; either downloads the proof after
their workspace access is checked.

### Roles

The caller's roles in the transaction's workspace come from
`WorkspaceAccessPort`; a member must hold `developer` or `client`.

| Caller | Reads | Writes |
| --- | --- | --- |
| developer or client member | yes | yes, under the state and maker-checker rules |
| property manager or tenant | 403 | 403 |
| not a member | 404 | 404 |

### State machine

| From | Action | Actor | To | Effect |
| --- | --- | --- | --- | --- |
| PENDING | verify | counterparty role, not the creator | VERIFIED | stamps `acknowledged_by_*` and `acknowledged_at`; terminal |
| PENDING | dispute | counterparty role, not the creator | DISPUTED | non-empty `dispute_reason` required |
| PENDING | void | the creator | VOIDED | terminal |
| DISPUTED | resubmit | the creator | PENDING | updates amount, reference, description, `paid_at`, and/or proof; clears `dispute_reason` and acknowledgement |
| VERIFIED or VOIDED | any action or edit | anyone | — | 409 conflict; terminal |

The counterparty role is the opposite of `created_by_role`: a client-created
entry is verified or disputed by a developer, and a developer-created entry
by a client. The creator never verifies or disputes their own entry, even
when they hold both roles. A different user holding the same role as the
creator is not the counterparty.

### Validation

| Situation | Result |
| --- | --- |
| amount is zero or negative | 400 |
| amount is not a decimal with two fraction digits, or is out of range | 400 |
| currency is not three uppercase letters | 400 |
| direction or status is unknown | 400 |
| payment reference is blank or over 255 characters | 400 |
| dispute reason is blank | 400 |
| proof type is not jpeg, png, webp, or pdf | 400 |
| proof bytes do not match the declared type | 400 |
| proof is empty | 400 |
| proof is above 10 MiB | 413 `payload_too_large` |
| milestone is not in the project | 404 `milestone not found` |
| transaction does not exist | 404 `transaction not found` |
| project is missing | 404 `project not found` |
| invalid state transition, maker-checker, or creator-only action | 409 `conflict` |
| access to a workspace the caller is not in | 404 `workspace not found` |

A body that does not parse is 400 for every caller. For a body that parses,
a request is authorized before its fields are checked. A write by a role
that cannot act gets 403 or 404/409 as the tables say, whatever the fields
hold.

### List and detail

The list is newest first (`created_at` descending, then `id` descending) and
paginated with `limit` (1 to 100, default 20) and an opaque `cursor`. Filters
are `status`, `milestone_id`, and `direction`. The detail carries the full
event list ordered by `created_at` ascending, then `id` ascending.

A proof download carries the stored content type, `X-Content-Type-Options:
nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, and
`Cache-Control: private, no-store`. An image is `inline`; a PDF is
`attachment`; the header file name is ASCII.

## Verification on 2026-12-29

Without a database: `propty-core` 15 tests, `propty-http` 2,
`propty-identity` 27 unit, 8 HTTP seam, and 3 architecture,
`propty-projects` 37 unit, 13 HTTP seam, and 4 architecture,
`propty-storage` 4, `propty-ledger` 27 unit, 7 HTTP seam, and 4
architecture, `propty-server` 33, and 43 UI tests. `cargo clippy -D
warnings`, `cargo fmt --check`, and `svelte-check` are clean. The ledger
tests were written before their implementation and failed first.

With Postgres: `propty-identity` 7, `propty-projects` 6, and
`propty-ledger` 3 adapter tests, each on a fresh database migrated from
`migrations/`. The ledger schema refuses a zero/negative amount, wrong
roles, partial or bad proofs, acknowledgement without verification, a blank
dispute reason, updates/deletes of verified or voided entries, and updates or
deletes of events.

With RustFS: the four `propty-projects` S3 tests pass again after the storage
adapters moved to `propty-storage`.

Against the running binary: `scripts/e2e.sh http://127.0.0.1:4001` passed all
67 checks (54 project/identity checks and 13 ledger checks) against a debug
build with `STORAGE_BACKEND=s3` and `migrations=3`. The ledger checks cover
the full dual-signoff flow, the terminal conflicts, the four-event detail,
proof download, and proof 401/404 security. The release binary
(`cargo build --release -p propty-server`) started on `:4002` with
`migrations=3` and `storage ready backend=S3`, and passed all 67 checks.

In Firefox through `agent-browser` 0.45.1: a client logged a payment with a
receipt, saw only Void on their own pending entry, and a developer saw Verify
and Dispute. The developer disputed with a reason, the client saw the dispute
banner and Amend & Resubmit, resubmitted with a new amount and reference, and
the developer verified. The detail drawer showed the four-event audit trail
and the proof preview loaded; the verified list entry showed the lock icon
and no actions, and the client saw only Open. No page error, no console
output, and no failed request; only the signed-out `identity/me` 401 probes.

Not run: the review by a stronger model, which this harness cannot run.

## Decisions

| Decision | Reason |
| --- | --- |
| The storage adapters move to `crates/storage`; both modules use its one `StoragePort` | Two copies of the local and S3 adapters would drift; both services share one bucket and one project folder |
| One user with several roles in a workspace is logged as developer when they create an entry | Developer is the side that spends the project budget; the stored role decides the counterparty |
| A second user who holds the creator's role only is not the counterparty | The handoff pairs developer and client; the role must be the opposite side |
| The proof is optional and travels as a multipart `proof` part beside a JSON `transaction`/`resubmit` part | The handoff allows JSON DTOs or multipart for a receipt; one part for the fields keeps JSON and multipart bodies the same shape |
| Events are append-only in the schema and terminal transactions refuse updates at the schema too | The trust property rests on the database, not only the service checks |
| Notifications fire after the commit and a failure is logged, not returned | A committed payment must not look failed because a log sink or mailer failed |
| Resubmit keeps the existing proof when no new file is sent | A creator changing only the bank reference must not lose the receipt |
| The project directory lookups sit on a `ProjectDirectory` port in `projects`; `server` bridges the ledger lookup to it | The ledger never queries project tables and `server` stays the composition root |
| Proof download streams through the API at `/proof` | The browser can send the session cookie on an `<img>` or link; the route checks workspace access before reading the bytes |

## Not built yet

- Aggregated budget/paid/pending dashboards and PDF/CSV audit pack exports
  (Slice 04).
- Real email or WhatsApp dispatch; `NotificationPort` logs only.
- Asset and rent schedules (Slices 05 and 06); `asset` scope is reserved and
  has no lookup or route yet.
- Editing a transaction in `VERIFIED` or `VOIDED` is never allowed; there is
  no admin override.
