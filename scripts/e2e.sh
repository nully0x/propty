#!/usr/bin/env bash
# Usage: scripts/e2e.sh [base_url]   (default http://127.0.0.1:4000)

set -euo pipefail

base="${1:-http://127.0.0.1:4000}"
failures=0

# expect METHOD PATH STATUS [CONTENT_TYPE_PREFIX] [BODY_SUBSTRING]
expect() {
  local method="$1" path="$2" status="$3" content_type="${4:-}" body="${5:-}"
  local headers out got_status got_type got_body
  headers=$(mktemp)
  out=$(mktemp)
  got_status=$(curl -sS -o "$out" -D "$headers" -X "$method" --path-as-is \
    "$base$path" -w '%{http_code}')
  got_type=$(awk 'tolower($1) == "content-type:" { print tolower($2) }' "$headers" \
    | tr -d '\r' | head -1)
  got_body=$(cat "$out")
  rm -f "$headers" "$out"

  if [ "$got_status" != "$status" ]; then
    echo "FAIL $method $path: status $got_status, want $status"
    failures=$((failures + 1))
    return
  fi
  if [ -n "$content_type" ] && [[ "$got_type" != "$content_type"* ]]; then
    echo "FAIL $method $path: content-type '$got_type', want prefix '$content_type'"
    failures=$((failures + 1))
    return
  fi
  if [ -n "$body" ] && [[ "$got_body" != *"$body"* ]]; then
    echo "FAIL $method $path: body '$got_body' lacks '$body'"
    failures=$((failures + 1))
    return
  fi
  echo "ok   $method $path -> $status ${got_type:-}"
}

# header_of PATH HEADER
header_of() {
  curl -sS -o /dev/null -D - --path-as-is "$base$1" \
    | awk -v name="$2" 'tolower($1) == tolower(name ":") { sub(/^[^ ]* /, ""); print }' \
    | tr -d '\r'
}

not_found='"code":"not_found"'

expect GET /api/v1/health 200 'application/json' '"status":"ok"'
expect POST /api/v1/health 405
expect GET /api/v1/identity 404 'application/json' "$not_found"
expect GET /api/v1/identity/anything 404 'application/json' "$not_found"
expect GET /api/v1 404 'application/json' "$not_found"
expect GET /api/other 404 'application/json' "$not_found"
expect POST /api/other 404 'application/json' "$not_found"

expect GET /assets/missing-abc123.js 404 'application/json' "$not_found"
expect GET /healthz/ 404 'application/json' "$not_found"
expect GET /../../Cargo.toml 404 'application/json' "$not_found"
expect POST /settings 405

expect GET /settings/profile 200 'text/html' 'id="app"'
expect GET /account 200 'text/html' 'id="app"'
entry=$(curl -sS "$base/")
for ref in $(grep -oE '(src|href)="/[^"]*"' <<<"$entry" | cut -d'"' -f2); do
  case "$ref" in
    *.js) expect GET "$ref" 200 'text/javascript' ;;
    *.css) expect GET "$ref" 200 'text/css' ;;
    *.svg) expect GET "$ref" 200 'image/svg+xml' ;;
    *) expect GET "$ref" 200 ;;
  esac
done

for ref in $(grep -oE 'src="/assets/[^"]*"' <<<"$entry" | cut -d'"' -f2); do
  cache=$(header_of "$ref" cache-control)
  if [[ "$cache" != *immutable* ]]; then
    echo "FAIL GET $ref: cache-control '$cache' lacks 'immutable'"
    failures=$((failures + 1))
  else
    echo "ok   GET $ref cache-control $cache"
  fi
done
cache=$(header_of / cache-control)
if [ "$cache" != "no-cache" ]; then
  echo "FAIL GET /: cache-control '$cache', want 'no-cache'"
  failures=$((failures + 1))
else
  echo "ok   GET / cache-control $cache"
fi

# json_field JSON NAME -> the string value of the first NAME, or empty
json_field() {
  { grep -oE "\"$2\":\"[^\"]*\"" <<<"$1" || true; } | head -1 | cut -d'"' -f4
}

# authed METHOD URL TOKEN [JSON] -> body, then the status code on the last line
authed() {
  local method="$1" url="$2" token="$3" data="${4:-}"
  { curl -sS -X "$method" "$url" -H "authorization: Bearer $token" \
    -H 'content-type: application/json' ${data:+-d "$data"} -w '\n%{http_code}' || true; }
}

identity() {
  local stamp="$(date +%s%N)" password='correct horse battery staple'
  local email="e2e-$stamp@example.com" other_email="e2e-other-$stamp@example.com"
  local api="$base/api/v1/identity"
  local out code body token workspace asset invite_token invitation other_token tenant_token

  out=$(curl -sS -X POST "$api/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$email\",\"password\":\"$password\",\"full_name\":\"E2E Dev\",\"workspace_name\":\"E2E Homes\",\"starting_role\":\"developer\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  token=$(json_field "$body" token); workspace=$(json_field "$(head -c 2000 <<<"$body" | grep -oE '"memberships":\[.*' | head -1)" workspace_id)
  if [ "$code" != "201" ] || [ -z "$token" ] || [ -z "$workspace" ]; then
    echo "FAIL register ($code): $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /api/v1/identity/register -> 201 with a workspace"

  out=$(authed GET "$api/me" "$token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *"\"email\":\"$email\""* ]]; then
    echo "FAIL me: $code $body"; failures=$((failures + 1))
  else
    echo "ok   GET /api/v1/identity/me -> 200"
  fi

  out=$(curl -sS -X POST "$api/login" -H 'content-type: application/json' -d "{\"email\":\"$email\",\"password\":\"wrong\"}" -w '\n%{http_code}')
  if [ "$(tail -1 <<<"$out")" != "401" ] || [[ "$(head -n -1 <<<"$out")" != *'"code":"unauthorized"'* ]]; then
    echo "FAIL login with a wrong password: $out"; failures=$((failures + 1))
  else
    echo "ok   POST /api/v1/identity/login (wrong password) -> 401"
  fi

  out=$(authed POST "$base/api/v1/assets/workspaces/$workspace/external" "$token" '{"name":"Identity Asset","asset_type":"unit"}')
  asset=$(json_field "$(head -n -1 <<<"$out")" id)
  out=$(authed POST "$api/workspaces/$workspace/invitations" "$token" "{\"email\":\"$other_email\",\"role\":\"client\",\"scope_type\":\"asset\",\"scope_id\":\"$asset\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  invite_token=$(json_field "$body" token); invitation=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$invite_token" ] || [[ "$body" == *token_hash* ]]; then
    echo "FAIL invite: $code $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /workspaces/$workspace/invitations -> 201 with the raw token"

  out=$(authed POST "$api/workspaces/$workspace/invitations" "$token" "{\"email\":\"t-$stamp@example.com\",\"role\":\"tenant\",\"scope_type\":\"workspace\"}")
  if [ "$(tail -1 <<<"$out")" != "400" ]; then
    echo "FAIL a tenant needs a property scope: $out"; failures=$((failures + 1))
  else
    echo "ok   a tenant at workspace scope -> 400"
  fi

  out=$(authed POST "$api/workspaces/$workspace/invitations" "$token" "{\"email\":\"admin-$stamp@example.com\",\"role\":\"workspace_admin\",\"scope_type\":\"workspace\"}")
  if [ "$(tail -1 <<<"$out")" != "403" ]; then
    echo "FAIL a workspace owner may not invite another admin: $out"; failures=$((failures + 1))
  else
    echo "ok   a workspace owner invites another admin -> 403"
  fi

  out=$(curl -sS -X POST "$api/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$other_email\",\"password\":\"$password\",\"full_name\":\"E2E Other\",\"workspace_name\":\"Other Homes\",\"starting_role\":\"client\"}")
  other_token=$(json_field "$out" token)
  if [ -z "$other_token" ]; then
    echo "FAIL the second register: $out"; failures=$((failures + 1)); return
  fi
  out=$(authed POST "$api/invitations/accept" "$other_token" "{\"token\":\"$invite_token\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"role":"client"'* ]]; then
    echo "FAIL accept with the invited user's session: $code $body"; failures=$((failures + 1))
  else
    echo "ok   POST /invitations/accept (existing account, own session) -> 200"
  fi

  out=$(curl -sS -X POST "$api/invitations/accept" -H 'content-type: application/json' -d "{\"token\":\"$invite_token\"}" -w '\n%{http_code}')
  if [ "$(tail -1 <<<"$out")" != "404" ]; then
    echo "FAIL a used token must be refused: $out"; failures=$((failures + 1))
  else
    echo "ok   a used token -> 404"
  fi

  out=$(authed GET "$api/workspaces/$workspace/invitations" "$token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != \[* ]]; then
    echo "FAIL list invitations: $code $body"; failures=$((failures + 1))
  else
    echo "ok   GET /workspaces/$workspace/invitations -> 200"
  fi

  out=$(authed POST "$api/workspaces/$workspace/invitations" "$token" "{\"email\":\"z-$stamp@example.com\",\"role\":\"client\",\"scope_type\":\"asset\",\"scope_id\":\"$asset\"}")
  invitation=$(json_field "$(head -n -1 <<<"$out")" id)
  out=$(authed POST "$api/workspaces/$workspace/invitations/$invitation/revoke" "$token")
  out=$(authed POST "$api/workspaces/$workspace/invitations/$invitation/revoke" "$token")
  if [ "$(tail -1 <<<"$out")" != "404" ]; then
    echo "FAIL revoking twice: $out"; failures=$((failures + 1))
  else
    echo "ok   revoke then revoke again -> 404"
  fi

  out=$(authed POST "$api/logout" "$other_token")
  out=$(authed GET "$api/me" "$other_token")
  if [ "$(tail -1 <<<"$out")" != "401" ]; then
    echo "FAIL a logged-out session must be dead: $out"; failures=$((failures + 1))
  else
    echo "ok   logout then me -> 401"
  fi
}

identity
client_owner() {
  local stamp="$(date +%s%N)" password='correct horse battery staple'
  local email="e2e-owner-$stamp@example.com" dev_email="e2e-owner-dev-$stamp@example.com"
  local papi="$base/api/v1/projects" lapi="$base/api/v1/ledger" idapi="$base/api/v1/identity"
  local out code body token workspace project second project_token dev_token
  local missing="22222222-3333-4444-8555-666666666666"

  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$email\",\"password\":\"$password\",\"full_name\":\"E2E Client Owner\",\"workspace_name\":\"Owner Homes\",\"starting_role\":\"client\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  token=$(json_field "$body" token)
  workspace=$(json_field "$(grep -oE '"memberships":\[.*' <<<"$body" | head -1)" workspace_id)
  if [ "$code" != "201" ] || [ -z "$token" ] || [ -z "$workspace" ] || [[ "$body" != *'"role":"workspace_admin"'* || "$body" != *'"workspace_owner_role":"client"'* ]]; then
    echo "FAIL client owner register ($code): $body"; failures=$((failures + 1)); return
  fi
  echo "ok   client owner registers as workspace_admin with client operating role"

  out=$(authed POST "$papi/workspaces/$workspace" "$token" '{"name":"Owner Villa","planned_budget":"800000.00","currency":"NGN","start_date":"2026-04-01","target_completion_date":"2027-03-31"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); project=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$project" ]; then
    echo "FAIL client owner creates project ($code): $body"; failures=$((failures + 1)); return
  fi
  echo "ok   client owner creates a project in their personal workspace -> 201"

  out=$(authed POST "$papi/workspaces/$workspace" "$token" '{"name":"Bad Currency","planned_budget":"100.00","currency":"ABC","start_date":"2026-04-01","target_completion_date":"2027-03-31"}')
  if [ "$(tail -1 <<<"$out")" != "400" ] || [[ "$(head -n -1 <<<"$out")" != *'currency must be one of NGN, USD, GBP, EUR, GHS, KES, ZAR'* ]]; then
    echo "FAIL unsupported currency create: $out"; failures=$((failures + 1))
  else
    echo "ok   an unsupported project currency -> 400"
  fi
  out=$(authed PATCH "$papi/$project" "$token" '{"currency":"USD"}')
  if [ "$(tail -1 <<<"$out")" != "400" ] || [[ "$(head -n -1 <<<"$out")" != *'"code":"bad_request"'* || "$(head -n -1 <<<"$out")" != *'currency cannot be changed after the project is created'* ]]; then
    echo "FAIL immutable project currency: $out"; failures=$((failures + 1))
  else
    echo "ok   changing a project currency after creation -> 400 bad_request"
  fi
  out=$(authed PATCH "$papi/$project" "$token" '{"planned_budget":"850000.00","status":"in_progress"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  [[ "$code" == "200" && "$body" == *'"planned_budget":"850000.00"'* ]] && echo "ok   client owner edits the project -> 200" \
    || { echo "FAIL client owner edits project ($code): $body"; failures=$((failures + 1)); }
  out=$(authed POST "$papi/$project/milestones" "$token" '{"title":"Foundation"}')
  [[ "$(tail -1 <<<"$out")" == "403" ]] && echo "ok   client owner cannot add milestones -> 403" \
    || { echo "FAIL client owner milestone: $out"; failures=$((failures + 1)); }

  out=$(authed POST "$papi/workspaces/$workspace" "$token" '{"name":"Second Plot","planned_budget":"500000.00","currency":"USD","start_date":"2026-04-01","target_completion_date":"2027-03-31"}')
  body=$(head -n -1 <<<"$out"); second=$(json_field "$body" id)
  if [ -z "$second" ]; then
    echo "FAIL client owner second project: $out"; failures=$((failures + 1)); return
  fi

  out=$(authed POST "$idapi/workspaces/$workspace/invitations" "$token" "{\"email\":\"$dev_email\",\"role\":\"developer\",\"scope_type\":\"project\",\"scope_id\":\"$project\"}")
  project_token=$(json_field "$(head -n -1 <<<"$out")" token)
  if [ -z "$project_token" ]; then
    echo "FAIL invite developer to project: $out"; failures=$((failures + 1)); return
  fi
  out=$(curl -sS -X POST "$idapi/invitations/accept" -H 'content-type: application/json' \
    -d "{\"token\":\"$project_token\",\"password\":\"$password\",\"full_name\":\"E2E Project Dev\"}" -w '\n%{http_code}')
  dev_token=$(json_field "$(head -n -1 <<<"$out")" token)
  if [ -z "$dev_token" ]; then
    echo "FAIL developer accepts project invite: $out"; failures=$((failures + 1)); return
  fi
  echo "ok   developer accepts a project-scoped invitation"

  out=$(authed GET "$papi/workspaces/$workspace" "$dev_token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  local listed; listed=$(grep -oE '"id":"[0-9a-f-]{36}"' <<<"$body" | wc -l)
  if [ "$code" != "200" ] || [ "$listed" -ne 1 ] || [[ "$body" == *'"name":"Second Plot"'* ]]; then
    echo "FAIL scoped project list ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   invited developer lists only the invited project"
  fi
  out=$(authed GET "$papi/$second" "$dev_token")
  [[ "$(tail -1 <<<"$out")" == "403" ]] && echo "ok   invited developer cannot read another project -> 403" \
    || { echo "FAIL cross-project read: $out"; failures=$((failures + 1)); }

  out=$(authed POST "$idapi/workspaces/$workspace/invitations" "$token" "{\"email\":\"missing-$stamp@example.com\",\"role\":\"developer\",\"scope_type\":\"project\",\"scope_id\":\"$missing\"}")
  [[ "$(tail -1 <<<"$out")" == "404" && "$(head -n -1 <<<"$out")" == *'project not found'* ]] \
    && echo "ok   inviting to a missing project -> 404" \
    || { echo "FAIL invite to missing project: $out"; failures=$((failures + 1)); }

  out=$(authed POST "$lapi/projects/$project/transactions" "$token" '{"amount":"100000.00","currency":"NGN","direction":"payment_in","payment_reference":"OWNER-REF-1","paid_at":"2026-04-02"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); local tx; tx=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$tx" ] || [[ "$body" != *'"created_by_role":"client"'* ]]; then
    echo "FAIL client owner logs payment ($code): $body"; failures=$((failures + 1)); return
  fi
  out=$(authed POST "$lapi/transactions/$tx/verify" "$dev_token")
  [[ "$(tail -1 <<<"$out")" == "200" ]] && echo "ok   client owner logs and project developer verifies payment" \
    || { echo "FAIL project developer verify: $out"; failures=$((failures + 1)); }
  out=$(authed GET "$lapi/projects/$project/summary" "$token"); body=$(head -n -1 <<<"$out")
  [[ "$body" == *'"verified_paid":"100000.00"'* ]] && echo "ok   project ledger summary shows the verified payment" \
    || { echo "FAIL owner ledger summary: $body"; failures=$((failures + 1)); }
}

projects() {
  local stamp="$(date +%s%N)" password='correct horse battery staple'
  local email="e2e-proj-$stamp@example.com" client_email="e2e-client-$stamp@example.com"
  local other_email="e2e-other-$stamp@example.com"
  local api="$base/api/v1/projects" idapi="$base/api/v1/identity"
  local out code body token workspace project first second third update media client_token client_project

  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$email\",\"password\":\"$password\",\"full_name\":\"E2E Dev\",\"workspace_name\":\"E2E Homes\",\"starting_role\":\"developer\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  token=$(json_field "$body" token); workspace=$(json_field "$(grep -oE '"memberships":\[.*' <<<"$body" | head -1)" workspace_id)
  if [ "$code" != "201" ] || [ -z "$token" ] || [ -z "$workspace" ]; then
    echo "FAIL register ($code): $body"; failures=$((failures + 1)); return
  fi

  expect GET "/api/v1/projects/workspaces/$workspace" 401 'application/json' '"code":"unauthorized"'

  out=$(authed POST "$api/workspaces/$workspace" "$token" '{"name":"Lekki Villa","description":"A duplex","location":"Plot 7, Lekki","planned_budget":"1250000.00","currency":"NGN","start_date":"2026-01-15","target_completion_date":"2026-12-15"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); project=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$project" ]; then
    echo "FAIL create project ($code): $body"; failures=$((failures + 1)); return
  fi
  if [[ "$body" == *'"status":"planning"'* && "$body" == *'"planned_budget":"1250000.00"'* ]]; then
    echo "ok   POST /api/v1/projects/workspaces/$workspace -> 201, planning, 1250000.00 NGN"
  else
    echo "FAIL create project body: $body"; failures=$((failures + 1))
  fi

  make_milestone() {
    authed POST "$api/$project/milestones" "$token" "{\"title\":\"$1\"}" | head -n -1
  }
  first=$(json_field "$(make_milestone Foundation)" id)
  second=$(json_field "$(make_milestone Framing)" id)
  third=$(json_field "$(make_milestone Roof)" id)
  if [ -z "$first" ] || [ -z "$second" ] || [ -z "$third" ]; then
    echo "FAIL milestones: $first $second $third"; failures=$((failures + 1)); return
  fi
  echo "ok   POST milestones x3 -> created"

  out=$(authed PUT "$api/$project/milestones/order" "$token" "{\"milestone_ids\":[\"$third\",\"$first\",\"$second\"]}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [ "$(json_field "$body" id)" != "$third" ]; then
    echo "FAIL reorder: $code $body"; failures=$((failures + 1))
  else
    echo "ok   PUT .../milestones/order -> 200 with Roof first"
  fi
  out=$(authed PUT "$api/$project/milestones/order" "$token" "{\"milestone_ids\":[\"$first\"]}")
  if [ "$(tail -1 <<<"$out")" != "400" ]; then
    echo "FAIL an order that leaves milestones out must be 400: $out"; failures=$((failures + 1))
  else
    echo "ok   an incomplete order -> 400"
  fi
  authed PUT "$api/$project/milestones/order" "$token" "{\"milestone_ids\":[\"$first\",\"$second\",\"$third\"]}" > /dev/null

  out=$(authed PATCH "$api/$project/milestones/$first" "$token" '{"status":"completed"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"completed_at":"2'* ]]; then
    echo "FAIL complete milestone ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   PATCH milestone -> 200, completed_at stamped"
  fi

  out=$(authed GET "$api/$project/milestones" "$token"); code=$(tail -1 <<<"$out")
  if [ "$code" == "200" ]; then
    echo "ok   GET milestones -> 200, $(grep -oE '"sequence_order":[0-9]+' <<<"$out" | tr '\n' ' ')"
  else
    echo "FAIL list milestones: $code"; failures=$((failures + 1))
  fi

  out=$(authed PATCH "$api/$project" "$token" '{"status":"in_progress"}')
  if [ "$(tail -1 <<<"$out")" == "200" ]; then
    echo "ok   PATCH project -> 200, in_progress"
  else
    echo "FAIL patch project: $out"; failures=$((failures + 1))
  fi

  out=$(authed POST "$api/$project/updates" "$token" "{\"title\":\"Week 4\",\"body\":\"Poured the foundation.\",\"milestone_id\":\"$first\",\"recorded_at\":\"2026-03-01T09:00:00Z\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); update=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$update" ]; then
    echo "FAIL post update ($code): $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST update linked to the milestone -> 201"

  local photo; photo=$(mktemp --suffix=.png)
  echo 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' | base64 -d > "$photo"
  out=$(curl -sS -X POST "$api/$project/updates/$update/media" -H "authorization: Bearer $token" \
    -F "file=@$photo;type=image/png" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); media=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$media" ]; then
    echo "FAIL upload ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  echo "ok   POST .../updates/$update/media -> 201 with a download_url"

  local download; download=$(curl -sS -o "$photo.downloaded" -w '%{http_code} %{content_type}' \
    -H "authorization: Bearer $token" "$api/media/$media/download")
  if [ "$download" != "200 image/png" ] || ! cmp -s "$photo" "$photo.downloaded"; then
    echo "FAIL download: $download"; failures=$((failures + 1))
  else
    echo "ok   GET .../media/$media/download -> 200 image/png, the same bytes"
  fi

  local big; big=$(mktemp --suffix=.png)
  head -c 8 "$photo" > "$big"; head -c 10485761 /dev/zero >> "$big"
  out=$(curl -sS -X POST "$api/$project/updates/$update/media" -H "authorization: Bearer $token" \
    -F "file=@$big;type=image/png" -w '\n%{http_code}')
  if [ "$(tail -1 <<<"$out")" != "413" ] || [[ "$(head -n -1 <<<"$out")" != *'"code":"payload_too_large"'* ]]; then
    echo "FAIL a file over 10 MiB must be 413 in the error contract: $out"; failures=$((failures + 1))
  else
    echo "ok   a file over 10 MiB -> 413 payload_too_large"
  fi
  rm -f "$photo" "$photo.downloaded" "$big"

  out=$(authed POST "$idapi/workspaces/$workspace/invitations" "$token" "{\"email\":\"$client_email\",\"role\":\"client\",\"scope_type\":\"project\",\"scope_id\":\"$project\"}")
  local invite_token; invite_token=$(json_field "$(head -n -1 <<<"$out")" token)
  out=$(curl -sS -X POST "$idapi/invitations/accept" -H 'content-type: application/json' \
    -d "{\"token\":\"$invite_token\",\"password\":\"$password\",\"full_name\":\"E2E Client\"}" -w '\n%{http_code}')
  client_token=$(json_field "$(head -n -1 <<<"$out")" token)
  if [ -z "$client_token" ]; then
    echo "FAIL the client accepts: $out"; failures=$((failures + 1)); return
  fi
  echo "ok   the client accepts the invitation"

  out=$(authed GET "$api/workspaces/$workspace" "$client_token"); code=$(tail -1 <<<"$out")
  if [ "$code" == "200" ] && [[ "$(head -n -1 <<<"$out")" == *'"milestones_completed":1'* ]]; then
    echo "ok   the client lists the project: 1 of 3 milestones completed"
  else
    echo "FAIL the client lists the project: $code $out"; failures=$((failures + 1))
  fi
  out=$(authed GET "$api/$project" "$client_token")
  [[ "$(tail -1 <<<"$out")" == "200" ]] && echo "ok   the client reads the project -> 200" \
    || { echo "FAIL the client reads the project: $out"; failures=$((failures + 1)); }
  out=$(authed GET "$api/$project/updates" "$client_token")
  if [[ "$(tail -1 <<<"$out")" == "200" && "$(head -n -1 <<<"$out")" == *'"media":[{"id":"'$media'"'* ]]; then
    echo "ok   the client reads the feed with the photo"
  else
    echo "FAIL the client reads the feed: $out"; failures=$((failures + 1))
  fi
  download=$(curl -sS -o /dev/null -w '%{http_code}' -H "authorization: Bearer $client_token" "$api/media/$media/download")
  [[ "$download" == "200" ]] && echo "ok   the client downloads the photo -> 200" \
    || { echo "FAIL the client downloads the photo: $download"; failures=$((failures + 1)); }

  out=$(authed POST "$api/workspaces/$workspace" "$client_token" '{"name":"Client Plot","planned_budget":"900000.00","currency":"NGN","start_date":"2026-03-01","target_completion_date":"2027-01-31"}')
  [[ "$(tail -1 <<<"$out")" == "403" ]] \
    && echo "ok   an invited project client cannot create another project -> 403" \
    || { echo "FAIL invited client created a project: $out"; failures=$((failures + 1)); }
  out=$(authed PATCH "$api/$project" "$client_token" '{"planned_budget":"950000.00","target_completion_date":"2027-02-28"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"planned_budget":"950000.00"'* || "$body" != *'"target_completion_date":"2027-02-28"'* ]]; then
    echo "FAIL client edits project ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   project client edits budget and target dates -> 200"
  fi
  out=$(authed PATCH "$api/$project" "$client_token" '{"name":""}')
  [[ "$(tail -1 <<<"$out")" == "400" && "$(head -n -1 <<<"$out")" == *'"code":"bad_request"'* ]] \
    && echo "ok   a bad client project edit -> 400 after authorization" \
    || { echo "FAIL bad client project edit: $out"; failures=$((failures + 1)); }

  local together; together=$(mktemp --suffix=.png)
  echo 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' | base64 -d > "$together"
  out=$(curl -sS -X POST "$api/$project/updates" -H "authorization: Bearer $token" \
    -F "update={\"title\":\"Week 5\",\"body\":\"Roof trusses set.\",\"milestone_id\":\"$third\"};type=application/json" \
    -F "file=@$together;filename=roof.png;type=image/png" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  local together_media; together_media=$(grep -oE '/media/[0-9a-f-]{36}/download' <<<"$body" | head -1 | cut -d/ -f3)
  if [ "$code" != "201" ] || [ -z "$together_media" ] || [[ "$body" != *'"title":"Week 5"'* || "$body" != *'"file_name":"roof.png"'* ]]; then
    echo "FAIL an update with its file in one request ($code): $body"; failures=$((failures + 1)); rm -f "$together"; return
  fi
  echo "ok   POST .../updates with the update and one file -> 201 with the attachment"
  out=$(curl -sS -X POST "$api/$project/updates" -H "authorization: Bearer $token" \
    -F 'update={"title":"Bad","body":"x"};type=application/json' \
    -F "file=@$together;filename=fake.pdf;type=application/pdf" -w '\n%{http_code}')
  if [ "$(tail -1 <<<"$out")" != "400" ]; then
    echo "FAIL a file that is not what it says must refuse the whole request: $out"; failures=$((failures + 1))
  else
    echo "ok   one wrong file in the request -> 400, nothing stored"
  fi
  rm -f "$together"
  out=$(authed DELETE "$api/media/$together_media" "$token")
  if [ "$(tail -1 <<<"$out")" != "204" ]; then
    echo "FAIL delete: $out"; failures=$((failures + 1))
  else
    echo "ok   DELETE .../media/$together_media -> 204"
  fi
  download=$(curl -sS -o /dev/null -w '%{http_code}' -H "authorization: Bearer $token" "$api/media/$together_media/download")
  [[ "$download" == "404" ]] && echo "ok   the deleted attachment -> 404" \
    || { echo "FAIL a deleted attachment must be gone: $download"; failures=$((failures + 1)); }
  out=$(authed DELETE "$api/media/$together_media" "$token")
  [[ "$(tail -1 <<<"$out")" == "404" ]] && echo "ok   deleting it again -> 404" \
    || { echo "FAIL deleting twice must be 404: $out"; failures=$((failures + 1)); }

  local refused=0
  while read -r method path data; do
    out=$(authed "$method" "$path" "$client_token" "$data")
    [ "$(tail -1 <<<"$out")" == "403" ] || { refused=$((refused + 1)); echo "  $method $path -> $(tail -1 <<<"$out")"; }
  done <<ROUTES
POST $api/$project/milestones {"title":"x"}
PATCH $api/$project/milestones/$first {}
PUT $api/$project/milestones/order {"milestone_ids":[]}
POST $api/$project/updates {"title":"x","body":"y"}
ROUTES
  if [ "$refused" -eq 0 ]; then
    echo "ok   every reporting write by the client -> 403"
  else
    echo "FAIL $refused reporting write(s) by the client were not refused"; failures=$((failures + 1))
  fi

  out=$(authed PATCH "$api/$project" "$client_token" '{"status":"completed"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  [[ "$code" == "200" && "$body" == *'"status":"completed"'* ]] && echo "ok   project client marks the project completed -> 200" \
    || { echo "FAIL client completes project ($code): $body"; failures=$((failures + 1)); }
  out=$(authed PATCH "$api/$project" "$client_token" '{"status":"archived"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  [[ "$code" == "200" && "$body" == *'"status":"archived"'* ]] && echo "ok   project client archives the project -> 200" \
    || { echo "FAIL client archives project ($code): $body"; failures=$((failures + 1)); }

  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$other_email\",\"password\":\"$password\",\"full_name\":\"E2E Other\",\"workspace_name\":\"Other Homes\",\"starting_role\":\"developer\"}")
  local other_token; other_token=$(json_field "$out" token)
  out=$(authed GET "$api/workspaces/$workspace" "$other_token")
  [[ "$(tail -1 <<<"$out")" == "404" ]] && echo "ok   a non-member gets 404" \
    || { echo "FAIL a non-member must get 404: $out"; failures=$((failures + 1)); }

  authed POST "$idapi/logout" "$client_token" > /dev/null
  out=$(authed GET "$api/workspaces/$workspace" "$client_token")
  [[ "$(tail -1 <<<"$out")" == "401" ]] && echo "ok   a logged-out session gets 401 on projects" \
    || { echo "FAIL a logged-out session must get 401: $out"; failures=$((failures + 1)); }
}

asset_import() {
  local stamp="$(date +%s%N)" password='correct horse battery staple'
  local owner_email="e2e-import-$stamp@example.com" other_email="e2e-import-other-$stamp@example.com"
  local idapi="$base/api/v1/identity" api="$base/api/v1/assets"
  local out code body token workspace batch csv empty
  csv=$(mktemp --suffix=.csv); empty=$(mktemp)

  printf 'name,asset_type,location,size,bedrooms,bathrooms\nImport One,residential,Lekki,100,2,1\nBad,house,,,,\n' > "$csv"
  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$owner_email\",\"password\":\"$password\",\"full_name\":\"E2E Import Owner\",\"workspace_name\":\"Import Homes\",\"starting_role\":\"client\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); token=$(json_field "$body" token)
  workspace=$(json_field "$(grep -oE '"memberships":\[.*' <<<"$body" | head -1)" workspace_id)
  if [ "$code" != "201" ] || [ -z "$token" ] || [ -z "$workspace" ]; then
    echo "FAIL import register ($code): $body"; failures=$((failures + 1)); rm -f "$csv" "$empty"; return
  fi

  out=$(curl -sS -X POST "$api/workspaces/$workspace/import" -H "authorization: Bearer $token" \
    -F "file=@$csv;filename=assets.csv;type=text/csv" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); batch=$(json_field "$body" batch_id)
  if [ "$code" != "201" ] || [ -z "$batch" ] || [[ "$body" != *'"format":"csv"'* || "$body" != *'"status":"previewed"'* || "$body" != *'"total_rows":2'* || "$body" != *'"valid_count":1'* || "$body" != *'"failed_count":1'* || "$body" != *'"row":3'* || "$body" == *storage_key* ]]; then
    echo "FAIL import dry run ($code): $body"; failures=$((failures + 1)); rm -f "$csv" "$empty"; return
  fi
  echo "ok   POST /assets/workspaces/$workspace/import -> 201 previewed batch with row errors"

  out=$(curl -sS -D "$empty" -o "$csv.downloaded" -w '%{http_code} %{content_type}' -H "authorization: Bearer $token" "$api/imports/$batch/download")
  if [ "$out" != "200 text/csv" ] || ! cmp -s "$csv" "$csv.downloaded" || ! grep -qi 'attachment; filename="assets.csv"' "$empty"; then
    echo "FAIL import download: $out"; failures=$((failures + 1))
  else
    echo "ok   GET /assets/imports/$batch/download -> 200 text/csv, the exact stored bytes"
  fi
  rm -f "$csv.downloaded"

  out=$(authed POST "$api/workspaces/$workspace/import/$batch/commit" "$token")
  [[ "$(tail -1 <<<"$out")" == "400" && "$(head -n -1 <<<"$out")" == *'skip_invalid=true'* ]] \
    && echo "ok   committing invalid rows without skip_invalid -> 400" \
    || { echo "FAIL import commit without skip: $out"; failures=$((failures + 1)); }
  out=$(authed POST "$api/workspaces/$workspace/import/$batch/commit?skip_invalid=true" "$token")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"status":"committed"'* || "$body" != *'"committed_at":"2'* || "$body" != *'"valid_count":1'* ]]; then
    echo "FAIL import commit ($code): $body"; failures=$((failures + 1)); rm -f "$csv" "$empty"; return
  fi
  echo "ok   POST /assets/workspaces/$workspace/import/$batch/commit?skip_invalid=true -> 200 committed"

  out=$(authed GET "$api/workspaces/$workspace" "$token"); body=$(head -n -1 <<<"$out")
  if [ "$(grep -oE '"import_batch_id":"'$batch'"' <<<"$body" | wc -l)" -eq 1 ] && [[ "$body" == *'"name":"Import One"'* && "$body" == *'"source_type":"external_direct"'* ]]; then
    echo "ok   imported asset is stamped with import_batch_id and linked to the batch"
  else
    echo "FAIL imported asset body: $body"; failures=$((failures + 1))
  fi
  out=$(authed GET "$api/workspaces/$workspace/imports" "$token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"batch_id":"'$batch'"'* || "$body" != *'"status":"committed"'* || "$body" != *'"original_file_name":"assets.csv"'* ]]; then
    echo "FAIL import history ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   GET /assets/workspaces/$workspace/imports lists the committed batch"
  fi
  out=$(authed POST "$api/workspaces/$workspace/import/$batch/commit?skip_invalid=true" "$token")
  [[ "$(tail -1 <<<"$out")" == "409" && "$(head -n -1 <<<"$out")" == *'import has already been committed'* ]] \
    && echo "ok   committing the same batch again -> 409" \
    || { echo "FAIL double import commit: $out"; failures=$((failures + 1)); }

  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$other_email\",\"password\":\"$password\",\"full_name\":\"Other\",\"workspace_name\":\"Other\",\"starting_role\":\"developer\"}" -w '\n%{http_code}')
  local other_token; other_token=$(json_field "$(head -n -1 <<<"$out")" token)
  out=$(authed GET "$api/workspaces/$workspace/imports" "$other_token")
  [[ "$(tail -1 <<<"$out")" == "404" ]] && echo "ok   import history from a non-member -> 404" \
    || { echo "FAIL import non-member: $out"; failures=$((failures + 1)); }
  rm -f "$csv" "$empty"
}

assets() {
  local stamp="$(date +%s%N)" password='correct horse battery staple'
  local owner_email="e2e-assets-owner-$stamp@example.com" client_email="e2e-assets-client-$stamp@example.com" tenant_email="e2e-assets-tenant-$stamp@example.com"
  local idapi="$base/api/v1/identity" papi="$base/api/v1/projects" api="$base/api/v1/assets"
  local out code body token workspace project client_token tenant_token asset second deed_id manual_id
  local pdf png

  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$owner_email\",\"password\":\"$password\",\"full_name\":\"E2E Asset Owner\",\"workspace_name\":\"Asset Homes\",\"starting_role\":\"client\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); token=$(json_field "$body" token)
  workspace=$(json_field "$(grep -oE '"memberships":\[.*' <<<"$body" | head -1)" workspace_id)
  if [ "$code" != "201" ] || [ -z "$token" ] || [ -z "$workspace" ]; then
    echo "FAIL assets register ($code): $body"; failures=$((failures + 1)); return
  fi

  project=$(authed POST "$papi/workspaces/$workspace" "$token" '{"name":"Asset Villa","planned_budget":"700000.00","currency":"NGN","start_date":"2026-04-01","target_completion_date":"2027-03-31"}' | head -n -1 | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
  out=$(authed PATCH "$papi/$project" "$token" '{"status":"completed"}')
  if [ -z "$project" ] || [ "$(tail -1 <<<"$out")" != "200" ]; then
    echo "FAIL assets project setup: $out"; failures=$((failures + 1)); return
  fi
  out=$(authed POST "$idapi/workspaces/$workspace/invitations" "$token" "{\"email\":\"$client_email\",\"role\":\"client\",\"scope_type\":\"project\",\"scope_id\":\"$project\"}")
  local invite_token; invite_token=$(json_field "$(head -n -1 <<<"$out")" token)
  out=$(curl -sS -X POST "$idapi/invitations/accept" -H 'content-type: application/json' \
    -d "{\"token\":\"$invite_token\",\"password\":\"$password\",\"full_name\":\"E2E Asset Client\"}" -w '\n%{http_code}')
  client_token=$(json_field "$(head -n -1 <<<"$out")" token)
  if [ -z "$client_token" ]; then
    echo "FAIL assets client accept: $out"; failures=$((failures + 1)); return
  fi

  out=$(authed POST "$api/handover/$project" "$token" '{}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); asset=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$asset" ] || [[ "$body" != *'"source_type":"project_handover"'* || "$body" != *'"source_project_id":"'$project'"'* || "$body" != *'"name":"Asset Villa"'* ]]; then
    echo "FAIL project handover ($code): $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /assets/handover/$project -> 201 project_handover asset"
  out=$(authed POST "$api/handover/$project" "$token" '{}')
  if [ "$(tail -1 <<<"$out")" != "409" ] || [[ "$(head -n -1 <<<"$out")" != *'Project has already been handed over'* ]]; then
    echo "FAIL double handover: $out"; failures=$((failures + 1))
  else
    echo "ok   handing over the same project twice -> 409"
  fi
  out=$(authed GET "$api/projects/$project/asset" "$token"); body=$(head -n -1 <<<"$out")
  [[ "$body" == *'"asset_id":"'$asset'"'* ]] && echo "ok   project handover lookup returns the asset id" \
    || { echo "FAIL project asset lookup: $out"; failures=$((failures + 1)); }
  out=$(authed GET "$api/$asset" "$client_token")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"source_project_id":"'$project'"'* ]]; then
    echo "FAIL project client asset grant ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   project client receives ASSET-scoped access after handover"
  fi
  out=$(authed GET "$api/workspaces/$workspace" "$client_token"); body=$(head -n -1 <<<"$out")
  [[ "$(grep -oE '"source_type":"project_handover"' <<<"$body" | wc -l)" -eq 1 ]] \
    && echo "ok   project client lists the handed-over asset" \
    || { echo "FAIL project client asset list: $out"; failures=$((failures + 1)); }

  out=$(authed POST "$api/workspaces/$workspace/external" "$token" '{"name":"Palm Court","asset_type":"residential","location":"Victoria Island","size":120.5,"bedrooms":3,"bathrooms":2}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); second=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$second" ] || [[ "$body" != *'"source_type":"external_direct"'* || "$body" != *'"asset_type":"residential"'* ]]; then
    echo "FAIL external asset ($code): $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /assets/workspaces/$workspace/external -> 201 external_direct asset"

  pdf=$(mktemp --suffix=.pdf); png=$(mktemp --suffix=.png)
  printf '%%PDF-1.7 title deed' > "$pdf"
  echo 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' | base64 -d > "$png"
  out=$(curl -sS -X POST "$api/$second/documents" -H "authorization: Bearer $token" \
    -F 'document={"title":"Title Deed","category":"title_deed","visible_to_tenant":false};type=application/json' \
    -F "file=@$pdf;filename=deed.pdf;type=application/pdf" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); deed_id=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$deed_id" ] || [[ "$body" != *'"category":"title_deed"'* || "$body" != *'"visible_to_tenant":false'* || "$body" == *storage_key* ]]; then
    echo "FAIL title deed upload ($code): $body"; failures=$((failures + 1)); rm -f "$pdf" "$png"; return
  fi
  out=$(curl -sS -X POST "$api/$second/documents" -H "authorization: Bearer $token" \
    -F 'document={"title":"Manual","category":"manual","visible_to_tenant":true};type=application/json' \
    -F "file=@$png;filename=manual.png;type=image/png" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); manual_id=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$manual_id" ] || [[ "$body" != *'"category":"manual"'* || "$body" != *'"visible_to_tenant":true'* ]]; then
    echo "FAIL manual upload ($code): $body"; failures=$((failures + 1)); rm -f "$pdf" "$png"; return
  fi
  echo "ok   owner uploads a private title deed and a tenant-visible manual"

  out=$(authed POST "$idapi/workspaces/$workspace/invitations" "$token" "{\"email\":\"$tenant_email\",\"role\":\"tenant\",\"scope_type\":\"asset\",\"scope_id\":\"$second\"}")
  local tenant_invite; tenant_invite=$(json_field "$(head -n -1 <<<"$out")" token)
  out=$(curl -sS -X POST "$idapi/invitations/accept" -H 'content-type: application/json' \
    -d "{\"token\":\"$tenant_invite\",\"password\":\"$password\",\"full_name\":\"E2E Asset Tenant\"}" -w '\n%{http_code}')
  tenant_token=$(json_field "$(head -n -1 <<<"$out")" token)
  if [ -z "$tenant_token" ]; then
    echo "FAIL tenant accept: $out"; failures=$((failures + 1)); rm -f "$pdf" "$png"; return
  fi
  echo "ok   tenant accepts an asset-scoped invitation"

  out=$(authed GET "$api/$second/documents" "$tenant_token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"id":"'$manual_id'"'* || "$body" == *'"id":"'$deed_id'"'* ]]; then
    echo "FAIL tenant document list ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   tenant lists only the tenant-visible manual"
  fi
  out=$(curl -sS -o "$png.downloaded" -w '%{http_code} %{content_type}' -H "authorization: Bearer $tenant_token" "$api/documents/$manual_id/download")
  if [ "$out" != "200 image/png" ] || ! cmp -s "$png" "$png.downloaded"; then
    echo "FAIL tenant manual download: $out"; failures=$((failures + 1))
  else
    echo "ok   tenant downloads the manual -> 200 image/png, the same bytes"
  fi
  out=$(curl -sS -o /dev/null -w '%{http_code}' -H "authorization: Bearer $tenant_token" "$api/documents/$deed_id/download")
  [[ "$out" == "403" || "$out" == "404" ]] && echo "ok   tenant cannot download the private title deed -> $out" \
    || { echo "FAIL tenant title deed download: $out"; failures=$((failures + 1)); }
  out=$(authed GET "$api/workspaces/$workspace" "$tenant_token"); body=$(head -n -1 <<<"$out")
  if [[ "$(grep -oE '"id":"[0-9a-f-]{36}"' <<<"$body" | wc -l)" -eq 1 && "$body" != *'"id":"'$asset'"'* ]]; then
    echo "ok   tenant sees only the invited asset, not the other workspace asset"
  else
    echo "FAIL tenant asset isolation: $out"; failures=$((failures + 1))
  fi
  out=$(authed GET "$api/$asset" "$tenant_token")
  [[ "$(tail -1 <<<"$out")" == "403" ]] && echo "ok   tenant cannot read another asset -> 403" \
    || { echo "FAIL tenant other asset: $out"; failures=$((failures + 1)); }
  out=$(authed GET "$papi/workspaces/$workspace" "$tenant_token")
  [[ "$(tail -1 <<<"$out")" == "403" ]] && echo "ok   tenant cannot access build projects -> 403" \
    || { echo "FAIL tenant build projects: $out"; failures=$((failures + 1)); }
  rm -f "$pdf" "$png" "$png.downloaded"
}

ledger() {
  local stamp="$(date +%s%N)" password='correct horse battery staple'
  local email="e2e-ledger-dev-$stamp@example.com" client_email="e2e-ledger-client-$stamp@example.com"
  local other_email="e2e-ledger-other-$stamp@example.com"
  local papi="$base/api/v1/projects" api="$base/api/v1/ledger" idapi="$base/api/v1/identity"
  local out code body token workspace project milestone client_token outsider_token
  local tx photo

  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$email\",\"password\":\"$password\",\"full_name\":\"E2E Ledger Dev\",\"workspace_name\":\"E2E Ledger Homes\",\"starting_role\":\"developer\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  token=$(json_field "$body" token); workspace=$(json_field "$(grep -oE '"memberships":\[.*' <<<"$body" | head -1)" workspace_id)
  if [ "$code" != "201" ] || [ -z "$token" ] || [ -z "$workspace" ]; then
    echo "FAIL ledger register ($code): $body"; failures=$((failures + 1)); return
  fi

  project=$(authed POST "$papi/workspaces/$workspace" "$token" '{"name":"Ledger Villa","planned_budget":"1000000.00","currency":"NGN","start_date":"2026-03-01","target_completion_date":"2026-12-15"}' | head -n -1 | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
  milestone=$(authed POST "$papi/$project/milestones" "$token" '{"title":"Foundation"}' | head -n -1 | grep -oE '"id":"[^"]+"' | head -1 | cut -d'"' -f4)
  if [ -z "$project" ] || [ -z "$milestone" ]; then
    echo "FAIL ledger project setup: $project $milestone"; failures=$((failures + 1)); return
  fi

  out=$(authed POST "$idapi/workspaces/$workspace/invitations" "$token" "{\"email\":\"$client_email\",\"role\":\"client\",\"scope_type\":\"project\",\"scope_id\":\"$project\"}")
  local invite_token; invite_token=$(json_field "$(head -n -1 <<<"$out")" token)
  out=$(curl -sS -X POST "$idapi/invitations/accept" -H 'content-type: application/json' \
    -d "{\"token\":\"$invite_token\",\"password\":\"$password\",\"full_name\":\"E2E Ledger Client\"}" -w '\n%{http_code}')
  client_token=$(json_field "$(head -n -1 <<<"$out")" token)
  out=$(curl -sS -X POST "$idapi/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$other_email\",\"password\":\"$password\",\"full_name\":\"E2E Ledger Other\",\"workspace_name\":\"Other Ledger\",\"starting_role\":\"developer\"}")
  outsider_token=$(json_field "$out" token)
  if [ -z "$client_token" ] || [ -z "$outsider_token" ]; then
    echo "FAIL ledger members: client=$client_token other=$outsider_token"; failures=$((failures + 1)); return
  fi

  photo=$(mktemp --suffix=.png)
  echo 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' | base64 -d > "$photo"

  out=$(curl -sS -X POST "$api/projects/$project/transactions" -H "authorization: Bearer $client_token" \
    -F "transaction={\"amount\":\"500000.00\",\"currency\":\"NGN\",\"direction\":\"payment_in\",\"payment_reference\":\"BANK-REF-1\",\"description\":\"First transfer\",\"paid_at\":\"2026-03-01\",\"milestone_id\":\"$milestone\"};type=application/json" \
    -F "proof=@$photo;filename=receipt.png;type=image/png" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); tx=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$tx" ]; then
    echo "FAIL ledger log ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  [[ "$body" == *'"status":"pending"'* && "$body" == *'"file_name":"receipt.png"'* ]] \
    && echo "ok   POST /api/v1/ledger/projects/$project/transactions -> 201, pending with a proof" \
    || { echo "FAIL ledger log body: $body"; failures=$((failures + 1)); }

  out=$(authed GET "$api/projects/$project/summary" "$client_token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"planned_budget":"1000000.00"'* || "$body" != *'"verified_paid":"0.00"'* || "$body" != *'"pending_amount":"500000.00"'* || "$body" != *'"pending_count":1'* ]]; then
    echo "FAIL summary while pending ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   GET /projects/$project/summary -> pending 500000.00, verified 0.00"
  fi

  out=$(authed POST "$api/transactions/$tx/verify" "$client_token")
  if [ "$(tail -1 <<<"$out")" != "409" ]; then
    echo "FAIL the creator must not verify their own entry: $out"; failures=$((failures + 1))
  else
    echo "ok   the client verifying their own entry -> 409"
  fi

  out=$(authed POST "$api/transactions/$tx/dispute" "$token" '{"reason":"wrong bank reference"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"status":"disputed"'* || "$body" != *'"dispute_reason":"wrong bank reference"'* ]]; then
    echo "FAIL ledger dispute ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  echo "ok   POST /transactions/$tx/dispute -> 200, disputed with the reason"

  out=$(authed PATCH "$api/transactions/$tx/resubmit" "$client_token" '{"amount":"650000.00","payment_reference":"BANK-REF-2","description":"Corrected transfer","paid_at":"2026-03-02"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"status":"pending"'* || "$body" != *'"payment_reference":"BANK-REF-2"'* || "$body" != *'"amount":"650000.00"'* ]]; then
    echo "FAIL ledger resubmit ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  echo "ok   PATCH /transactions/$tx/resubmit -> 200, pending with the amended reference"

  out=$(authed POST "$api/transactions/$tx/verify" "$token")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"status":"verified"'* || "$body" != *'"acknowledged_by_role":"developer"'* ]]; then
    echo "FAIL ledger verify ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  echo "ok   POST /transactions/$tx/verify -> 200, verified and acknowledged"

  out=$(authed GET "$api/projects/$project/summary" "$token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *'"verified_paid":"650000.00"'* || "$body" != *'"pending_amount":"0.00"'* || "$body" != *'"remaining_budget":"350000.00"'* || "$body" != *'"percent_funded":65'* || "$body" != *'"verified_count":1'* ]]; then
    echo "FAIL summary after verify ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  echo "ok   GET /projects/$project/summary -> verified 650000.00, remaining 350000.00"

  out=$(authed POST "$api/projects/$project/transactions" "$client_token" '{"amount":"100.00","currency":"NGN","direction":"payment_in","payment_reference":"VOID-REF","description":"Mistake","paid_at":"2026-03-03"}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out"); local voided_tx; voided_tx=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$voided_tx" ]; then
    echo "FAIL ledger voided setup ($code): $body"; failures=$((failures + 1)); rm -f "$photo"; return
  fi
  out=$(authed POST "$api/transactions/$voided_tx/void" "$client_token")
  [[ "$(tail -1 <<<"$out")" == "200" ]] || { echo "FAIL ledger void: $out"; failures=$((failures + 1)); }
  out=$(authed GET "$api/projects/$project/summary" "$client_token"); body=$(head -n -1 <<<"$out")
  [[ "$body" == *'"voided_count":1'* && "$body" == *'"verified_paid":"650000.00"'* ]] \
    && echo "ok   a voided entry is counted and changes no money sum" \
    || { echo "FAIL voided summary: $body"; failures=$((failures + 1)); }

  out=$(curl -sS -w '\n%{http_code} %{content_type}' -H "authorization: Bearer $client_token" "$api/projects/$project/audit-pack?include_voided=false")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200 application/json" ] || [[ "$body" != *'"project_name":"Ledger Villa"'* || "$body" != *'"requested_by":"E2E Ledger Client"'* || "$body" != *'"verified_paid":"650000.00"'* || "$body" != *'"created_by_name":"E2E Ledger Client"'* || "$body" != *'"acknowledged_by_name":"E2E Ledger Dev"'* || "$body" != *'"event_type":"verified"'* || "$body" == *'VOID-REF'* ]]; then
    echo "FAIL audit pack ($code): $body"; failures=$((failures + 1))
  else
    echo "ok   GET /projects/$project/audit-pack -> 200 JSON with totals, names, events and no voided row"
  fi
  out=$(authed GET "$api/projects/$project/audit-pack?include_voided=true" "$client_token"); body=$(head -n -1 <<<"$out")
  [[ "$body" == *'VOID-REF'* ]] \
    && echo "ok   audit-pack include_voided=true adds the voided row" \
    || { echo "FAIL include_voided audit pack"; failures=$((failures + 1)); }
  out=$(authed GET "$api/projects/$project/audit-pack?include_voided=true&status=verified" "$client_token"); body=$(head -n -1 <<<"$out")
  if [[ "$body" == *'BANK-REF-2'* && "$body" != *'VOID-REF'* ]]; then
    echo "ok   audit-pack status=verified filters the rows"
  else
    echo "FAIL audit-pack status filter: $body"; failures=$((failures + 1))
  fi
  got=$(curl -sS -o /dev/null -w '%{http_code}' "$api/projects/$project/audit-pack")
  [[ "$got" == "401" ]] && echo "ok   audit-pack without a session -> 401" || { echo "FAIL audit-pack without session: $got"; failures=$((failures + 1)); }
  got=$(curl -sS -o /dev/null -w '%{http_code}' -H "authorization: Bearer $outsider_token" "$api/projects/$project/audit-pack")
  [[ "$got" == "404" ]] && echo "ok   audit-pack from outside the workspace -> 404" || { echo "FAIL audit-pack outside workspace: $got"; failures=$((failures + 1)); }

  got=$(curl -sS -o /dev/null -w '%{http_code}' "$api/projects/$project/summary")
  [[ "$got" == "401" ]] && echo "ok   summary without a session -> 401" || { echo "FAIL summary without session: $got"; failures=$((failures + 1)); }

  out=$(authed POST "$api/transactions/$tx/void" "$client_token")
  [[ "$(tail -1 <<<"$out")" == "409" ]] && echo "ok   a verified entry refuses void -> 409" \
    || { echo "FAIL a verified entry must refuse void: $out"; failures=$((failures + 1)); }
  out=$(authed POST "$api/transactions/$tx/dispute" "$token" '{"reason":"again"}')
  [[ "$(tail -1 <<<"$out")" == "409" ]] && echo "ok   a verified entry refuses a second dispute -> 409" \
    || { echo "FAIL a verified entry must refuse dispute: $out"; failures=$((failures + 1)); }
  out=$(authed PATCH "$api/transactions/$tx/resubmit" "$client_token" '{"payment_reference":"X"}')
  [[ "$(tail -1 <<<"$out")" == "409" ]] && echo "ok   a verified entry refuses resubmit -> 409" \
    || { echo "FAIL a verified entry must refuse resubmit: $out"; failures=$((failures + 1)); }

  out=$(authed GET "$api/transactions/$tx" "$token"); code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  local types; types=$(grep -oE '"event_type":"[^"]+"' <<<"$body" | cut -d'"' -f4 | paste -sd, -)
  if [ "$code" != "200" ] || [ "$types" != "created,disputed,resubmitted,verified" ]; then
    echo "FAIL ledger detail events ($code): $types / $body"; failures=$((failures + 1))
  else
    echo "ok   GET /transactions/$tx -> 200, four events in order: $types"
  fi

  out=$(authed GET "$api/projects/$project/transactions?status=verified" "$client_token"); code=$(tail -1 <<<"$out")
  [[ "$code" == "200" && "$(head -n -1 <<<"$out")" == *"\"id\":\"$tx\""* ]] \
    && echo "ok   GET ledger list?status=verified -> 200 with the entry" \
    || { echo "FAIL ledger list: $code $out"; failures=$((failures + 1)); }

  local got; got=$(curl -sS -o "$photo.downloaded" -w '%{http_code} %{content_type}' -H "authorization: Bearer $client_token" "$api/transactions/$tx/proof")
  if [ "$got" != "200 image/png" ] || ! cmp -s "$photo" "$photo.downloaded"; then
    echo "FAIL ledger proof download: $got"; failures=$((failures + 1))
  else
    echo "ok   GET /transactions/$tx/proof -> 200 image/png, the same bytes"
  fi
  got=$(curl -sS -o /dev/null -w '%{http_code}' "$api/transactions/$tx/proof")
  [[ "$got" == "401" ]] && echo "ok   proof without a session -> 401" \
    || { echo "FAIL proof without a session: $got"; failures=$((failures + 1)); }
  got=$(curl -sS -o /dev/null -w '%{http_code}' -H "authorization: Bearer $outsider_token" "$api/transactions/$tx/proof")
  [[ "$got" == "404" ]] && echo "ok   proof from outside the workspace -> 404" \
    || { echo "FAIL proof from outside the workspace: $got"; failures=$((failures + 1)); }
  rm -f "$photo" "$photo.downloaded"
}

client_owner
projects
ledger
assets
asset_import

if [ $failures -ne 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all checks passed"
