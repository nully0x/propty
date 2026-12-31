create type asset_type as enum ('residential', 'commercial', 'mixed_use', 'land', 'unit');
create type asset_status as enum ('active', 'vacant', 'occupied', 'maintenance', 'archived');
create type asset_source_type as enum ('project_handover', 'external_direct');
create type document_category as enum (
    'blueprint',
    'warranty',
    'manual',
    'title_deed',
    'compliance_cert',
    'handover_report',
    'other'
);

create table assets (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    source_type asset_source_type not null,
    source_project_id uuid references projects (id),
    name text not null,
    asset_type asset_type not null,
    location text,
    size double precision,
    bedrooms integer,
    bathrooms integer,
    status asset_status not null default 'active',
    created_by_user_id uuid not null references users (id),
    handed_over_at timestamptz,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint assets_source_project_unique unique (source_project_id),
    constraint assets_source_project check (
        (source_type = 'project_handover' and source_project_id is not null)
        or (source_type = 'external_direct' and source_project_id is null)
    ),
    constraint assets_size_nonnegative check (size is null or size >= 0),
    constraint assets_bedrooms_nonnegative check (bedrooms is null or bedrooms >= 0),
    constraint assets_bathrooms_nonnegative check (bathrooms is null or bathrooms >= 0)
);

create trigger assets_updated_at before update on assets
    for each row execute function set_updated_at();

create index assets_by_workspace on assets (workspace_id);

create table asset_documents (
    id uuid primary key,
    asset_id uuid not null references assets (id) on delete cascade,
    title text not null,
    category document_category not null,
    expires_at date,
    visible_to_tenant boolean not null default false,
    storage_key text not null unique,
    file_name text not null,
    content_type text not null,
    file_size_bytes bigint not null,
    uploaded_by_user_id uuid not null references users (id),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint asset_documents_size check (file_size_bytes between 1 and 26214400),
    constraint asset_documents_content_type check (
        content_type in ('application/pdf', 'image/jpeg', 'image/png', 'image/webp')
    )
);

create trigger asset_documents_updated_at before update on asset_documents
    for each row execute function set_updated_at();

create index asset_documents_by_asset_category
    on asset_documents (asset_id, category);
