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

# 3. The invitee accepts with a new account.
curl -sX POST $API/invitations/accept -H "$JSON" \
  -d "{\"token\":\"$CODE\",\"password\":\"$PW\",\"full_name\":\"New\"}"

# 4. The developer lists, then revokes, a second invitation.
SECOND=$(curl -sX POST -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations \
  -H "$JSON" -d '{"email":"another@example.com","role":"client","scope_type":"workspace"}')
ID=$(echo "$SECOND" | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
curl -s -H "authorization: Bearer $TOKEN" $API/workspaces/$WORKSPACE/invitations
curl -s -o /dev/null -w '%{http_code}\n' -X POST -H "authorization: Bearer $TOKEN" \
  $API/workspaces/$WORKSPACE/invitations/$ID/revoke

# 5. Sign out; the token is dead.
curl -s -o /dev/null -w '%{http_code}\n' -X POST -H "authorization: Bearer $TOKEN" $API/logout
curl -s -o /dev/null -w '%{http_code}\n' -H "authorization: Bearer $TOKEN" $API/me
```

Expected: step 3 answers 200, step 4 prints the list, 204, and step 5 prints
204 then 401. `scripts/e2e.sh` runs the same loop with assertions:
`just e2e`.
