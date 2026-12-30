# propty

## Branching

Before you start implementing, sync `main` with the remote: fetch, then on
`main` fast-forward only. If `main` has diverged from the remote, stop and
tell me instead of merging or rebasing.

Always start from the latest `main`. Check that the branch is in tandem
with what you are working on: it must contain the latest `main` and every
slice it builds on. When a prerequisite slice is not merged into `main`
yet, switch to that slice's branch and verify it contains the latest
`main`, then create the new branch from it; say which base you used. Never
branch from an older `main` or from a branch that is missing the work you
depend on.

## Build order

Build a feature in this order. Verify each step on the real stack before you
start the next one.

1. **API first.** Add the route, the service logic, and the migration. Update
   `docs/api.md` in the same change. Verify the endpoint with curl against a
   running server, then add the case to `scripts/e2e.sh`.
2. **UI second.** Wire the page to the endpoint in `ui/src/lib/api.ts`. Send
   the wire names of the server (`full_name`, not `fullName`). Render a
   snippet with `{@render children()}`; `{children}` prints the function
   source and svelte-check does not warn. Use the tokens and classes in
   `ui/src/app.css`. Do not add a color or a font outside that file.
   [docs/ui.md](docs/ui.md) is the reference: shell, tokens, components,
   primitives, and rules.
3. **E2E last.** Drive the real UI in a browser against the real backend:
   sign up, sign in, then the new flow through the forms. The page must show
   no error notice, no page error, and no failed request. A flow is done only
   after this step passes.

A unit test with the fake transport does not prove that a page works. The
fake answers every URL, so a test of an API call must assert the URL and the
exact JSON body.

## Stack for verification

- Server: `cargo run -p propty-server` from the repository root reads `.env`
  and listens on `:4000`. A debug build serves `ui/dist` from disk.
- UI: `yarn dev` serves `:5173` and proxies `/api` to `:4000`.
- Checks: `just lint`, `just test`, `just ui-check`, `just ui-test`. `just` is
  on PATH only inside `nix develop`, so run `nix develop -c just <recipe>`.
- Browser: `agent-browser --engine firefox --session <name>`. Firefox is on
  the machine and Chrome is not. Read `agent-browser skills get core` before
  the first command, and close the session at the end.
