create type project_status as enum ('planning', 'in_progress', 'on_hold', 'completed', 'archived');
create type milestone_status as enum ('not_started', 'in_progress', 'completed');

create table projects (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    name text not null,
    description text not null default '',
    location text,
    planned_budget_amount numeric(15, 2) not null,
    currency char(3) not null,
    status project_status not null default 'planning',
    start_date date not null,
    target_completion_date date not null,
    created_by uuid not null references users (id),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint projects_budget_not_negative check (planned_budget_amount >= 0),
    constraint projects_dates_in_order check (target_completion_date >= start_date),
    constraint projects_currency_is_three_letters check (currency ~ '^[A-Z]{3}$')
);

create trigger projects_updated_at before update on projects
    for each row execute function set_updated_at();

create index projects_by_workspace on projects (workspace_id);

create table milestones (
    id uuid primary key,
    project_id uuid not null references projects (id) on delete cascade,
    title text not null,
    description text not null default '',
    sequence_order integer not null,
    allocated_budget_amount numeric(15, 2),
    target_date date,
    status milestone_status not null default 'not_started',
    completed_at timestamptz,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint milestones_order_positive check (sequence_order >= 1),
    constraint milestones_budget_not_negative check (allocated_budget_amount is null or allocated_budget_amount >= 0),
    constraint milestones_completed_iff_stamped check ((status = 'completed') = (completed_at is not null))
);

create trigger milestones_updated_at before update on milestones
    for each row execute function set_updated_at();

create index milestones_by_project_order on milestones (project_id, sequence_order);

create table progress_updates (
    id uuid primary key,
    project_id uuid not null references projects (id) on delete cascade,
    milestone_id uuid references milestones (id) on delete set null,
    author_user_id uuid not null references users (id),
    title text not null,
    body text not null,
    recorded_at timestamptz not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create trigger progress_updates_updated_at before update on progress_updates
    for each row execute function set_updated_at();

create index progress_updates_by_project_newest on progress_updates (project_id, recorded_at desc);

create table media_attachments (
    id uuid primary key,
    progress_update_id uuid not null references progress_updates (id) on delete cascade,
    storage_key text not null unique,
    file_name text not null,
    content_type text not null,
    file_size_bytes bigint not null,
    created_at timestamptz not null default now(),
    constraint media_attachments_type_allowed check (content_type in ('image/jpeg', 'image/png', 'image/webp', 'application/pdf')),
    constraint media_attachments_size_in_range check (file_size_bytes between 1 and 10485760)
);

create index media_attachments_by_update on media_attachments (progress_update_id);
