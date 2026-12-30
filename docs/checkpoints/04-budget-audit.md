# Checkpoint 04: Budget rollup and audit pack

Date: 2026-12-30.
Branch: `feat/slice-04-budget-audit`, from `main` at `3bc5713` (Slice 03
merged).
Spec: the Slice 04 handoff (planned vs verified vs pending vs disputed
budget, milestone breakdown, and CSV/PDF audit pack from the immutable
ledger). The architecture is in [../architecture.md](../architecture.md)
and the endpoints in [../api.md](../api.md).

## Actionable units

- [x] 1. Domain summary objects and pure rollup: `BudgetSummary`,
      `MilestoneBudgetBreakdown`, `AuditPack`, exact integer money sums,
      zero-budget division, currency guard. No framework imports.
- [x] 2. Service: project header and milestone lookup, grouped ledger
      aggregation, summary use case, audit pack assembly with
      `include_voided`/status filters, and the `AuditExportPort`.
- [x] 3. Postgres aggregation (one grouped SQL query) and the CSV/PDF
      export adapters; adapter seam tests against Postgres and the files.
- [x] 4. HTTP: `/projects/{project_id}/summary` and
      `/projects/{project_id}/export`, DTOs, errors, server wiring,
      `api.md`, `e2e.sh`, and the curl run against the real server.
- [x] 5. UI: budget banner and KPI cards, segmented progress bar,
      milestone table, export controls with include-voided toggle, API
      client and tests.
- [x] 6. Browser run: live rollup after log and verify, CSV/PDF download,
      access control, and release boot.

## Contracts

### Endpoints

Both routes are under `/api/v1/ledger` and need a developer or client in the
project's workspace. Property manager/tenant gets 403; a non-member 404;
no session 401.

| Method | Path | Result |
| --- | --- | --- |
| GET | `/projects/{project_id}/summary` | 200, overall KPIs and per-milestone breakdown |
| GET | `/projects/{project_id}/export?format=csv\|pdf&include_voided=&status=` | 200, attachment bytes |

The export filename is `propty-audit-<project-slug>-<YYYY-MM-DD>.<ext>`,
with `text/csv` or `application/pdf`.

### Rollup rules

| Item | Rule |
| --- | --- |
| `verified_paid` | sum of VERIFIED transactions only |
| `pending_amount` | sum of PENDING transactions, never in verified/remaining |
| `disputed_amount` | sum of DISPUTED transactions, never in verified/remaining |
| `voided` | excluded from every monetary sum and count as `voided_count` |
| `remaining_budget` | planned budget minus verified paid (may be negative on overrun) |
| `percent_funded` | verified paid over planned budget times 100; 0 when planned is zero |
| currency | every aggregation row must match the project currency; a mismatch is a 409 conflict |
| milestone remaining | allocated budget minus verified paid for that milestone; null when no allocation |
| amounts | every sum is integer minor units; no floating point in money |

### Audit pack

The CSV has a header and one row per transaction: Date, Reference,
Direction, Milestone, Description, Amount, Currency, Status, Created By,
Verified By, Verified At, Dispute Reason. Fields with commas, quotes, or
newlines are RFC-4180 quoted. The PDF is a multi-page Letter document with
the header block, executive summary, per-milestone table, chronological
transaction table with status badges and maker/checker names, and the
footer disclaimer "Off-platform payments recorded and acknowledged via
dual-party sign-off on Propty."

## Decisions

| Decision | Reason |
| --- | --- |
| Sums are computed from grouped totals, not by loading every row | The grouped SQL query stays fast; only the audit pack loads transactions |
| The currency guard fails the whole rollup with 409 | Summing NGN and USD would be silently wrong; the caller sees the mismatch |
| Milestone `remaining_budget` is null when the milestone has no allocated budget | There is no allocation to spend against; showing zero would hide that |
| The requester and maker/checker names come from a narrow name lookup on the identity bridge | The ledger stores ids; the report needs readable names |
| CSV and PDF renderers live in `adapters/export/` and implement a port | Swapping the PDF engine later touches one adapter |
| The PDF is written by a small in-crate writer using standard PDF fonts | No PDF dependency is needed for a fixed report layout, and tests can read the uncompressed text |
| Export uses a dedicated all-rows query filtered in the service | The list endpoint is paginated for the UI; the export must include every matching row |
| Voided transactions appear only with `include_voided=true` | The audit pack is a settled record by default; a full export is still one toggle away |

## Verification

- `cargo test -p propty-ledger --lib`: 40 passed, including the pure
  rollup (verified/pending/disputed/voided split, milestone breakdown,
  zero budget, currency mismatch, exact minor-unit sums) and the service
  flows for summary and audit pack.
- `cargo test -p propty-ledger --test api`: 8 passed, including the
  summary/export route table, access control, live totals after verify,
  CSV/PDF response headers and filenames, include-voided toggle, status
  filter, and invalid format errors.
- `cargo test -p propty-ledger --test postgres`: 4 passed, including
  the grouped `SUM`/`COUNT` query by `(milestone_id, status)` with
  exact minor units and the batched event lookup.
- `nix develop -c just fmt-check lint test ui-check ui-test`: passed
  (core 15, http 2, identity 45, projects 64, storage 4, ledger 56,
  server 33, UI 47 tests; clippy and svelte-check clean).
- `just e2e` against a freshly built debug server on `:4001` with
  `STORAGE_BACKEND=s3` and `migrations=3`: 75 checks passed, including
  pending vs verified rollup, voided exclusion, CSV/PDF downloads,
  `Content-Disposition` filename, and 401/404 access checks.
- Release boot: `cargo build --release -p propty-server`, booted on
  `:4002` with S3; health 200, `migrations=3`, summary without a
  session 401, and the full e2e passed.
- Browser (Firefox via `agent-browser`, real UI against `:4000` /
  `:5173`): signed up developer and client, invited and accepted the
  client into the workspace, created `Audit Villa` with a Foundation
  milestone of NGN 500,000, logged `BROWSER-REF-1` as client, saw the
  pending KPI and progress bar move without touching verified paid,
  verified as developer, and saw verified paid 500,000, pending 0,
  remaining 500,000, and the milestone row update; exported CSV and PDF
  with and without `Include voided` and saw the success notices with no
  error notices or failed requests.

## Not built yet

- Multi-currency FX conversion; a project has one base currency.
- Scheduled email reports.
- Asset handover and rent schedules (Slices 05 and 06).
