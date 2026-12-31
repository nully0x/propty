# API

Base URL: `http://127.0.0.1:4000/api/v1`. Every body is JSON. Every error
has the shape `{"error":{"code":"…","message":"…"}}`; a 500 always says
`internal server error` and logs the cause.

## Start it

```bash
just stack-up     # Postgres on :5333, Redis on :6380
just dev          # the server on :4000; migrations run before it listens
```

`just dev` reads `DATABASE_URL` from `.env`. Without a stack, run
`just setup` once after removing an old `.env`.

## Health

| Method | Path | Result |
| --- | --- | --- |
| GET | `/health` | 200 `{"status":"ok"}` |

## Identity

Every path below is under `/identity`. A session is a token you send as
`Authorization: Bearer <token>` or hold in the `propty_session` cookie that
`register` and `login` set. Sessions last 7 days.

| Method | Path | Access | Success |
| --- | --- | --- | --- |
| POST | `/register` | open | 201, a session |
| POST | `/login` | open | 200, a session |
| POST | `/invitations/accept` | open, with rules below | 200, a session |
| POST | `/logout` | session | 204 |
| GET | `/me` | session | 200, profile and memberships |
| POST | `/workspaces/{workspace_id}/invitations` | member who may invite | 201, invitation with the raw token |
| GET | `/workspaces/{workspace_id}/invitations` | member who may invite | 200, pending invitations |
| POST | `/workspaces/{workspace_id}/invitations/{invitation_id}/revoke` | inviter or workspace creator | 204 |

### Shapes

A session:

```json
{
  "token": "43 url-safe characters, shown once",
  "expires_at": "2027-01-01T09:00:00Z",
  "user": { "id": "uuid", "email": "ada@example.com", "full_name": "Ada", "created_at": "…" },
  "memberships": [
    {
      "id": "uuid",
      "workspace_id": "uuid",
      "workspace_name": "Acme Homes",
      "workspace_slug": "acme-homes-a1b2",
      "workspace_owner_role": "developer",
      "role": "workspace_admin",
      "scope_type": "workspace",
      "scope_id": null
    }
  ]
}
```

An invitation:

```json
{
  "id": "uuid",
  "workspace_id": "uuid",
  "email": "new@example.com",
  "role": "client",
  "scope_type": "project",
  "scope_id": "uuid",
  "status": "pending",
  "expires_at": "…",
  "invited_by": "uuid",
  "created_at": "…",
  "token": "only in the 201 that creates it"
}
```

Roles are `workspace_admin`, `developer`, `client`,
`property_manager`, and `tenant`. Scope types are `workspace`, `project`, and
`asset`. Only the workspace owner holds `workspace_admin` at workspace scope.
Every operational role is scoped to a resource: `developer` to a project,
`client` to a project or asset, and `property_manager`/`tenant` to an asset.
`scope_id` is required for project and asset scopes and absent for workspace
scope.

### Register

```bash
curl -i -X POST localhost:4000/api/v1/identity/register \
  -H 'content-type: application/json' -d '{
    "email": "ada@example.com",
    "password": "correct horse battery staple",
    "full_name": "Ada",
    "workspace_name": "Acme Homes",
    "starting_role": "developer"
  }'
```

Creates the account, one personal workspace where the creator is the
`workspace_admin`, and a session. `starting_role` is `developer` or
`client`; it is stored as the workspace's `owner_role`, which the owner
uses on projects in their workspace. Invited users get project- or
asset-scoped memberships instead of workspace memberships.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created |
| 400 | `bad_request` | a field is invalid; the message names the field |
| 409 | `conflict` | the email is in use |

### Login

```bash
curl -i -X POST localhost:4000/api/v1/identity/login \
  -H 'content-type: application/json' \
  -d '{"email":"ada@example.com","password":"correct horse battery staple"}'
```

| Status | Code | When |
| --- | --- | --- |
| 200 | | a session |
| 401 | `unauthorized` | wrong email or wrong password; the answer is the same |

### Me

```bash
curl -H 'authorization: Bearer $TOKEN' localhost:4000/api/v1/identity/me
```

200 `{"user":{…},"memberships":[…]}`. 401 `unauthorized` when the token is
missing, unknown, expired, or logged out.

### Logout

```bash
curl -i -X POST -H 'authorization: Bearer $TOKEN' localhost:4000/api/v1/identity/logout
```

204 and a cleared cookie. The token is dead from then on.

### Create an invitation

```bash
curl -i -X POST -H 'authorization: Bearer $OWNER' \
  localhost:4000/api/v1/identity/workspaces/$WORKSPACE/invitations \
  -H 'content-type: application/json' \
  -d '{"email":"new@example.com","role":"client","scope_type":"project","scope_id":"<project uuid>"}'
```

Operational invitations always name a project or asset in the owner's
workspace. Project scopes are checked against the workspace's projects; an
unknown project answers 404 `project not found`. Asset scopes are carried
until the asset directory arrives in Slice 05.

Who may invite whom, by the caller's role and scope:

| Caller | May invite | Scope |
| --- | --- | --- |
| workspace_admin (workspace owner) | developer, client, property_manager, tenant | developer → project; client → project or asset; property_manager/tenant → asset |
| developer (project P) | client | project P |
| client (project P) | developer | project P |
| client (asset A) | property_manager, tenant | asset A |
| property_manager (asset A) | tenant | asset A |
| tenant | nobody | |

A workspace owner covers every scope in their workspace; a project or asset
membership covers only that exact resource. Nobody can invite another
`workspace_admin`; there is one owner-admin per personal workspace.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created; the response carries the raw `token` once |
| 400 | `bad_request` | the role may not use that scope, or a field is invalid |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | the caller's role may not invite that role or scope |
| 404 | `not_found` | the caller is not a member of the workspace, or the project/asset does not exist |
| 409 | `conflict` | the invitee already holds that role there, or the same invitation is pending |

### List pending invitations

```bash
curl -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/identity/workspaces/$WORKSPACE/invitations
```

200 with an array of pending invitations (no tokens). The workspace owner
sees every pending invitation in the workspace; a scoped member sees the
pending invitations for their exact project or asset scope. 403 for a
member who may not invite, 404 for a non-member.

### Revoke an invitation

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/identity/workspaces/$WORKSPACE/invitations/$INVITATION/revoke
```

| Status | Code | When |
| --- | --- | --- |
| 204 | | revoked |
| 403 | `forbidden` | the caller is neither the inviter nor the workspace creator |
| 404 | `not_found` | not pending any more, or the caller is not a member |

### Accept an invitation

The token comes from the link `/accept?token=…` that the inviter shares.

```bash
curl -i -X POST localhost:4000/api/v1/identity/invitations/accept \
  -H 'content-type: application/json' \
  -d '{"token":"…","password":"correct horse battery staple","full_name":"New Person"}'
```

- The invitation's email has no account yet: `password` and `full_name` are
  required. The account, the membership, and a session are created in one
  transaction.
- The email already has an account: send that user's session. The session's
  email must equal the invitation's email.

| Status | Code | When |
| --- | --- | --- |
| 200 | | accepted; a session |
| 400 | `bad_request` | a new account without a password or a full name |
| 401 | `unauthorized` | an existing account was sent no session |
| 403 | `forbidden` | the session belongs to another user |
| 404 | `not_found` | the token is unknown, expired, revoked, or already used |
| 409 | `conflict` | the user already holds that role in that scope |

## Projects

Every path below is under `/projects` and needs a session. The caller's
workspace ownership and scoped memberships decide access:

| Caller | List / read | Create project | Edit details / status | Milestones, updates, media |
| --- | --- | --- | --- | --- |
| workspace owner (`workspace_admin`, `owner_role` developer or client) | all projects in their workspace | yes | yes, while open | yes if `owner_role` is developer; no: 403 if client |
| project developer (project scope) | invited project only | no: 403 | yes, while open | yes, while open |
| project client (project scope) | invited project only | no: 403 | yes, while open | no: 403 |
| asset-scoped roles | no: 403 | no: 403 | no: 403 | no: 403 |
| member scoped to another project | 403 for the other project | 403 | 403 | 403 |
| not a member | 404 `workspace not found` | 404 | 404 | 404 |

A workspace owner operates as their `owner_role` on projects in their
personal workspace. Invited users only reach the projects or assets named
on their membership; `list_projects` filters to those projects.

| Method | Path | Result |
| --- | --- | --- |
| POST | `/workspaces/{workspace_id}` | 201, a project |
| GET | `/workspaces/{workspace_id}` | 200, the projects of the workspace |
| GET | `/{project_id}` | 200, a project with its milestone counts |
| PATCH | `/{project_id}` | 200, the project after the change |
| POST | `/{project_id}/milestones` | 201, a milestone |
| GET | `/{project_id}/milestones` | 200, the milestones in order |
| PATCH | `/{project_id}/milestones/{milestone_id}` | 200, the milestone after the change |
| PUT | `/{project_id}/milestones/order` | 200, the milestones in their new order |
| POST | `/{project_id}/updates` | 201, a progress update |
| GET | `/{project_id}/updates?milestone_id=&limit=&cursor=` | 200, one page of the feed |
| POST | `/{project_id}/updates/{update_id}/media` | 201, an attachment |
| GET | `/media/{media_id}/download` | 200, the file |
| DELETE | `/media/{media_id}` | 204 |

A body that does not parse is 400 for every caller. For a body that parses, a
write is authorized before its fields are checked: a caller outside the
project scope gets 403 and a non-member gets 404, whatever the fields hold.
A project client gets 403 on milestone, update, and media writes before
validation, while project creation requires the workspace owner. The feed's
`limit` and `cursor` are checked after the caller's read access.

### Shapes

Money is a decimal string with two fraction digits, such as
`"1250000.00"`, with a supported two-decimal ISO 4217 `currency`:
`NGN`, `USD`, `GBP`, `EUR`, `GHS`, `KES`, or `ZAR`. Dates are `YYYY-MM-DD`.
Timestamps are RFC 3339.

A project:

```json
{
  "id": "uuid",
  "workspace_id": "uuid",
  "name": "Lekki Villa",
  "description": "A duplex",
  "location": "Plot 7, Lekki",
  "planned_budget": "1250000.00",
  "currency": "NGN",
  "status": "planning",
  "start_date": "2026-01-15",
  "target_completion_date": "2026-12-15",
  "created_by": "uuid",
  "created_at": "…",
  "updated_at": "…",
  "milestones_total": 3,
  "milestones_completed": 1
}
```

Statuses are `planning`, `in_progress`, `on_hold`, `completed`, and
`archived`. A create answers with both counts at 0; read the project again
for the counts after a change.

A milestone:

```json
{
  "id": "uuid",
  "project_id": "uuid",
  "title": "Foundation",
  "description": "",
  "sequence_order": 1,
  "allocated_budget": "25000.00",
  "target_date": "2026-06-15",
  "status": "not_started",
  "completed_at": null,
  "created_at": "…",
  "updated_at": "…"
}
```

Milestone statuses are `not_started`, `in_progress`, and `completed`.
`allocated_budget` is in the currency of the project.

A progress update, as the feed lists it:

```json
{
  "id": "uuid",
  "project_id": "uuid",
  "milestone_id": null,
  "author_user_id": "uuid",
  "title": "Week 4",
  "body": "Poured the foundation.",
  "recorded_at": "2026-03-01T09:00:00Z",
  "created_at": "…",
  "media": [
    {
      "id": "uuid",
      "progress_update_id": "uuid",
      "file_name": "site.png",
      "content_type": "image/png",
      "file_size_bytes": 70,
      "created_at": "…",
      "download_url": "/api/v1/projects/media/…/download"
    }
  ]
}
```

A page of the feed:

```json
{ "items": [ … ], "next_cursor": "…" }
```

`next_cursor` is `null` on the last page. Send it back as `cursor` to get
the page that follows. Do not build a cursor.

### Create a project

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/workspaces/$WORKSPACE \
  -H 'content-type: application/json' \
  -d '{"name":"Lekki Villa","description":"A duplex","location":"Plot 7, Lekki",
       "planned_budget":"1250000.00","currency":"NGN",
       "start_date":"2026-01-15","target_completion_date":"2026-12-15"}'
```

`description` and `location` are optional. `currency` must be
one of `NGN`, `USD`, `GBP`, `EUR`, `GHS`, `KES`, or `ZAR`. The project
starts in `planning`, and its currency cannot change after creation.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created |
| 400 | `bad_request` | a field is invalid; the message names the field |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | the caller is not the workspace owner |
| 404 | `not_found` | the caller is not a member of the workspace |

### List the projects of a workspace

```bash
curl -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/workspaces/$WORKSPACE
```

200 with an array of projects, oldest first. 403 for a property manager or
a tenant, 404 for a non-member.

### Read a project

```bash
curl -H 'authorization: Bearer $DEV' localhost:4000/api/v1/projects/$PROJECT
```

200 with the project and its milestone counts. 404 when the project does
not exist or the caller is not a member of its workspace.

### Change a project

```bash
curl -i -X PATCH -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT \
  -H 'content-type: application/json' -d '{"status":"in_progress"}'
```

Send only the fields that change: `name`, `description`, `location`
(`null` clears it), `planned_budget`, `start_date`,
`target_completion_date`, `status`. `currency` is immutable after creation;
sending the current code is a no-op, and a different code answers 400
`bad_request`.

| Status | Code | When |
| --- | --- | --- |
| 200 | | changed |
| 400 | `bad_request` | a field is invalid, the currency differs from the project currency, or `target_completion_date` is before `start_date` after the change |
| 403 | `forbidden` | the caller is not a developer |
| 404 | `not_found` | no such project, or the caller is not a member |
| 409 | `conflict` | the project is `completed` or `archived` and the request changes more than `status` |

### Add a milestone

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT/milestones \
  -H 'content-type: application/json' \
  -d '{"title":"Foundation","allocated_budget":"25000","target_date":"2026-06-15"}'
```

`sequence_order` is optional: without it the milestone takes the position
after the last one. `allocated_budget` is in the currency of the project.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created as `not_started` |
| 400 | `bad_request` | `title` is blank or over 120 characters, `sequence_order` is below 1, or `allocated_budget` is negative or not a decimal |
| 403 | `forbidden` | the caller is not a developer |
| 404 | `not_found` | no such project, or the caller is not a member |
| 409 | `conflict` | the project is `completed` or `archived` |

### List the milestones

```bash
curl -H 'authorization: Bearer $DEV' localhost:4000/api/v1/projects/$PROJECT/milestones
```

200 with the milestones by `sequence_order`, oldest first within a
position.

### Change a milestone

```bash
curl -i -X PATCH -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT/milestones/$MILESTONE \
  -H 'content-type: application/json' -d '{"status":"completed"}'
```

Send only the fields that change: `title`, `description`, `sequence_order`,
`allocated_budget` (`null` clears it), `target_date` (`null` clears it),
`status`. A change to `completed` stamps `completed_at`; a change away from
`completed` clears it.

| Status | Code | When |
| --- | --- | --- |
| 200 | | changed |
| 400 | `bad_request` | a field is invalid |
| 403 | `forbidden` | the caller is not a developer on that project |
| 404 | `not_found` | no such project, the caller is not a member, or the milestone is in another project |
| 409 | `conflict` | the project is `completed` or `archived` |

### Reorder the milestones

```bash
curl -i -X PUT -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT/milestones/order \
  -H 'content-type: application/json' \
  -d '{"milestone_ids":["<id of the milestone that goes first>","<second>","<third>"]}'
```

The body is the whole list: every milestone of the project, once, in its
new order. The positions become 1, 2, 3 … in one transaction.

| Status | Code | When |
| --- | --- | --- |
| 200 | | the milestones in their new order |
| 400 | `bad_request` | the list leaves one out, repeats one, or names a milestone of another project |
| 403 | `forbidden` | the caller is not a developer |
| 404 | `not_found` | no such project, or the caller is not a member |
| 409 | `conflict` | the project is `completed` or `archived` |

### Post a progress update

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT/updates \
  -H 'content-type: application/json' \
  -d '{"title":"Week 4","body":"Poured the foundation.","milestone_id":"…","recorded_at":"2026-03-01T09:00:00Z"}'
```

`milestone_id` and `recorded_at` are optional. Without `recorded_at` the
update is stamped now. A `recorded_at` in the past backdates a site visit;
one in the future is refused.

To store files with the update, send the same path as `multipart/form-data`:
one part named `update` with the JSON above as its body and the type
`application/json`, then up to five parts named `file`:

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT/updates \
  -F 'update={"title":"Week 4","body":"Poured the foundation."};type=application/json' \
  -F 'file=@site.png;type=image/png' -F 'file=@plan.pdf;type=application/pdf'
```

The files follow the rules under [Upload a photo or a document](#upload-a-photo-or-a-document).
The update and its files are stored in one transaction: one wrong file
refuses the whole request, and nothing is stored. The 201 carries the
update with its `media`.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created, with its files |
| 400 | `bad_request` | `title` is blank or over 160 characters, `body` is blank or over 10000 characters, `recorded_at` is in the future, a file is refused, there are more than five files, or the multipart body is not one `update` part and `file` parts |
| 403 | `forbidden` | the caller is not a developer |
| 404 | `not_found` | no such project, the caller is not a member, or the milestone is in another project |
| 409 | `conflict` | the project is `completed` or `archived` |
| 413 | `payload_too_large` | a file is over 10 MiB, or the JSON body is over 1 MiB |

### Read the feed

```bash
curl -H 'authorization: Bearer $DEV' \
  'localhost:4000/api/v1/projects/$PROJECT/updates?milestone_id=…&limit=20&cursor=…'
```

The feed is newest first: `recorded_at` descending, then `id` descending.
`limit` is 1 to 100 and 20 by default. `milestone_id` keeps only the
updates of one milestone. `cursor` is the `next_cursor` of the page
before.

| Status | Code | When |
| --- | --- | --- |
| 200 | | one page |
| 400 | `bad_request` | `limit` is out of range or `cursor` was not issued by the feed |
| 403 | `forbidden` | the caller is a property manager or a tenant |
| 404 | `not_found` | no such project, the caller is not a member, or the milestone is in another project |

### Upload a photo or a document

Use this to add a file to an update that exists. To store files with a new
update, send them in the request that creates it (see
[Post a progress update](#post-a-progress-update)).

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/$PROJECT/updates/$UPDATE/media \
  -F 'file=@site.png;type=image/png'
```

The body is `multipart/form-data` with one part named `file`. The part's
content type must be `image/jpeg`, `image/png`, `image/webp`, or
`application/pdf`, and the bytes must start with the signature of that
type. The file must be 1 byte to 10 MiB. The stored name is the base name
of the part's file name, without control characters.

| Status | Code | When |
| --- | --- | --- |
| 201 | | stored; the response has the attachment with its `download_url` |
| 400 | `bad_request` | the type is not allowed, the bytes do not match the type, the file is empty, or the body is not one file part |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | the caller is not a developer on that project |
| 404 | `not_found` | no such project, the caller is not a member, or the update is in another project |
| 409 | `conflict` | the project is `completed` or `archived` |
| 413 | `payload_too_large` | the file is over 10 MiB |

### Download an attachment

```bash
curl -i -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/projects/media/$MEDIA/download -o site.png
```

200 with the stored bytes. The response carries the stored content type,
`X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src
'none'; sandbox`, and `Cache-Control: private, no-store`. An image is
`Content-Disposition: inline`; a PDF is `attachment`. The file name in
that header is ASCII; the name in the feed keeps its accents.

403 for a property manager or a tenant; 404 when the attachment does not
exist or the caller is not a member of its workspace.
### Delete an attachment

```bash
curl -i -X DELETE -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/projects/media/$MEDIA
```

204 and no body. The update stays; the feed no longer lists the file.

| Status | Code | When |
| --- | --- | --- |
| 204 | | deleted |
| 403 | `forbidden` | the caller is not a developer |
| 404 | `not_found` | no such attachment, or the caller is not a member of its workspace |
| 409 | `conflict` | the project is `completed` or `archived` |


## Ledger

Every path below is under `/ledger` and needs a session. A caller must hold
`developer` or `client` scoped to the transaction's project, or own the
workspace with a developer/client `owner_role`. A member without the
project scope gets 403, and a non-member gets 404 `workspace not found`.
Ledger checks project scope, not workspace membership alone.

The ledger is maker-checker: the creator of an entry never verifies or
disputes it. The counterparty is the opposite role: a client-created entry is
acted on by a developer, and a developer-created entry by a client.

| Method | Path | Result |
| --- | --- | --- |
| POST | `/projects/{project_id}/transactions` | 201, a pending transaction (JSON or multipart with a proof) |
| GET | `/projects/{project_id}/transactions?status=&milestone_id=&direction=&limit=&cursor=` | 200, one page of the project ledger |
| GET | `/transactions/{transaction_id}` | 200, the transaction with its event timeline |
| POST | `/transactions/{transaction_id}/verify` | 200, the verified transaction |
| POST | `/transactions/{transaction_id}/dispute` | 200, the disputed transaction |
| PATCH | `/transactions/{transaction_id}/resubmit` | 200, the pending transaction (JSON or multipart with a new proof) |
| POST | `/transactions/{transaction_id}/void` | 200, the voided transaction |
| GET | `/transactions/{transaction_id}/proof` | 200, the proof file |

A body that does not parse is 400 for every caller. For a body that parses, a
request is authorized before its fields are checked. Invalid state
transitions, maker-checker violations, and creator-only actions answer 409
`conflict`.

### State machine

| From | Action | Actor | To |
| --- | --- | --- | --- |
| pending | verify | counterparty, not the creator | verified (terminal; stamps acknowledgement) |
| pending | dispute | counterparty, not the creator | disputed (non-empty reason) |
| pending | void | the creator | voided (terminal) |
| disputed | resubmit | the creator | pending (clears dispute and acknowledgement) |
| verified, voided | any action | anyone | 409 `conflict` |

### Shapes

A transaction:

```json
{
  "id": "uuid",
  "workspace_id": "uuid",
  "scope_type": "project",
  "scope_id": "uuid",
  "milestone_id": "uuid or null",
  "amount": "500000.00",
  "currency": "NGN",
  "direction": "payment_in",
  "payment_reference": "BANK-REF-1",
  "description": "First bank transfer",
  "paid_at": "2026-03-01",
  "proof": {
    "file_name": "receipt.png",
    "content_type": "image/png",
    "file_size_bytes": 70,
    "download_url": "/api/v1/ledger/transactions/uuid/proof"
  },
  "status": "pending",
  "created_by_user_id": "uuid",
  "created_by_role": "client",
  "acknowledged_by_user_id": null,
  "acknowledged_by_role": null,
  "acknowledged_at": null,
  "dispute_reason": null,
  "created_at": "…",
  "updated_at": "…"
}
```

`proof` is `null` when no receipt was sent. Statuses are `pending`,
`verified`, `disputed`, and `voided`. Directions are `payment_in`,
`expense_out`, and `rent_payment` (reserved for Slice 06). Money is a decimal
string with two fraction digits, like Projects.

A transaction detail adds the event timeline:

```json
{
  "...the transaction fields...": "…",
  "events": [
    {
      "id": "uuid",
      "transaction_id": "uuid",
      "event_type": "created",
      "actor_user_id": "uuid",
      "actor_role": "client",
      "note": null,
      "created_at": "…"
    }
  ]
}
```

Event types are `created`, `verified`, `disputed`, `resubmitted`, and
`voided`, oldest first. A page of the ledger is
`{"items":[ … ],"next_cursor":"…"}`, newest first (`created_at` descending,
then `id` descending). `next_cursor` is `null` on the last page. `limit` is
1 to 100 and 20 by default.

### Log a transaction

Send JSON when there is no receipt:

```bash
curl -i -X POST -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/projects/$PROJECT/transactions \
  -H 'content-type: application/json' \
  -d '{"amount":"500000.00","currency":"NGN","direction":"payment_in",
       "payment_reference":"BANK-REF-1","description":"First transfer",
       "paid_at":"2026-03-01","milestone_id":"…"}'
```

Send `multipart/form-data` to attach a receipt: one part named `transaction`
with the JSON above and type `application/json`, and one optional part named
`proof` with a file name and content type:

```bash
curl -i -X POST -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/projects/$PROJECT/transactions \
  -F 'transaction={"amount":"500000.00","currency":"NGN","direction":"payment_in",
       "payment_reference":"BANK-REF-1","description":"First transfer",
       "paid_at":"2026-03-01"};type=application/json' \
  -F 'proof=@receipt.png;type=image/png'
```

`milestone_id` and `description` are optional. `currency` must be one of
`NGN`, `USD`, `GBP`, `EUR`, `GHS`, `KES`, or `ZAR`, and is checked against the
project currency in the rollup. `milestone_id` must belong to the project. The proof content type must be `image/jpeg`, `image/png`,
`image/webp`, or `application/pdf`; the bytes must carry its signature; the
file must be 1 byte to 10 MiB. The stored name is the base name of the file
name in the part.

| Status | Code | When |
| --- | --- | --- |
| 201 | | stored as `pending`; a `created` event is written |
| 400 | `bad_request` | a field is invalid, the proof type/signature is wrong, the proof is empty, or the multipart body is wrong |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the project or milestone is missing, or the caller is not a member |
| 409 | `conflict` | the caller/role cannot hold a ledger entry |
| 413 | `payload_too_large` | the proof is above 10 MiB, or the JSON body is above 1 MiB |

### List the project ledger

```bash
curl -H 'authorization: Bearer $CLIENT' \
  'localhost:4000/api/v1/ledger/projects/$PROJECT/transactions?status=pending&direction=payment_in&limit=20'
```

`status`, `milestone_id`, and `direction` filter. `limit` is 1 to 100. Send
the last page's `next_cursor` as `cursor` to read the next page.

| Status | Code | When |
| --- | --- | --- |
| 200 | | one page |
| 400 | `bad_request` | a filter value, `limit`, or `cursor` is invalid |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the project or milestone is missing, or the caller is not a member |

### Read one transaction

```bash
curl -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/transactions/$TRANSACTION
```

200 with the transaction and its `events`. 403 for a property manager or
tenant; 404 when the entry is missing or the caller is not a member.

### Verify a pending entry

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/ledger/transactions/$TRANSACTION/verify
```

The counterparty confirms receipt of the payment. The entry becomes
`verified`, `acknowledged_by_user_id`, `acknowledged_by_role`, and
`acknowledged_at` are stamped, and a `verified` event is written. The entry
is locked forever: no edit, delete, or status change is allowed.

| Status | Code | When |
| --- | --- | --- |
| 200 | | verified |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the entry is missing or the caller is not a member |
| 409 | `conflict` | the creator tries to verify, the caller is not the counterparty, or the entry is not pending |

### Dispute a pending entry

```bash
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/ledger/transactions/$TRANSACTION/dispute \
  -H 'content-type: application/json' -d '{"reason":"wrong bank reference"}'
```

The counterparty rejects the entry. `reason` (also accepted as
`dispute_reason`) must not be blank. The entry becomes `disputed` and the
reason is kept on the entry and on the `disputed` event.

| Status | Code | When |
| --- | --- | --- |
| 200 | | disputed |
| 400 | `bad_request` | the reason is missing or blank, or the body is wrong |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the entry is missing or the caller is not a member |
| 409 | `conflict` | the creator tries to dispute, the caller is not the counterparty, or the entry is not pending |

### Resubmit a disputed entry

The creator amends the amount, payment reference, description, `paid_at`,
and/or proof, then moves the entry back to `pending`. Send only the fields
that change as JSON:

```bash
curl -i -X PATCH -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/transactions/$TRANSACTION/resubmit \
  -H 'content-type: application/json' \
  -d '{"amount":"650000.00","payment_reference":"BANK-REF-2","paid_at":"2026-03-02"}'
```

Or send `multipart/form-data` with one part named `resubmit` (the same JSON)
and one optional part named `proof` to replace the receipt. Without a new
proof the existing receipt stays. `dispute_reason` and acknowledgement are
cleared, a `resubmitted` event is written, and the entry is `pending` again.

| Status | Code | When |
| --- | --- | --- |
| 200 | | pending again |
| 400 | `bad_request` | a field or proof is invalid, or the body is wrong |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the entry is missing or the caller is not a member |
| 409 | `conflict` | the caller is not the creator or the entry is not disputed |
| 413 | `payload_too_large` | a proof is above 10 MiB, or the JSON body is above 1 MiB |

### Void a pending entry

```bash
curl -i -X POST -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/transactions/$TRANSACTION/void
```

Only the creator can cancel an unacknowledged pending entry made in error.
The entry becomes `voided` (terminal) and a `voided` event is written.

| Status | Code | When |
| --- | --- | --- |
| 200 | | voided |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the entry is missing or the caller is not a member |
| 409 | `conflict` | the caller is not the creator or the entry is not pending |

### Download a proof

```bash
curl -i -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/transactions/$TRANSACTION/proof -o receipt.png
```

200 with the stored bytes. The response carries the stored content type,
`X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src
'none'; sandbox`, and `Cache-Control: private, no-store`. An image is
`Content-Disposition: inline`; a PDF is `attachment`; the header file name
is ASCII while the feed keeps accents.

| Status | Code | When |
| --- | --- | --- |
| 200 | | the file |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the entry or proof is missing, or the caller is not a member |

### Budget summary

```bash
curl -H 'authorization: Bearer $CLIENT' \
  localhost:4000/api/v1/ledger/projects/$PROJECT/summary
```

200 with the live rollup of the project's ledger. Only `verified` entries
reduce `remaining_budget` and count toward `verified_paid`; `pending` and
`disputed` appear separately; `voided` is excluded from all sums but counted.
A mismatch between a transaction's currency and the project currency answers
409 `conflict`.

```json
{
  "currency": "NGN",
  "planned_budget": "1000000.00",
  "verified_paid": "650000.00",
  "pending_amount": "0.00",
  "disputed_amount": "0.00",
  "remaining_budget": "350000.00",
  "percent_funded": 65.0,
  "verified_count": 1,
  "pending_count": 0,
  "disputed_count": 0,
  "voided_count": 0,
  "milestones": [
    {
      "milestone_id": "uuid",
      "title": "Foundation",
      "sequence_order": 1,
      "allocated_budget": "500000.00",
      "verified_paid": "650000.00",
      "pending_amount": "0.00",
      "disputed_amount": "0.00",
      "remaining_budget": "-150000.00"
    }
  ]
}
```

`allocated_budget` and `remaining_budget` are `null` when the milestone has
no allocated budget. `percent_funded` is 0 when the planned budget is zero.
`remaining_budget` can be negative on overrun. All amounts are decimal
strings with two fraction digits.

| Status | Code | When |
| --- | --- | --- |
| 200 | | the summary |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the project is missing or the caller is not a member |
| 409 | `conflict` | a transaction or milestone currency does not match the project currency |

### Audit pack data

```bash
curl -H 'authorization: Bearer $CLIENT' \
  'localhost:4000/api/v1/ledger/projects/$PROJECT/audit-pack?include_voided=false'
```

200 with the structured report data for the project. The server does not
render CSV or PDF files; the UI populates its report templates from this
JSON and generates the downloads in the browser.

`include_voided` defaults to `false`; set it to `true` to include voided
entries. `status` optionally filters by one of `pending`, `verified`,
`disputed`, `voided`.

```json
{
  "project_name": "Lekki Villa",
  "project_location": "Plot 7, Lekki",
  "project_status": "in_progress",
  "generated_at": "2026-12-30T01:00:00Z",
  "requested_by": "Ada Client",
  "summary": {
    "currency": "NGN",
    "planned_budget": "1000000.00",
    "verified_paid": "650000.00",
    "pending_amount": "0.00",
    "disputed_amount": "0.00",
    "remaining_budget": "350000.00",
    "percent_funded": 65.0,
    "verified_count": 1,
    "pending_count": 0,
    "disputed_count": 0,
    "voided_count": 0,
    "milestones": [
      {
        "milestone_id": "uuid",
        "title": "Foundation",
        "sequence_order": 1,
        "allocated_budget": "500000.00",
        "verified_paid": "650000.00",
        "pending_amount": "0.00",
        "disputed_amount": "0.00",
        "remaining_budget": "-150000.00"
      }
    ]
  },
  "transactions": [
    {
      "transaction": {
        "id": "uuid",
        "amount": "650000.00",
        "currency": "NGN",
        "direction": "payment_in",
        "payment_reference": "BANK-REF-2",
        "description": "First, \"corrected\" transfer",
        "paid_at": "2026-03-02",
        "status": "verified",
        "acknowledged_by_role": "developer",
        "acknowledged_at": "2026-03-03T10:00:00Z"
      },
      "events": [
        {
          "id": "uuid",
          "transaction_id": "uuid",
          "event_type": "verified",
          "actor_user_id": "uuid",
          "actor_role": "developer",
          "note": null,
          "created_at": "2026-03-03T10:00:00Z"
        }
      ],
      "created_by_name": "Ada Client",
      "acknowledged_by_name": "Grace Developer"
    }
  ]
}
```

Each transaction is the full transaction record plus its chronological
audit events and readable maker/checker names. `summary` has the same
shape as the budget summary endpoint, including the milestone breakdown.

| Status | Code | When |
| --- | --- | --- |
| 200 | | the audit pack data |
| 400 | `bad_request` | `include_voided` or `status` is invalid |
| 403 | `forbidden` | the caller is a property manager or tenant |
| 404 | `not_found` | the project is missing or the caller is not a member |
| 409 | `conflict` | the rollup has a currency mismatch |


## Assets

Every path below is under `/assets` and needs a session. Workspace owners
see all assets in their workspace; other members see only assets named by
their ASSET-scoped membership. Project-scoped developers can initiate a
handover for a completed project but do not get vault access without an
asset membership.

| Method | Path | Caller | Result |
| --- | --- | --- | --- |
| POST | `/handover/{project_id}` | workspace owner, project developer/client | 201, the handover asset |
| POST | `/workspaces/{workspace_id}/external` | workspace owner or client | 201, the external asset |
| GET | `/workspaces/{workspace_id}` | workspace member | 200, accessible assets |
| GET | `/projects/{project_id}/asset` | project owner/staff or asset member | 200 `{"asset_id": uuid \| null}` |
| GET | `/{asset_id}` | allowed asset role | 200, asset |
| PATCH | `/{asset_id}` | workspace owner or asset client | 200, updated asset |
| POST | `/{asset_id}/documents` | workspace owner, asset client, asset property manager | 201, vault document |
| GET | `/{asset_id}/documents?category=` | allowed asset role | 200, visible documents |
| DELETE | `/documents/{document_id}` | workspace owner or asset client | 204 |
| GET | `/documents/{document_id}/download` | allowed asset role | 200, document bytes |

Asset types are `residential`, `commercial`, `mixed_use`, `land`, `unit`.
Statuses are `active`, `vacant`, `occupied`, `maintenance`, `archived`.
Sources are `project_handover` and `external_direct`. Document categories are
`blueprint`, `warranty`, `manual`, `title_deed`, `compliance_cert`,
`handover_report`, and `other`.

An asset response:

```json
{
  "id": "uuid",
  "workspace_id": "uuid",
  "source_type": "project_handover",
  "source_project_id": "uuid",
  "name": "Lekki Villa",
  "asset_type": "residential",
  "location": "Plot 7, Lekki",
  "size": 240.5,
  "bedrooms": 4,
  "bathrooms": 3,
  "status": "active",
  "import_batch_id": null,
  "created_by_user_id": "uuid",
  "handed_over_at": "2026-03-01T10:00:00Z",
  "created_at": "2026-03-01T10:00:00Z",
  "updated_at": "2026-03-01T10:00:00Z"
}
```

`POST /handover/{project_id}` accepts `{}` or optional `asset_type`, `location`
(`address` is accepted as an alias), `size`, `bedrooms`, and `bathrooms`. The
project must be `completed`; a project can be handed over once. Handover
automatically grants `client` project members an ASSET-scoped `client`
membership. Double handover answers 409 `conflict` with `Project has already
been handed over`.

`POST /workspaces/{workspace_id}/external` accepts `name`, `asset_type`, and
optional `location`, `size`, `bedrooms`, `bathrooms`, and `status`; it sets
`source_type = external_direct` and `source_project_id = null`. A non-admin
client caller receives an ASSET-scoped client membership.

`PATCH /{asset_id}` accepts any of `name`, `asset_type`, `location`, `size`,
`bedrooms`, `bathrooms`, and `status`; nullable fields can be cleared with
`null`.

### Upload a vault document

Send `multipart/form-data` with a `document` JSON part and one `file` part
(alternatively send `title`, `category`, `expires_at`, `visible_to_tenant`
as plain parts plus the file):

```bash
curl -i -X POST -H 'authorization: Bearer $OWNER' \
  localhost:4000/api/v1/assets/$ASSET/documents \
  -F 'document={"title":"Manual","category":"manual","visible_to_tenant":true};type=application/json' \
  -F 'file=@manual.pdf;type=application/pdf'
```

Allowed file types are `application/pdf`, `image/jpeg`, `image/png`, and
`image/webp`; the bytes must carry the signature; the maximum size is 25 MiB.
The response is a document with `id`, `asset_id`, `title`, `category`,
`expires_at`, `expiry_warning`, `visible_to_tenant`, `file_name`,
`content_type`, `file_size_bytes`, `download_url`, `uploaded_by_user_id`, and
timestamps. `storage_key` is never on the wire.

Property managers may upload and read only operational categories (`manual`,
`warranty`, `compliance_cert`). Tenants can list and download only documents
with `visible_to_tenant = true`, and cannot upload or delete. A title deed
hidden from tenants answers 403 on download.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created |
| 400 | `bad_request` | invalid fields, category, MIME type/signature, or multipart shape |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | caller is outside the asset scope, a tenant uploads/deletes, or a manager uses a non-operational category |
| 404 | `not_found` | asset/document missing, or caller is not a workspace member |
| 409 | `conflict` | duplicate handover, incomplete project handover, or invalid state |
| 413 | `payload_too_large` | document file is above 25 MiB |

### Download a vault document

`GET /documents/{document_id}/download` streams the stored bytes after the
same role/visibility check. Images are `inline`; PDFs are `attachment`. The
response sets `X-Content-Type-Options: nosniff`,
`Content-Security-Policy: default-src 'none'; sandbox`, and
`Cache-Control: private, no-store`.

### Auditable asset import

Workspace owners and clients can import assets in two steps. The raw file is
stored in object storage during the dry run; commit re-reads that exact file.

```bash
# 1. Dry run: upload the CSV once and get a preview report with batch_id.
curl -i -X POST -H 'authorization: Bearer $OWNER' \
  localhost:4000/api/v1/assets/workspaces/$WORKSPACE/import \
  -F 'file=@assets.csv;type=text/csv'

# 2. Commit the previewed batch; skip invalid rows when requested.
curl -i -X POST -H 'authorization: Bearer $OWNER' \
  'localhost:4000/api/v1/assets/workspaces/$WORKSPACE/import/$BATCH/commit?skip_invalid=true'

# 3. History and original-file download.
curl -H 'authorization: Bearer $OWNER' \
  localhost:4000/api/v1/assets/workspaces/$WORKSPACE/imports
curl -i -H 'authorization: Bearer $OWNER' \
  localhost:4000/api/v1/assets/imports/$BATCH/download
```

CSV headers are case-insensitive and spaces/hyphens become underscores:
required `name` and `asset_type`; optional `location` (`address`), `size`
(`size_sqm`/`area`), `bedrooms`, `bathrooms`, and `status`. Unknown columns
are ignored. A `.json` file or `application/json` content type takes a JSON
array of row objects with the same field names. Files are limited to 10 MiB.

The preview report is a JSON object with `id`/`batch_id`,
`workspace_id`, `uploaded_by_user_id`, `format`, `original_file_name`,
`file_size_bytes`, `total_rows`, `valid_count`, `failed_count`,
`status` (`previewed`, `committed`, or `failed`), `created_at`,
`committed_at`, `download_url`, and `errors` entries of
`{"row": n, "message": "…"}`. Row numbers are physical CSV record lines
(the header is line 1).

Commit validates the stored bytes again. With invalid rows and
`skip_invalid=false` (the default) it answers 400 and leaves the batch
previewed; with `skip_invalid=true` it inserts only the valid rows as
`external_direct` assets stamped with `import_batch_id` and marks the batch
`committed` in one transaction. A second commit answers 409 `conflict` with
`import has already been committed`. The download returns the exact stored
file bytes as `text/csv` or `application/json` with an attachment
filename.

| Status | Code | When |
| --- | --- | --- |
| 201 | | previewed batch report |
| 200 | | committed report, history, or original file |
| 400 | `bad_request` | malformed CSV/JSON, missing required header, no file, or invalid rows without `skip_invalid` |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | caller is not a workspace owner or client |
| 404 | `not_found` | workspace/batch missing or caller is not a workspace member |
| 409 | `conflict` | double commit or failed batch |
| 413 | `payload_too_large` | import file above 10 MiB |

## Walkthrough

```bash
API=localhost:4000/api/v1/identity
JSON='content-type: application/json'
PW='correct horse battery staple'

# 1. A developer signs up and gets a workspace.
DEV=$(curl -sX POST $API/register -H "$JSON" \
  -d "{\"email\":\"dev@example.com\",\"password\":\"$PW\",\"full_name\":\"Dev\",\"workspace_name\":\"Acme\",\"starting_role\":\"developer\"}")
TOKEN=$(echo "$DEV" | grep -oE '"token":"[^"]+"' | head -1 | cut -d'"' -f4)
WORKSPACE=$(echo "$DEV" | grep -oE '"workspace_id":"[^"]+"' | head -1 | cut -d'"' -f4)
PROJECTS=localhost:4000/api/v1/projects
PROJ=$(curl -sX POST -H "authorization: Bearer $TOKEN" $PROJECTS/workspaces/$WORKSPACE \
  -H "$JSON" -d '{"name":"Lekki Villa","planned_budget":"1250000.00","currency":"NGN","start_date":"2026-01-15","target_completion_date":"2026-12-15"}')
PROJECT=$(echo "$PROJ" | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)

# 2. The workspace owner invites a client to that project and shares the link.
INVITE=$(curl -sX POST -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations \
  -H "$JSON" -d "{\"email\":\"new@example.com\",\"role\":\"client\",\"scope_type\":\"project\",\"scope_id\":\"$PROJECT\"}")
CODE=$(echo "$INVITE" | grep -oE '"token":"[^"]+"' | cut -d'"' -f4)
echo "http://localhost:4000/accept?token=$CODE"

# 3. The invitee accepts with a new account and gets a session.
CLIENT=$(curl -sX POST $API/invitations/accept -H "$JSON" \
  -d "{\"token\":\"$CODE\",\"password\":\"$PW\",\"full_name\":\"New\"}" \
  | grep -oE '"token":"[^"]+"' | head -1 | cut -d'"' -f4)

# 4. The developer lists, then revokes, a second invitation.
SECOND=$(curl -sX POST -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations \
  -H "$JSON" -d "{\"email\":\"another@example.com\",\"role\":\"client\",\"scope_type\":\"project\",\"scope_id\":\"$PROJECT\"}")
ID=$(echo "$SECOND" | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
curl -s -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations
curl -s -o /dev/null -w '%{http_code}\n' -X POST -H "authorization: Bearer $TOKEN" \
  $API/workspaces/$WORKSPACE/invitations/$ID/revoke

# 5. The workspace owner plans three milestones and completes one.
FIRST=$(curl -sX POST -H "authorization: Bearer $TOKEN" $PROJECTS/$PROJECT/milestones \
  -H "$JSON" -d '{"title":"Foundation"}' | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
curl -sX POST -H "authorization: Bearer $TOKEN" $PROJECTS/$PROJECT/milestones -H "$JSON" -d '{"title":"Framing"}' > /dev/null
curl -sX POST -H "authorization: Bearer $TOKEN" $PROJECTS/$PROJECT/milestones -H "$JSON" -d '{"title":"Roof"}' > /dev/null
curl -s -o /dev/null -w '%{http_code}\n' -X PATCH -H "authorization: Bearer $TOKEN" \
  $PROJECTS/$PROJECT/milestones/$FIRST -H "$JSON" -d '{"status":"completed"}'

# 6. The developer posts a site update with its photo in one request; the client reads both.
POSTED=$(curl -sX POST -H "authorization: Bearer $TOKEN" \
  -F "update={\"title\":\"Week 4\",\"body\":\"Poured the foundation.\",\"milestone_id\":\"$FIRST\"};type=application/json" \
  -F "file=@site.png;type=image/png" $PROJECTS/$PROJECT/updates)
UPDATE=$(echo "$POSTED" | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
MEDIA=$(echo "$POSTED" | grep -oE '/media/[0-9a-f-]{36}/download' | head -1 | cut -d/ -f3)
curl -s -o /dev/null -w '%{http_code}\n' -H "authorization: Bearer $CLIENT" $PROJECTS/media/$MEDIA/download
curl -s -o /dev/null -w '%{http_code}\n' -X DELETE -H "authorization: Bearer $TOKEN" $PROJECTS/media/$MEDIA

# 7. Sign out; the token is dead.
curl -s -o /dev/null -w '%{http_code}\n' -X POST -H "authorization: Bearer $TOKEN" $API/logout
curl -s -o /dev/null -w '%{http_code}\n' -H "authorization: Bearer $TOKEN" $API/me
```

Expected: step 3 answers 200, step 4 prints the list, 204, step 5 prints
200 for the completed milestone, step 6 prints 200 for the download and 204
for the delete, and step 7 prints 204 then 401. `scripts/e2e.sh` runs the
same loop with assertions: `just e2e`.
