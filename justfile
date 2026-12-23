set dotenv-load := true

# write .env from .env.example with a random password; never replaces .env
setup:
    #!/usr/bin/env bash
    set -euo pipefail
    umask 077
    if [ -e .env ]; then
        echo '.env already exists; not replacing it' >&2
        exit 1
    fi
    password="$(openssl rand -hex 32)"
    sed "s/change-me/${password}/g" .env.example > .env
    echo 'wrote .env'

# start Postgres (:5333) and Redis (:6380); wait for both healthchecks
stack-up:
    docker compose up -d --wait

# stop the stack; the volumes are kept
stack-down:
    docker compose down

# stop the stack and delete its volumes
stack-reset:
    docker compose down --volumes

# install the ui dependencies
ui-install:
    npm --prefix ui install

# svelte-check and tsc
ui-check:
    npm --prefix ui run check

# vitest
ui-test:
    npm --prefix ui run test

# write ui/dist; the server embeds it
ui-build:
    npm --prefix ui run build

# vite dev server on :5173; proxies /api to :4000
dev-ui:
    npm --prefix ui run dev

# debug server; extra flags go to the server, e.g. just dev --host 0.0.0.0
dev *args:
    cargo run -p propty-server -- {{args}}

# release binary with the UI embedded; fails without ui/dist
build: ui-build
    cargo build --release -p propty-server

# database tests run only with TEST_DATABASE_URL; every target runs even if one fails
test:
    cargo test --workspace --no-fail-fast

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

lint:
    cargo clippy --workspace --all-targets -- -D warnings

# checks against a running server
e2e url="http://127.0.0.1:4000":
    bash scripts/e2e.sh {{url}}

verify: fmt-check lint test ui-check ui-test
