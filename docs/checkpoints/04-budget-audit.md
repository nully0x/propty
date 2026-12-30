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
      `include_voided`/status filters and readable names/events.
- [x] 3. Postgres aggregation (one grouped SQL query) with exact minor-unit
      seam tests against the repository.
- [x] 4. HTTP data endpoints: `/projects/{project_id}/summary` and
      `/projects/{project_id}/audit-pack`, DTOs, errors, server wiring,
      `api.md`, `e2e.sh`, and the curl run against the real server.
- [x] 5. UI: budget banner and KPI cards, segmented progress bar,
      milestone table, export controls with include-voided toggle, and
      UI-owned CSV/PDF report templates populated from the audit-pack
      JSON (design tokens from `app.css`), plus API/report tests.
- [x] 6. Browser run: live rollup after log and verify, CSV/PDF downloads
      generated in the browser, access control, and release boot.

## Contracts

### Endpoints

Both routes are under `/api/v1/ledger` and need a developer or client in the
project's workspace. Property manager/tenant gets 403; a non-member 404;
no session 401.

| Method | Path | Result |
| --- | --- | --- |
| GET | `/projects/{project_id}/summary` | 200, overall KPIs and per-milestone breakdown |
| GET | `/projects/{project_id}/audit-pack?include_voided=&status=` | 200, structured report data (JSON) |

The backend returns data only. The UI generates the downloadable files
from that data: CSV filename `propty-audit-<project-slug>-<YYYY-MM-DD>.csv`
and PDF filename `propty-audit-<project-slug>-<YYYY-MM-DD>.pdf`.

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

### Audit pack report templates (UI)

The UI owns the CSV and PDF templates in `ui/src/lib/audit.ts` and
populates them from the audit-pack JSON. The CSV has a header and one row
per transaction: Date, Reference,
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
| The backend returns structured data; the UI renders CSV and PDF | Presentation layout and design belong to the UI, not the Rust domain/adapters. The backend stays a data source. |
| The PDF writer lives in `ui/src/lib/audit.ts` and reads design tokens from `app.css` | The report follows the UI design interface instead of hard-coded backend styling, with no new dependency |
| The audit-pack service assembles all rows and filters before returning | The UI needs the complete report data in one response, filtered by `include_voided`/`status` |
| Voided transactions appear only with `include_voided=true` | The audit pack is a settled record by default; a full export is still one toggle away |

## Verification

- `cargo test -p propty-ledger --lib`: 36 passed, including the pure
  rollup (verified/pending/disputed/voided split, milestone breakdown,
  zero budget, currency mismatch, exact minor-unit sums) and the service
  audit-pack flow with names, events, filters, and access control.
- `cargo test -p propty-ledger --test api`: 8 passed, including the
  summary/audit-pack route table, access control, live totals after
  verify, names and events on the wire, include-voided and status filters,
  invalid status errors, and JSON responses without attachment headers.
- `cargo test -p propty-ledger --test postgres`: 4 passed, including
  the grouped `SUM`/`COUNT` query by `(milestone_id, status)` with
  exact minor units and the batched event lookup.
- `nix develop -c just fmt-check lint test ui-check ui-test`: passed
  (core 15, http 2, identity 45, projects 64, storage 4, ledger 52,
  server 33, UI 52 tests; clippy and svelte-check clean).
- `just e2e` against a freshly built debug server on `:4001` with
  `STORAGE_BACKEND=s3` and `migrations=3`: 76 checks passed, including
  pending vs verified rollup, voided exclusion, audit-pack JSON fields,
  include-voided/status filters, and 401/404 access checks.
- Release boot: `cargo build --release -p propty-server`, booted on
  `:4002` with S3; health 200, `migrations=3`, and the full e2e passed
  (76 checks).
- UI report tests: 52 UI tests passed, including CSV quoting and columns,
  audit-pack API parsing/query names, PDF sections/totals/names/status
  badges/footer, PDF escaping, multi-page breaks, and filename slugs.
- Browser (Firefox via `agent-browser`, real UI against `:4000` /
  `:5173`): signed in as the developer on `Audit Villa`, opened the
  ledger with a verified `BROWSER-REF-1` entry, used **Export CSV** and
  **Download PDF**. The CSV downloaded with the header and the verified
  row (names, amount, timestamp); the PDF downloaded starting
  `%PDF-1.4` with the report title, project, totals, maker/checker names,
  `VERIFIED` badge, and footer disclaimer. The UI showed the success
  notices with no error notices; design colors resolved from the
  `app.css` tokens.

## Not built yet

- Multi-currency FX conversion; a project has one base currency.
- Scheduled email reports.
- Asset handover and rent schedules (Slices 05 and 06).
