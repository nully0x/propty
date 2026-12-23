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

if [ "$failures" -ne 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all checks passed"
