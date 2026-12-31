# Checkpoint 01: Identity

> Superseded in part by [MVP: Scoped access](mvp-scoped-access.md): roles now
> include `workspace_admin`, scopes are `workspace`, `project`, and `asset`,
> and operational roles only receive project or asset memberships.

Date: 2026-12-25.
Branch: `feat/slice-01-identity`, from `main` at `2bf26f0`.
Spec: the Slice 01 handoff (hexagonal architecture, invitation matrix,
scoped invitations). The architecture is in [../architecture.md](../architecture.md)
and the endpoints in [../api.md](../api.md).

## What exists

```
crates/core/src/            ids.rs, types.rs (Role, ScopeType, Currency, Money), error.rs. No framework.
crates/identity/src/
  domain/                   user, workspace (Scope, Membership), invitation (matrix), session
  ports/                    inbound.rs (IdentityUseCases), outbound.rs (repositories, hasher, tokens, transaction)
  service/                  identity_service.rs
  adapters/crypto/          hasher.rs (Argon2id), token.rs (32-byte tokens, SHA-256, slug suffix)
  adapters/postgres/        mod.rs (transactor), user_repo, workspace_repo, invitation_repo, session_repo
  adapters/http/            routes, handlers, dto, extractors
  in_memory.rs              the store behind the fast tests (feature "testing")
crates/server/src/          config.rs, state.rs, static_assets.rs, main.rs (pool, migrations, wiring)
migrations/0001_identity_init.sql
ui/src/                     sign up, sign in, accept invite, workspace home with the invite panel
docs/                       architecture.md, api.md
```

## Schema

| Table | Keys and rules |
| --- | --- |
| `users` | `id` pk, `email` unique, `password_hash`, `full_name`, timestamps |
| `workspaces` | `id` pk, `slug` unique, `created_by` → users, timestamps |
| `memberships` | `id` pk, role, scope type, nullable scope id, nullable inviter; unique over (workspace, user, role, scope type, scope id) with `NULLS NOT DISTINCT` |
| `invitations` | `id` pk, `token_hash` unique, role, scope, inviter, status, `expires_at`; one pending row per (workspace, email, role, scope) |
| `sessions` | `id` pk, `user_id`, `token_hash` unique, `expires_at`; deleted on logout |

`membership_role`, `scope_type`, and `invitation_status` are Postgres enum
types. A trigger maintains `updated_at`.

## Contracts

### Endpoints

See [../api.md](../api.md) for every status and body. In one line each:
register creates the account, a workspace, the creator's membership, and a
session; login; logout deletes the session; me returns the profile and the
memberships; invitations are created, listed, and revoked by role; accept
creates the account when the email is new and needs that user's session when
it is not.

### The invitation matrix

| Caller | May invite | Scope |
| --- | --- | --- |
| developer | client | workspace |
| client | developer | workspace |
| client | property_manager | workspace or property |
| client | tenant | property only |
| property_manager | tenant | property only |
| tenant | nobody | |

A property-scoped membership covers only its own property. Errors: a
non-member gets 404 `workspace not found`, a role the caller may not invite
gets 403, a scope the role may not use gets 400.

### Sessions and secrets

A 32-byte random token, base64url; the database stores its SHA-256. Sent as
a bearer header or the `propty_session` cookie (`HttpOnly`, `SameSite=Lax`,
`Secure` when `COOKIE_SECURE` is set). Sessions and invitations last 7 days.
Passwords use Argon2id (19 MiB, 2 iterations, 1 lane), hashed off the async
runtime. A login for an unknown email runs a decoy hash.

### Accept rules

| Situation | Result |
| --- | --- |
| new email, with password and full name | 200: account, membership, session, in one transaction |
| new email without them | 400 |
| existing email, that user's session | 200 |
| existing email, no session | 401 |
| existing email, another user's session | 403 |
| token unknown, expired, revoked, or used | 404 |
| the role is already held in that scope | 409 |

### Revoke rules

The inviter or the workspace creator may revoke; anyone else gets 403, and a
non-member gets 404. Only a pending invitation can be revoked; a second call
gets 404.

## Verification on 2026-12-25

Without a database: `propty-core` 7 tests, `propty-identity` 27 unit, 8 HTTP
seam, and 3 architecture tests, `propty-server` 26 tests, 12 UI tests;
clippy with `-D warnings` and `svelte-check` are clean. Every test was
written before its implementation and failed first.

Not yet run, because the local stack was down (`POSTGRES_PASSWORD` missing
from `.env`): the 7 Postgres adapter tests, `just verify` as a whole, and
`just e2e` against the running binary. The Postgres adapter compiled against
the migration; the earlier revision of this adapter passed the same kinds of
tests before the restructure.

## Decisions

| Decision | Reason |
| --- | --- |
| One `Transaction` object carries all four repositories | A workflow that returns early rolls back every write it made; accept stays atomic while the service stays free of SQL |
| `AppError` lives in `core` with its status table; the HTTP adapter renders it through a `Rejection` wrapper | axum needs `IntoResponse` on rejections, and `core` may not import axum |
| Accept for an existing email requires that user's session | A public accept that issues a session for an existing account would let anyone with a token take the account over; this deviates from the handoff on purpose |
| The slug is the workspace name plus four random characters from the token generator | The generator owns the alphabet, so a different generator cannot collide |
| Enums cross the Postgres adapter as text | `core` stays free of sqlx derives |
| The in-memory store sits behind a `testing` feature | The HTTP seam tests run with no database |
| Listing invitations needs a role that may invite | A tenant has nothing to see there |

## Not built yet

- Property scope points at an id that no table holds yet; Slices 05 and 06
  add the table and the existence check.
- Email or message delivery; the inviter copies the link.
- Password reset, OAuth, SSO, rate limiting on login, token rotation.
- Removing a member or changing a role.
- The session cookie's `Secure` flag is a switch, not derived from the request.

## Next step

Restore `.env`, run `just verify` and `just e2e`, then Slice 02 (projects)
with the same four-part layout.
