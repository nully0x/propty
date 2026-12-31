# propty documentation

- [API](api.md): every endpoint, its request and response shapes, its errors,
  and a curl walkthrough.
- [Architecture](architecture.md): how the crates are layered, what each part
  may depend on, and how to add a slice.
- `checkpoints/` records the state of the project at a point in time: what
  exists, the contracts it keeps, what was verified, the decisions behind it,
  and what is not built yet. Add one file per slice.
  - [00: Workspace and single-binary skeleton](checkpoints/00-workspace-skeleton.md)
  - [01: Identity](checkpoints/01-identity.md)
  - [02: Projects, milestones, and site updates](checkpoints/02-projects.md)
  - [03: Two-way payment ledger](checkpoints/03-ledger.md)
  - [04: Budget rollup and audit pack](checkpoints/04-budget-audit.md)
  - [MVP: Scoped access](checkpoints/mvp-scoped-access.md)
  - [05: Asset handover vault](checkpoints/05-assets.md)
  - [05b: Auditable asset CSV import](checkpoints/05b-asset-imports.md)

The [README](../README.md) covers how to configure, run, and verify the project.
