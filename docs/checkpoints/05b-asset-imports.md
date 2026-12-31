# Checkpoint 05b: Auditable asset CSV import

Date: 2026-12-31.
Branch: `feat/slice-05-assets` (Slice 05b on the same feature branch).

Spec: auditable two-step import stored in RustFS: dry-run preview stores
the raw file with an `ImportBatch`, then commit re-reads the exact stored
file and inserts valid external assets linked by `import_batch_id`.

## Actionable units

- [x] 1. Domain: `ImportBatch`, `ImportAssetRow`, `ImportRowError`,
      `ImportPreview`, CSV/JSON parsers, row validation, format detection,
      and filename/size rules.
- [x] 2. Ports/service: `ImportBatchRepository`, dry-run/commit/list/download
      use cases, workspace owner/client access, skip-invalid semantics,
      storage-first preview and single-transaction commit.
- [x] 3. Persistence: `0005_asset_import_batches.sql` (SQLx requires a numeric
      version prefix, so the handoff's `0004b` is `0005`), Postgres/in-memory
      repository implementations, and `assets.import_batch_id`.
- [x] 4. HTTP: import upload, commit, history, and original-file download
      routes with multipart/cap/error handling and DTOs.
- [x] 5. UI: Import CSV preview/commit flow with errors, skip-invalid
      control, import history, and download links.
- [x] 6. Verification: domain/service/HTTP/Postgres tests, RustFS S3 e2e, and
      Firefox preview/commit flow.

## Contracts

### Endpoints

| Method | Path | Caller | Result |
| --- | --- | --- | --- |
| POST | `/workspaces/{workspace_id}/import` | workspace owner or client | 201, previewed batch report |
| POST | `/workspaces/{workspace_id}/import/{batch_id}/commit?skip_invalid=true\|false` | workspace owner or client | 200, committed batch report |
| GET | `/workspaces/{workspace_id}/imports` | workspace owner or client | 200, import history |
| GET | `/imports/{batch_id}/download` | workspace owner or client of that batch | 200, original stored bytes |

The upload is multipart with one `file` part, up to 10 MiB. CSV is the
default; `.json` or an `application/json` content type selects JSON array
rows. CSV columns are matched by header (case-insensitive; spaces/hyphens
become underscores): required `name` and `asset_type`; optional `location`
(`address`), `size` (`size_sqm`/`area`), `bedrooms`, `bathrooms`, and
`status`. Unknown columns are ignored. JSON rows use the same field names.
Blank lines are skipped. Row numbers are the physical CSV record line
numbers (the header is line 1).

A dry-run report has `id`/`batch_id`, workspace/uploader ids, format,
original file name, size/counts, status, timestamps, `download_url`, and
`errors` (`row`, `message`). Failed rows do not block preview storage.
`commit` re-reads the exact bytes at the batch's storage key; it refuses
with 400 when invalid rows exist unless `skip_invalid=true`. Valid rows
become `external_direct` assets stamped with `import_batch_id` in one
transaction with the batch status flip. A second commit answers 409
`conflict` with `import has already been committed`.

Storage keys are `workspaces/{workspace_id}/imports/{batch_id}.{csv|json}`.
The shared storage key check now permits safe relative object paths
(ASCII alnum and `._-` segments, 128 bytes per segment, 512 total) and
still rejects traversal, absolute paths, empty segments, and backslashes.
`storage_key` is never exposed on the wire.

### Responses and errors

| Status | Code | When |
| --- | --- | --- |
| 400 | `bad_request` | malformed CSV/JSON, missing required header, no file, or invalid rows without `skip_invalid` |
| 401 | `unauthorized` | no session |
| 403 | `forbidden` | caller is not a workspace owner or client |
| 404 | `not_found` | workspace/batch missing or caller is not a workspace member |
| 409 | `conflict` | double commit or failed batch |
| 413 | `payload_too_large` | import file above 10 MiB |

## Decisions

| Decision | Reason |
| --- | --- |
| Raw CSV/JSON is stored during dry run and commit re-reads it | Commit writes exactly the file the user previewed; the UI does not re-upload |
| Commit inserts assets and flips the batch status in one transaction | A commit cannot leave assets without a committed batch or vice versa |
| Invalid rows are rejected unless `skip_invalid=true` | Silent partial imports hide data errors; the caller explicitly opts into partial import |
| Row errors are returned in the preview report and counts are stored on the batch | History stays compact while preview gives row-level feedback |
| JSON import is supported alongside CSV | The domain format enum has CSV and JSON; it costs one parser and avoids a future contract break |
| Migration is named `0005_asset_import_batches.sql` | SQLx parses a numeric migration version; `0004b` is not a valid version prefix |
| Storage keys gained safe relative path segments | RustFS keeps imports under `workspaces/.../imports/...`, while traversal and unsafe segments remain impossible |
| Abandoned preview cleanup is documented, not scheduled | A 24–72 hour purge of `previewed` batches and their stored objects can be added as a maintenance job later |

## Lifecycle note

Previewed batches keep their original file in storage until committed,
failed, or purged. A future maintenance job should delete `previewed`
batches (and their storage objects) older than 24–72 hours; no scheduler is
wired in this slice.

## Verification

- `nix develop -c just fmt-check lint test ui-check ui-test`: passed
  (assets 19 unit + 5 HTTP + 4 architecture + 3 Postgres; 67 UI tests;
  clippy and svelte-check clean).
- `scripts/e2e.sh` against a debug server on `migrations=5` with
  `STORAGE_BACKEND=s3` (RustFS healthy): **115 checks passed**, including
  dry-run preview with a failed row, exact download bytes, skip-invalid
  commit, `import_batch_id` on the asset, history, double-commit 409, and
  non-member 404.
- Browser (Firefox): a client owner opened Assets, uploaded `import.csv`,
  saw `2 rows · 1 valid · 1 failed`, committed with the invalid-row skip,
  saw `Imported 1 asset(s).`, and saw the imported asset plus committed
  history entry with a download link.

## Not built yet

- Scheduled purge of abandoned preview batches (note above).
- Asset edit/replace for already-committed imports; imports are append-only
  audit batches.
