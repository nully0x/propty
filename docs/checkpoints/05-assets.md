# Checkpoint 05: Asset handover vault

> Slice 05b extends the vault with auditable CSV/JSON imports; see
> [05b: Auditable asset CSV import](05b-asset-imports.md).

Date: 2026-12-31.
Branch: `feat/slice-05-assets`, from `main` at `ddc5aa7`.

Spec: Slice 05 handoff (two paths into Manage Mode: completed project
handover and direct external property registration, with a permanent
document vault and Option B access control).

## Actionable units

- [x] 1. Core shared primitives: `AssetId`, `AssetDocumentId`, `AssetType`,
      `AssetStatus`, `AssetSourceType`, `DocumentCategory`.
- [x] 2. Assets domain and service: entities, handover and external
      creation, Option B role checks, document category/MIME/size rules,
      tenant-visibility filtering, expiry warnings.
- [x] 3. Ports and adapters: `AssetsUseCases`, `AssetDirectory`,
      `WorkspaceAccessPort`, `ProjectHandoverPort`, `MembershipGrantPort`,
      repositories, Postgres implementation, migration `0004_assets_init.sql`.
- [x] 4. HTTP and server: `/api/v1/assets` routes, DTOs, multipart vault
      uploads, streaming download, identity scope-directory asset validation,
      membership grants, project handover bridge, server wiring.
- [x] 5. UI: handover button/link on completed projects, Assets portfolio
      and Add External Property form, Asset detail with Overview / Document
      Vault / Team & Access sections, tenant-aware vault view.
- [x] 6. Verification: invariant tests, HTTP/Postgres seam tests, e2e, and
      Firefox handover/external/tenant flow.

## Contracts

### Endpoints

All under `/api/v1/assets`:

| Method | Path | Caller | Result |
| --- | --- | --- | --- |
| POST | `/handover/{project_id}` | workspace owner, project developer, project client | 201 asset; 409 on double handover or incomplete project |
| POST | `/workspaces/{workspace_id}/external` | workspace owner or client | 201 external asset |
| GET | `/workspaces/{workspace_id}` | any workspace member | accessible assets only; admin sees all |
| GET | `/projects/{project_id}/asset` | project staff / owner | `{"asset_id": uuid \| null}` for the handover link |
| GET | `/{asset_id}` | asset-scoped role or workspace owner | 200 asset detail |
| PATCH | `/{asset_id}` | workspace owner or asset client | 200 updated asset |
| POST | `/{asset_id}/documents` | workspace owner, asset client, asset property manager | 201 vault document |
| GET | `/{asset_id}/documents?category=` | asset-scoped role or workspace owner | 200 filtered documents |
| DELETE | `/documents/{document_id}` | workspace owner or asset client | 204 |
| GET | `/documents/{document_id}/download` | allowed asset role | 200 streamed bytes |

### Role rules

| Caller | Assets | Vault documents |
| --- | --- | --- |
| workspace admin | all workspace assets; handover/external/update/delete | all read/upload/delete |
| asset client | own asset; update, delete, invite PM/TENANT | all read/upload/delete |
| asset property manager | own asset detail | operational categories (manual, warranty, compliance_cert) read/upload; no delete |
| asset tenant | own asset detail | only `visible_to_tenant = true` read/download; no upload |
| project developer | handover a completed project; project lookup | no asset vault access without an asset membership |
| project staff on another asset | 403 | 403 |
| non-member | 404 workspace not found | 404 |

Handover grants every project-scoped CLIENT member an ASSET-scoped CLIENT
membership through `MembershipGrantPort`. External creation grants a
non-admin client caller an ASSET-scoped CLIENT membership.

### Vault rules

- Allowed MIME types: `application/pdf`, `image/jpeg`, `image/png`,
  `image/webp`; magic bytes must match; max 25 MiB.
- `asset_documents` stores title, category, optional expiry date,
  `visible_to_tenant`, storage metadata, uploader, and timestamps.
- `expiry_warning` is true when an expiry date is within 30 days or already
  passed.
- Download streams through the API with `nosniff`, a sandbox CSP, and
  `private, no-store`; `storage_key` is never on the wire.
- Handing over a project twice maps the unique source-project constraint to
  `409` with the message `Project has already been handed over`.

## Decisions

| Decision | Reason |
| --- | --- |
| Handover stores the project reference on the asset (`source_project_id`) instead of copying build data | The project remains the source of truth for Build Mode history and its verified ledger |
| A project may hand over once, enforced in both service and a UNIQUE constraint | A duplicate delivery or double-click cannot create two assets for one build |
| Assets stream downloads through the API rather than pre-signed URLs | Storage has no URL-signing adapter; streaming keeps the same access checks and headers as project media |
| Tenant visibility is a boolean on each document and is enforced in the service list/download paths | A tenant sees only explicitly shared vault items and never private title documents |
| Property managers see only operational categories and cannot delete | They run the asset day to day without owning title or sensitive build documents |
| Asset scope validation moved from a permissive placeholder to the asset directory | Identity invitations for PM/TENANT must name an asset that exists in that workspace |
| Project handover also exposes a small `GET /projects/{project_id}/asset` lookup | The project page needs to swap the Hand Over button for the View in Asset Vault link without knowing assets internals |
| External asset creation allows the workspace owner or a client and grants a non-admin client asset membership | Keeps direct onboarding working under the personal-workspace model |

## Verification

- `nix develop -c just fmt-check lint test ui-check ui-test`: passed
  (assets 13 unit + 4 HTTP + 4 architecture + 2 Postgres; all prior suites
  unchanged and green; 65 UI tests; clippy and svelte-check clean).
- `scripts/e2e.sh` against a debug server booted on a fresh Postgres volume
  with `migrations=4`: **107 checks passed**, including project handover,
  double-handover 409, client asset grant, external creation, private title
  deed, visible manual, tenant isolation and download, and build-mode
  denial for a tenant.
- Browser (Firefox): a client owner created and completed a project, clicked
  **Hand Over to Asset Vault**, followed **View in Asset Vault**, and saw the
  build-history link. They registered an external property from Assets,
  uploaded a private title deed and a tenant-visible manual, and invited a
  tenant. The tenant accepted, saw only that asset and the manual, and had
  no upload, delete, or team controls.

## Not built yet

- Lease/tenant management and rent ledger (Slice 06), so asset docs are the
  only tenant-visible vault data for now.
- Asset portfolio cursor pagination and document editing/replacement; the
  portfolio and vault lists return their full authorized sets.
- Higher-model review could not run in this harness.
