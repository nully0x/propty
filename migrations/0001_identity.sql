create type membership_role as enum ('developer', 'client', 'property_manager', 'tenant');
create type invitation_status as enum ('pending', 'accepted', 'revoked');

create table users (
    id uuid primary key,
    email text not null unique,
    password_hash text not null,
    full_name text not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table workspaces (
    id uuid primary key,
    name text not null,
    slug text not null unique,
    created_by uuid not null references users (id),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table memberships (
    workspace_id uuid not null references workspaces (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,
    role membership_role not null,
    created_at timestamptz not null default now(),
    primary key (workspace_id, user_id)
);

create table invitations (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    email text not null,
    role membership_role not null,
    token_hash text not null unique,
    status invitation_status not null default 'pending',
    expires_at timestamptz not null,
    created_by uuid not null references users (id),
    created_at timestamptz not null default now(),
    accepted_at timestamptz,
    accepted_by uuid references users (id)
);

create unique index invitations_one_pending_per_email
    on invitations (workspace_id, email)
    where status = 'pending';

create table sessions (
    id uuid primary key,
    user_id uuid not null references users (id) on delete cascade,
    token_hash text not null unique,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    revoked_at timestamptz
);

create index sessions_by_user on sessions (user_id);

create function set_updated_at() returns trigger
language plpgsql
as $$
begin
    new.updated_at = now();
    return new;
end;
$$;

create trigger users_updated_at before update on users
    for each row execute function set_updated_at();

create trigger workspaces_updated_at before update on workspaces
    for each row execute function set_updated_at();
