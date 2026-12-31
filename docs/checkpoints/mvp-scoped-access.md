# MVP: Scoped access

Date: 2026-12-31.
Branch: `feat/mvp-scoped-access`, based on `fix/client-project-creation`
(which contains the client project-management fix) from `main` at
`d9d75c2`.

## Model

- One account owns one personal workspace. The owner is the only
  `workspace_admin` and cannot be invited or duplicated.
- The owner picks `developer` or `client` at sign-up. It is stored as
  `workspaces.owner_role`; the owner acts with that role on projects in
  their workspace.
- Operational roles are never workspace-scoped:
  - `developer` → project scope
  - `client` → project or asset scope
  - `property_manager`, `tenant` → asset scope
- Invited users receive a membership scoped to one project or asset. They
  cannot see other projects in the same workspace.
- Assets are carried as scopes now; asset directory validation and asset
  routes arrive in Slice 05.

## Authorization

| Caller | Project access |
| --- | --- |
| Workspace owner | all projects in their workspace; creates projects; edits/status; reports only when `owner_role` is developer |
| Project developer | only invited project; edits/status; milestones, updates, media; ledger |
| Project client | only invited project; edits/status; no reporting; ledger |
| Asset-scoped roles | 403 on build-mode project routes |
| Non-member | 404 `workspace not found` |

Ledger checks the project scope roles (and the owner's operating role) instead
of workspace roles alone. Invitation creation checks the caller's scope
coverage, the role/scope matrix, and that the project exists in the workspace
through `ScopeDirectoryPort`; an unknown project answers 404
`project not found`.

## Schema

The scoped-access schema is folded directly into `0001_identity_init.sql`
(the project is still in development; no backfill migration is kept):

- `membership_role` includes `workspace_admin`; `scope_type` is
  `workspace | project | asset`.
- `workspaces.owner_role` is `developer` or `client` and is not null.
- `memberships` and `invitations` enforce the role/scope matrix with check
  constraints.
- One `workspace_admin` membership per workspace, and a trigger requires it
  to be the workspace creator.

## Verification

- `nix develop -c just fmt-check lint test ui-check ui-test`: passed
  (core 15, http 2, identity 28+8+3+7, ledger 36+8+4+4, projects
  39+14+4+6+4, storage 4, server 33, UI 59 tests; clippy and svelte-check
  clean).
- `just e2e` against a freshly built debug server with Local storage and
  migrations=3: 93 checks
  passed, including client-owned registration/creation, project-scoped
  invites, cross-project isolation, missing-project invite 404, and the
  owner-developer ledger flow.
- Browser (Firefox): a client owner signed up, saw **New project**, created
  `MVP Villa`, had **Edit details** and status controls with Ledger controls,
  and no milestone/site-feed write controls. Invitations live on the project
  page, not Home; the owner invited a developer there and saw the pending
  invitation. The developer accepted, saw only that project, and had **Add
  milestone** and **Post update** controls.

## Not built yet

- Asset directory validation and asset routes (Slice 05): asset scopes are
  carried with an id but not directory-validated yet.
- Accepting an invitation for a new email creates only the scoped membership;
  the user does not automatically get a personal workspace from the invite
  flow.
- Higher-model review could not run in this harness.
