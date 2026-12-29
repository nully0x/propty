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
      "role": "developer",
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
  "scope_type": "workspace",
  "scope_id": null,
  "status": "pending",
  "expires_at": "…",
  "invited_by": "uuid",
  "created_at": "…",
  "token": "only in the 201 that creates it"
}
```

Roles are `developer`, `client`, `property_manager`, `tenant`. Scope types
are `workspace` and `property`; `scope_id` is required for a property scope.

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

Creates the account, a workspace, the creator's membership with
`starting_role` at workspace scope, and a session. `starting_role` is
`developer` or `client`.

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
curl -i -X POST -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/identity/workspaces/$WORKSPACE/invitations \
  -H 'content-type: application/json' \
  -d '{"email":"new@example.com","role":"client","scope_type":"workspace"}'
```

For a property scope add `"scope_id": "<property uuid>"`.

Who may invite whom, by the caller's role in that workspace:

| Caller | May invite | Scope |
| --- | --- | --- |
| developer | client | workspace |
| client | developer | workspace |
| client | property_manager | workspace or property |
| client | tenant | property only |
| property_manager | tenant | property only |
| tenant | nobody | |

A property-scoped membership only covers its own property.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created; the response carries the raw `token` once |
| 400 | `bad_request` | the role may not use that scope, or a field is invalid |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | the caller's role may not invite that role, or the caller is a tenant |
| 404 | `not_found` | the caller is not a member of the workspace |
| 409 | `conflict` | the invitee already holds that role there, or the same invitation is pending |

### List pending invitations

```bash
curl -H 'authorization: Bearer $DEV' \
  localhost:4000/api/v1/identity/workspaces/$WORKSPACE/invitations
```

200 with an array of invitations (no tokens). 403 for a tenant, 404 for a
non-member.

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
roles in the workspace decide the access:

| Caller | Reads | Writes |
| --- | --- | --- |
| developer | yes | yes, while the project is open |
| client | yes | no: 403 `forbidden` |
| property manager, tenant | no: 403 `forbidden` | no: 403 `forbidden` |
| not a member | 404 | 404 |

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
write is authorized before its fields are checked: a client, property manager,
or tenant gets 403 and a non-member gets 404, whatever the fields hold. The
feed's `limit` and `cursor` are checked after the caller's read access.

### Shapes

Money is a decimal string with two fraction digits, such as
`"1250000.00"`, with an ISO 4217 `currency`. Dates are `YYYY-MM-DD`.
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

`description` and `location` are optional. The project starts in
`planning`.

| Status | Code | When |
| --- | --- | --- |
| 201 | | created |
| 400 | `bad_request` | a field is invalid; the message names the field |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | the caller is a client, a property manager, or a tenant |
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
(`null` clears it), `planned_budget`, `currency`, `start_date`,
`target_completion_date`, `status`. `planned_budget` and `currency` are
independent: send one to change it and keep the other.

| Status | Code | When |
| --- | --- | --- |
| 200 | | changed |
| 400 | `bad_request` | a field is invalid, or `target_completion_date` is before `start_date` after the change |
| 403 | `forbidden` | the caller is not a developer |
| 404 | `not_found` | no such project, or the caller is not a member |
| 409 | `conflict` | the project is `completed` or `archived` and the request changes more than `status`; or the currency changes while a milestone carries a budget |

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
| 403 | `forbidden` | the caller is not a developer |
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
| 403 | `forbidden` | the caller is not a developer |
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

# 2. The developer invites a client and shares the link.
INVITE=$(curl -sX POST -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations \
  -H "$JSON" -d '{"email":"new@example.com","role":"client","scope_type":"workspace"}')
CODE=$(echo "$INVITE" | grep -oE '"token":"[^"]+"' | cut -d'"' -f4)
echo "http://localhost:4000/accept?token=$CODE"

# 3. The invitee accepts with a new account and gets a session.
CLIENT=$(curl -sX POST $API/invitations/accept -H "$JSON" \
  -d "{\"token\":\"$CODE\",\"password\":\"$PW\",\"full_name\":\"New\"}" \
  | grep -oE '"token":"[^"]+"' | head -1 | cut -d'"' -f4)

# 4. The developer lists, then revokes, a second invitation.
SECOND=$(curl -sX POST -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations \
  -H "$JSON" -d '{"email":"another@example.com","role":"client","scope_type":"workspace"}')
ID=$(echo "$SECOND" | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
curl -s -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations
curl -s -o /dev/null -w '%{http_code}\n' -X POST -H "authorization: Bearer $TOKEN" \
  $API/workspaces/$WORKSPACE/invitations/$ID/revoke

# 5. The developer opens a project, plans three milestones, and completes one.
PROJECTS=localhost:4000/api/v1/projects
PROJ=$(curl -sX POST -H "authorization: Bearer $TOKEN" $PROJECTS/workspaces/$WORKSPACE \
  -H "$JSON" -d '{"name":"Lekki Villa","planned_budget":"1250000.00","currency":"NGN","start_date":"2026-01-15","target_completion_date":"2026-12-15"}')
PROJECT=$(echo "$PROJ" | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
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
