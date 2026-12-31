# Checkpoint 02: Projects, milestones, and site updates

> Access is superseded in part by [MVP: Scoped access](mvp-scoped-access.md):
> only the workspace owner creates projects, and invited users are scoped to
> their project.

Date: 2026-12-26.
Branch: `feat/slice-02-projects`, from `main` at `2f38b9f`.
Spec: the Slice 02 handoff (projects, milestones, progress updates with
media, a read-only feed for clients). The architecture is in
[../architecture.md](../architecture.md) and the endpoints in
[../api.md](../api.md).

## Checkpoints

Each line is done when its tests pass and the step before it is done.

- [x] 1. `core` and the `projects` domain and ports. No framework import.
- [x] 2. The service over the in-memory store: the role table, the lock,
      the milestone rules, the feed order, media validation.
- [x] 3. The migration, the Postgres repositories, and the local disk
      storage.
- [x] 4. The HTTP adapter, the server wiring, `api.md`, `e2e.sh`, and the
      curl run against the real server.
- [x] 5. The UI: the project list and the project page.
- [x] 6. The browser run against the real UI and the real server.

## What exists

```
crates/core/src/            ids.rs, types.rs (+ ProjectStatus, MilestoneStatus, Money text form), error.rs (+ 413)
crates/http/src/            lib.rs: the error contract, Json and Path with Rejection, the session token. Names axum.
crates/projects/src/
  domain/                   project, milestone, progress_update, media
  ports/                    inbound.rs (ProjectsUseCases), outbound.rs (repositories, storage, access, sessions, transaction)
  service/                  projects_service.rs
  adapters/postgres/        mod.rs (transactor), project_repo, milestone_repo, update_repo, media_repo
  adapters/http/            routes, handlers, dto, extractors
  in_memory.rs              the store behind the fast tests (feature "testing")
crates/storage/src/        local.rs (LocalDisk), s3.rs (S3), shared StoragePort
crates/server/src/          config.rs (+ upload dir, storage backend), state.rs, access.rs (the identity bridge), main.rs
migrations/0002_projects_init.sql
ui/src/                     the project list and the project page
```

## Schema

| Table | Keys and rules |
| --- | --- |
| `projects` | `id` pk, `workspace_id` → workspaces (cascade), `name`, `description`, nullable `location`, `planned_budget_amount` numeric(15,2) ≥ 0, `currency` char(3), `status`, `start_date`, `target_completion_date` ≥ start, `created_by` → users, timestamps |
| `milestones` | `id` pk, `project_id` → projects (cascade), `title`, `description`, `sequence_order` ≥ 1, nullable `allocated_budget_amount` ≥ 0, nullable `target_date`, `status`, nullable `completed_at` (set iff completed), timestamps |
| `progress_updates` | `id` pk, `project_id` → projects (cascade), nullable `milestone_id` → milestones (set null), `author_user_id` → users, `title`, `body`, `recorded_at`, timestamps |
| `media_attachments` | `id` pk, `progress_update_id` → progress_updates (cascade), `storage_key` unique, `file_name`, `content_type` in the four types, `file_size_bytes` 1 to 10485760, `created_at` |

`project_status` and `milestone_status` are Postgres enum types. Indexes:
projects by `workspace_id`; milestones by `(project_id, sequence_order)`;
updates by `(project_id, recorded_at desc)`; media by `progress_update_id`.
A trigger maintains `updated_at`. Uploaded files live under `UPLOAD_DIR`
(`./data/uploads` by default), named by the attachment id, never by the
user's file name. With `STORAGE_BACKEND=s3` they live in an S3-compatible
bucket under the same key; `compose.yaml` runs RustFS on `:9000` for that.

## Contracts

### Endpoints

See [../api.md](../api.md) for every status and body. In one line each:
a developer or a client creates a project in a workspace; a developer or a
client lists the projects of a workspace and reads one; a developer or a
client changes a project and its status; a developer adds, changes,
reorders, and completes milestones; a developer posts a site update, with an
optional milestone, an optional past `recorded_at`, and up to five files in
the same request; a developer or a client reads the feed, newest first, with
a cursor; a developer uploads one photo or PDF to an update that exists, or
deletes one; a developer or a client downloads an attachment.

### Roles

The caller's roles in the workspace come from `WorkspaceAccessPort`, which
`server` fills from identity's `current_context`. One role is enough.

| Caller | Reads | Project create/edit/status | Milestones, updates, media |
| --- | --- | --- | --- |
| developer | yes | yes, while the project is open | yes, while the project is open |
| client | yes | yes, while the project is open | no: 403 |
| property manager, tenant | no: 403 | no: 403 | no: 403 |
| not a member | no: 404 `workspace not found` | no: 404 | no: 404 |

Both developers and clients can create a project and edit its details,
budget, target dates, and status. Milestones, site updates, and media stay
developer-only so the site record remains authored by the builder while a
client who owns the project can onboard them.

### The lock

A `completed` or `archived` project is a read-only record. Milestones,
updates, and media answer 409 on a write. A `PATCH` on the project answers
409 when it changes anything but `status`; a `status` change is the
explicit transition that reopens the project.

### Milestone rules

| Situation | Result |
| --- | --- |
| `sequence_order` is absent on create | the last position plus one |
| `sequence_order` is below 1 | 400 |
| `allocated_budget` has another currency than the project | 400 |
| the status becomes `completed` | `completed_at` is stamped once and kept |
| the status leaves `completed` | `completed_at` is cleared |
| the milestone is in another project | 404 `milestone not found` |
| the new order is sent with `PUT …/milestones/order` | it is the whole list, each milestone once; positions become 1, 2, 3 in one transaction |
| the order leaves one out, repeats one, or names another project's | 400, and nothing moves |

The project's currency can change only while no milestone carries a budget;
otherwise 409.

### Update rules

| Situation | Result |
| --- | --- |
| `milestone_id` is not in this project | 404 `milestone not found` |
| `recorded_at` is in the future | 400 |
| `recorded_at` is absent | now |
| the feed order | `recorded_at` descending, then `id` descending |
| `limit` is not 1 to 100 | 400; the default is 20 |
| `cursor` is not one the feed issued | 400 |

### Media rules

| Situation | Result |
| --- | --- |
| the content type is not jpeg, png, webp, or pdf | 400 |
| the bytes do not start with the signature of that type | 400 |
| the file is empty | 400 |
| the file is above 10 MiB | 413 `payload_too_large` |
| the update is in another project | 404 `progress update not found` |
| the file is one of several sent with the new update | at most five; one wrong file refuses the whole request and nothing is stored |
| the developer deletes it on an open project | 204; the row goes, then the file; the update stays |
| the download is requested without a session of this workspace | 401, 403, or 404 as the role table says |

A download carries the stored content type, `X-Content-Type-Options:
nosniff`, `Content-Security-Policy: sandbox`, and `Cache-Control: private,
no-store`. Images are `inline`; a PDF is `attachment`.

## Verification on 2026-12-27

Without a database: `propty-core` 13 tests, `propty-http` 2,
`propty-identity` 27 unit, 8 HTTP seam, and 3 architecture, `propty-projects`
41 unit (19 domain, 18 service, 4 storage), 13 HTTP seam, and 4 architecture,
`propty-server` 32, and 34 UI tests. `cargo clippy -D warnings`,
`cargo fmt --check`, and `svelte-check` are clean. Every test was written
before its implementation and failed first.

With Postgres: `propty-identity` 7 and `propty-projects` 6 adapter tests,
each on a fresh database that the sqlx harness migrates from `migrations/`.

Against the running binary: at the first cut, `just e2e` passed every check
on `:4000`. After the three additions below, `scripts/e2e.sh` passed all 54
checks against a debug build on `:4001`, and the walkthrough in
[../api.md](../api.md) steps 1 to 7 printed what it says, the one-request
post and the delete included. The release binary
(`cargo build --release -p propty-server`) started on `:4002` with
`migrations=2` and served the embedded entry page and a hashed asset with
200. Against RustFS it then passed all 54 e2e checks.

In Firefox through `agent-browser` 0.45.1 against that binary: a developer
signed up, created a project through the form, added three milestones,
completed one, posted an update linked to a milestone with a photo, and saw
the thumbnail load. A client invited from Home accepted the invitation,
signed in, and saw the list (1 of 3), the project, the milestones without
any button, and the feed with the photo; the milestone filter narrowed the
feed. Both runs showed no error notice, no page error, and no console
output. The only requests outside 2xx were the `identity/me` 401 probes
of a signed-out page load, which Slice 01 defined. A signed-out visit to a
download URL answered the 401 error body.

The three additions, in Firefox against the newer build: the developer
moved a milestone later and earlier with the page's buttons, one
`PUT …/milestones/order` each, and the order stayed after a reload; posted
an update with two files in one request, one `POST …/updates` and no
upload request, and saw the image load and the PDF linked; deleted the PDF
with one `DELETE … 204`, and the update kept its image. The client then saw
no move button, no delete button, and no post form. No error notice, no
page error, no console output; only the signed-out `identity/me` probes.

With RustFS (2026-12-29): `rustfs/rustfs:1.1.0` from `compose.yaml` was
healthy on `:9000` and `:9001` with the literal development credentials.
The `propty-projects` S3 seam tests (4, run with `TEST_S3_*`) passed: bucket
creation on connect, round trip including a 300 KB object, a missing key as
`None`, the shared key refusal, and the service uploading, downloading, and
deleting a file. `scripts/e2e.sh` passed all 54 checks against a binary
started with `STORAGE_BACKEND=s3`, and the local upload folder was never
created. A file uploaded through that server was still served with the same
bytes after a restart against the same bucket, and a delete then answered
404; the server log showed no errors. `cargo` added 58 crates for `rust-s3`
and its dependencies; OSV reported no advisory for any of them.

Audit against the handoff (2026-12-29): `PATCH /projects/{id}` now answers
with the real milestone counts (it returned 0/0 after an edit), every
reporting write by a client (or any write by a property manager or tenant)
answers 403 even when a field is invalid, the feed query is checked after
read access, and an oversized multipart on either upload route answers the
413 error body. Tests pin each one.

Client project creation fix (2026-12-30): both developers and clients can
create a project and edit its details, budget, target dates, and status.
Milestones, site updates, and media remain developer-only. Service and HTTP
role-table tests, the e2e client flow, and a client-first browser run pin
the boundary: a client with no developer in the workspace signed up, saw
New project, created a project, edited the budget and target date, changed
the status, saw no Add milestone or Post update controls, and still had
the Ledger controls.

Not run: the review by a stronger model, which this harness cannot run.

## Decisions

| Decision | Reason |
| --- | --- |
| `Money` stays in minor units; its decimal text form is parsed and printed at the HTTP boundary | No floating point reaches money, and the column type numeric(15,2) sets the ceiling |
| The magic bytes must match the declared type | A stored type is what the download sends; a mismatch would let a file be served as something it is not |
| `projects` has no dependency on `identity`; `server` implements `WorkspaceAccessPort` and `SessionResolver` over identity's inbound port | The handoff asks for it, and no crate reaches sideways |
| `crates/http` holds the error contract and the extractors, shared by the two modules | Two renderers of one error body would be a seam that can drift |
| The feed paginates by a cursor on `(recorded_at, id)` | An offset page repeats or skips rows when a backdated update lands in it |
| Requests are authorized before their fields are checked (a body that does not parse is still 400) | A property manager or tenant gets 403, a non-member gets 404, and a client is refused milestone/update/media writes before validation; a client's project create/edit is validated after authorization; a locked project answers 409 to a valid edit; the feed query is checked after read access |
| A client can create and edit the project container, but cannot report progress | A client who signs up first can set up a project and invite a developer; the developer remains the author of milestones, site updates, and media |
| Project management and reporting have separate access capabilities | Creation and project editing use one guard; milestones, updates, and media use the developer-only reporting guard |
| A property-scoped membership counts as a role in the workspace | No path creates one for a developer or a client today; the property link arrives in later slices |
| One file per upload request, and the handler reads up to the limit plus one byte | The server's body limit is the backstop; the handler's own cap is what answers 413 in the error contract |
| A multipart body that does not parse answers one fixed sentence and the parser's reason goes to the log | The client sees a sentence it can act on; the server keeps the detail |
| `recorded_at` is cut to microseconds when it is stamped | The cursor compares the stored value, and every store holds microseconds; nanoseconds made the in-memory feed skip a tied row |
| The UI shows money and dates in `en-GB` with the narrow currency sign | The text of the UI is English, and `₦` is what a reader in Lagos expects; a fixed locale keeps the tests and the display the same on every device |
| The browser loads an attachment through the session cookie | `<img>` cannot send a bearer header; the cookie that `register` and `login` set is `SameSite=Lax` and same-origin here |
| The UI uses yarn 1, and `yarn.lock` was written from the npm pins | A change of package manager must not upgrade a dependency in passing; a fresh yarn resolve would have moved 21 packages, `vite` and the two `@fontsource` fonts among them |
| `ui/.yarnrc` turns engine checks off | npm never enforced them here, and `vitest` 5.1 declares no Node 25 although its 30 tests pass on 25.9; the `ui-*` recipes must work on Node 24 and 25 |
| A reorder sends the whole order as one list | Positions are assigned in one statement, so no list can end with a gap or a duplicate; a single-milestone `PATCH` with `sequence_order` stays for small edits |
| A delete commits the row first and removes the file after | A file that then stays is an orphan that nobody can see; the other order could leave a row that points at nothing, which the feed would show as a 500 |
| The create route reads a JSON body up to 1 MiB by what it reads, not by the `Content-Length` header | The route's body limit is sized for files, and a header is the client's claim, which a chunked request does not make |
| `compose.yaml` runs RustFS with literal development credentials (`propty` / `propty-dev`) and no interpolation | The stack is for local development; the other services already hold literal values, and interpolation would fail when a variable is unset |
| The S3 adapter uses `rust-s3` with rustls only (`default-features = false`) | It can create a missing bucket, which a fresh RustFS needs; `aws-sdk-s3` is the whole Smithy stack, `object_store` 0.14 needs Rust 1.95 and cannot create a bucket, and `minio` pulls 29 dependencies including async-std, hyper, reqwest, and env_logger |
| The bucket is created without a `LocationConstraint`; a 409 means it already exists | rust-s3's helper adds `us-east-1` for a custom region, and RustFS refuses that with `InvalidLocationConstraint`; a second server start gets 409 |
| Both storage adapters call one key check before any I/O; S3 requests time out at 10 s | An S3 key is not a path, but parity keeps one storage contract; rust-s3's default timeout is 60 s |
| `StorageSettings` has a hand-written `Debug` that hides the secret key | A failed assertion must not print a credential |

## Not built yet

- Drag-and-drop in the UI; the page moves one milestone at a time with a button, and each move sends the whole order.
- More than five files with one new update; the page sends the rest one by one after the first request.
- Streaming uploads: a request holds its files, up to five of 10 MiB, in memory while it is checked.
- Orphan files: a crash between the storage write and the commit leaves one, and so does a storage that refuses a delete.
- Presigned upload or download URLs; both adapters stream the bytes through the API.
- Bucket lifecycle: the server creates its bucket at startup and never deletes or versions it.
- The RustFS console and S3 access are for local development; there is no remote object storage deployment yet.
- Property-scoped access to projects (Slices 05 and 06).
- The author's name on an update; the feed carries `author_user_id` only.
- A signed-out page load probes `identity/me` and logs a 401 in the browser's network list. The page is right; the probe is Slice 01's.

## Next step

Run the review by a stronger model on `feat/slice-02-projects`, then commit.
Slice 03 (ledger) follows with the same layout, and `propty-http` is where its
`http` adapter gets its extractors.
