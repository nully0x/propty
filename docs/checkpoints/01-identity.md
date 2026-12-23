# Checkpoint 01: Identity API

Date: 2026-12-23.
Branch: `feat/identity-api`, from `main` at `5c4fcdb`.
Plan: API first; the UI is not touched.

## What exists

```
migrations/0001_identity.sql        users, workspaces, memberships, invitations, sessions
crates/identity/src/lib.rs          router(): auth, workspaces, invitations under /api/v1/identity
crates/identity/src/auth.rs         register, login, me, logout, revoke-all; CurrentUser; hashing, tokens
crates/identity/src/workspaces.rs   create, list, members; Role; the member and developer checks
crates/identity/src/invitations.rs  create, list, accept, revoke
crates/identity/tests/api.rs        the seam tests, one per decision table
crates/core/src/extract.rs          Json<T> and Path<T> whose rejections keep the error contract
scripts/e2e.sh                      an identity flow after the routing checks
```

New dependencies: argon2 0.6, axum-extra 0.12 (cookie, with-rejection),
base64 0.22, chrono 0.4, rand 0.10, sha2 0.11, uuid 1. sqlx gained the
`uuid` and `chrono` features.

## Schema

| Table | Keys and rules |
| --- | --- |
| `users` | `id` pk; `email` unique; `password_hash`; `full_name`; `created_at`, `updated_at` |
| `workspaces` | `id` pk; `slug` unique; `created_by` → users; timestamps |
| `memberships` | pk (`workspace_id`, `user_id`); `role`; cascades on delete |
| `invitations` | `id` pk; `token_hash` unique; `status`; one pending row per (`workspace_id`, `email`) |
| `sessions` | `id` pk; `token_hash` unique; `expires_at`; `revoked_at`; index on `user_id` |

`membership_role` and `invitation_status` are Postgres enum types. A trigger
maintains `updated_at` on `users` and `workspaces`.

## Contracts

### Endpoints

| Method | Path under `/api/v1/identity` | Access | Result |
| --- | --- | --- | --- |
| POST | `auth/register` | open | 201 + session; 409 `email already in use` |
| POST | `auth/login` | open | 200 + session; 401 `invalid email or password` |
| GET | `auth/me` | session | 200 user |
| POST | `auth/logout` | session | 204 |
| DELETE | `auth/sessions` | session | 204 |
| GET | `workspaces` | session | 200, each with the caller's role |
| POST | `workspaces` | session | 201; 409 `slug already in use` |
| GET | `workspaces/{id}/members` | member | 200 |
| GET | `workspaces/{id}/invitations` | developer | 200, pending |
| POST | `workspaces/{id}/invitations` | developer | 201 + raw token; 409 `already a member` or `invitation already pending` |
| POST | `invitations/accept` | invited user | 200; 403 other email; 404 unknown, expired, revoked, used; 409 already a member |
| DELETE | `invitations/{id}` | developer | 204; 404 when not pending |

### Sessions

- The token is 32 random bytes in base64url, 43 characters. The database
  stores its SHA-256, never the token.
- A request carries it as `Authorization: Bearer <token>` or in the
  `propty_session` cookie. `register` and `login` set the cookie with
  `HttpOnly`, `SameSite=Lax`, `Path=/`, and a 7 day `Max-Age`.
- A session is valid for 7 days, until it is revoked, or until it is logged
  out. A missing, malformed, unknown, revoked, or expired token is 401
  `authentication required`, on every protected route, with no difference
  between the cases.
- Logout and revoke-all answer 204 and clear the cookie.

### Passwords

Argon2id, 19 MiB, 2 iterations, 1 lane, from the OWASP recommendations.
Length 8 to 256 characters. Hashing runs off the async runtime. A login for
an unknown email verifies against a decoy hash, so it costs the same as a
wrong password.

### Roles

| Route | developer | client | property_manager | tenant | non-member |
| --- | --- | --- | --- | --- | --- |
| `GET …/members` | 200 | 200 | 200 | 200 | 404 |
| `GET …/invitations` | 200 | 403 | 403 | 403 | 404 |
| `POST …/invitations` | 201 | 403 | 403 | 403 | 404 |
| `DELETE /invitations/{id}` | 204 | 403 | 403 | 403 | 404 |

The creator of a workspace becomes a `developer`. A non-member gets 404
`workspace not found`, which hides the workspace.

### Validation

| Field | Rule | Message names |
| --- | --- | --- |
| `email` | trimmed, lowercased, 3 to 254 characters, `local@domain.tld`, no whitespace | `email` |
| `password` | 8 to 256 characters | `password` |
| `full_name` | trimmed, 1 to 100 characters | `full_name` |
| workspace `name` | trimmed, 1 to 100 characters | `name` |
| workspace `slug` | 3 to 32 characters, `a-z0-9` groups joined by single hyphens | `slug` |

A body that does not parse, or that lacks a field, is 400 `bad_request` with
the parser's message. A path argument that is not a UUID is 404 `route not
found`.

## Verification on 2026-12-23

- `just verify`: fmt and clippy clean with `-D warnings`; 45 Rust tests pass
  (`propty-core` 5, `propty-identity` 7 unit and 8 seam, `propty-server` 25);
  `svelte-check` clean; vitest 8.
- Every test was written before its implementation. Red: 7 unit tests and 8
  seam tests failed against stubs and an empty router.
- The seam tests run through the router, the extractors, and a fresh database
  per test, created and migrated by `#[sqlx::test]` on the compose server.
- `just e2e` against a running server: 27 checks pass, twice in a row. The
  identity flow covers register, me, a wrong password, a workspace, an
  invitation, an accept, the member list, a client refused, a used invitation,
  and logout.
- Server startup applied migration 1 to the compose database.

## Decisions

| Decision | Reason |
| --- | --- |
| `Json<T>` and `Path<T>` are wrapper structs in `propty-core` | A type alias of `WithRejection` cannot be destructured as `Json(x)`, and the wrappers also serve as responses |
| `AppError::InvalidCredentials` was added | Login needs a 401 with its own message; the code stays `unauthorized` |
| SQL strings are literals | sqlx 0.9 rejects SQL built with `format!`, even from a constant |
| `just test` runs with `--no-fail-fast` | One failing crate must not hide another |
| The sqlx harness creates a database per test | The dev database is never touched, and tests cannot affect each other |
| Every e2e run registers `e2e-<timestamp>@example.com` users | The API has no account deletion; the rows stay in the target database |
| A used invitation cannot be revoked (404) | Only a pending invitation has an effect to undo |

## Not built yet

- The `Secure` cookie flag. It needs a production setting behind TLS.
- Email delivery. The inviter receives the raw token in the response.
- Removing a member, changing a role, password reset, token rotation, and
  rate limiting on `login`.
- Account deletion. `workspaces.created_by` has no cascade on purpose.
- Any UI for these routes.

## Next step

Connect the UI to these routes, or start Slice 02 (projects) on top of the
workspace and role model.
