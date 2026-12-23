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

# authed METHOD PATH TOKEN [JSON] -> body, then the status code on the last line
authed() {
  local method="$1" path="$2" token="$3" data="${4:-}"
  { curl -sS -X "$method" "$base$path" -H "authorization: Bearer $token" \
    -H 'content-type: application/json' ${data:+-d "$data"} -w '\n%{http_code}' || true; }
}

identity() {
  echo "--- identity ---"
  local stamp="$(date +%s)" password='correct horse battery staple'
  local email="e2e-$stamp@example.com" other_email="e2e-other-$stamp@example.com"
  local out code body token other_token workspace invitation invite_token

  out=$(curl -sS -X POST "$base/api/v1/identity/auth/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$email\",\"password\":\"$password\",\"full_name\":\"E2E User\"}" -w '\n%{http_code}')
  token=$(json_field "$(head -n -1 <<<"$out")" token)
  if [ "$(tail -1 <<<"$out")" != "201" ] || [ -z "$token" ]; then
    echo "FAIL register: $out"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /api/v1/identity/auth/register -> 201"

  out=$(authed GET /api/v1/identity/auth/me "$token")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *"\"email\":\"$email\""* ]]; then
    echo "FAIL me: $code $body"; failures=$((failures + 1))
  else
    echo "ok   GET /api/v1/identity/auth/me -> 200 $email"
  fi

  out=$(curl -sS -X POST "$base/api/v1/identity/auth/login" -H 'content-type: application/json' \
    -d "{\"email\":\"$email\",\"password\":\"wrong\"}" -w '\n%{http_code}')
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "401" ] || [[ "$body" != *'"code":"unauthorized"'* ]]; then
    echo "FAIL login with a wrong password: $code $body"; failures=$((failures + 1))
  else
    echo "ok   POST /api/v1/identity/auth/login (wrong password) -> 401"
  fi

  out=$(authed POST /api/v1/identity/workspaces "$token" "{\"name\":\"E2E\",\"slug\":\"e2e-$stamp\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  workspace=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$workspace" ]; then
    echo "FAIL create workspace: $code $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /api/v1/identity/workspaces -> 201"

  out=$(authed POST "/api/v1/identity/workspaces/$workspace/invitations" "$token" \
    "{\"email\":\"$other_email\",\"role\":\"client\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  invite_token=$(json_field "$body" token); invitation=$(json_field "$body" id)
  if [ "$code" != "201" ] || [ -z "$invite_token" ]; then
    echo "FAIL invite: $code $body"; failures=$((failures + 1)); return
  fi
  echo "ok   POST /api/v1/identity/workspaces/$workspace/invitations -> 201"

  out=$(curl -sS -X POST "$base/api/v1/identity/auth/register" -H 'content-type: application/json' \
    -d "{\"email\":\"$other_email\",\"password\":\"$password\",\"full_name\":\"E2E Other\"}")
  other_token=$(json_field "$out" token)
  out=$(authed POST /api/v1/identity/invitations/accept "$other_token" "{\"token\":\"$invite_token\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *"\"role\":\"client\""* ]]; then
    echo "FAIL accept: $code $body"; failures=$((failures + 1))
  else
    echo "ok   POST /api/v1/identity/invitations/accept -> 200 client"
  fi

  out=$(authed GET "/api/v1/identity/workspaces/$workspace/members" "$token")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "200" ] || [[ "$body" != *"$other_email"* ]]; then
    echo "FAIL members: $code $body"; failures=$((failures + 1))
  else
    echo "ok   GET /api/v1/identity/workspaces/$workspace/members -> 200"
  fi

  out=$(authed POST "/api/v1/identity/workspaces/$workspace/invitations" "$other_token" \
    "{\"email\":\"nobody-$stamp@example.com\",\"role\":\"client\"}")
  code=$(tail -1 <<<"$out"); body=$(head -n -1 <<<"$out")
  if [ "$code" != "403" ] || [[ "$body" != *'"code":"forbidden"'* ]]; then
    echo "FAIL a client must not invite: $code $body"; failures=$((failures + 1))
  else
    echo "ok   a client invites -> 403"
  fi

  out=$(authed DELETE "/api/v1/identity/invitations/$invitation" "$token")
  if [ "$(tail -1 <<<"$out")" != "404" ]; then
    echo "FAIL revoking an accepted invitation: $out"; failures=$((failures + 1))
  else
    echo "ok   DELETE an accepted invitation -> 404"
  fi

  out=$(authed POST /api/v1/identity/auth/logout "$other_token")
  out=$(authed GET /api/v1/identity/auth/me "$other_token")
  if [ "$(tail -1 <<<"$out")" != "401" ]; then
    echo "FAIL a logged-out session must be dead: $out"; failures=$((failures + 1))
  else
    echo "ok   logout then me -> 401"
  fi
}

identity

if [ "$failures" -ne 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all checks passed"
