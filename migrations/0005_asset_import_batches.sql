create type import_format as enum ('csv', 'json');
create type import_batch_status as enum ('previewed', 'committed', 'failed');

create table asset_import_batches (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    uploaded_by_user_id uuid not null references users (id),
    format import_format not null,
    original_file_name varchar(255) not null,
    storage_key varchar(512) not null unique,
    file_size_bytes bigint not null check (file_size_bytes between 1 and 10485760),
    total_rows integer not null check (total_rows >= 0),
    valid_count integer not null check (valid_count >= 0),
    failed_count integer not null check (failed_count >= 0),
    status import_batch_status not null default 'previewed',
    created_at timestamptz not null default now(),
    committed_at timestamptz,
    constraint asset_import_counts check (total_rows = valid_count + failed_count),
    constraint asset_import_committed_at check (
        (status = 'committed' and committed_at is not null)
        or (status in ('previewed', 'failed') and committed_at is null)
    )
);

create index asset_import_batches_by_workspace
    on asset_import_batches (workspace_id, created_at desc);

alter table assets
    add column import_batch_id uuid references asset_import_batches (id);

create index assets_by_import_batch
    on assets (import_batch_id) where import_batch_id is not null;
