create type membership_role as enum ('workspace_admin', 'developer', 'client', 'property_manager', 'tenant');
create type scope_type as enum ('workspace', 'project', 'asset');
create type invitation_status as enum ('pending', 'accepted', 'revoked');

create function set_updated_at() returns trigger
language plpgsql
as $$
begin
    new.updated_at = now();
    return new;
end;
$$;

create table users (
    id uuid primary key,
    email text not null unique,
    password_hash text not null,
    full_name text not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create trigger users_updated_at before update on users
    for each row execute function set_updated_at();

create table workspaces (
    id uuid primary key,
    name text not null,
    slug text not null unique,
    created_by uuid not null references users (id),
    owner_role membership_role not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint workspaces_owner_role_operational
        check (owner_role in ('developer', 'client'))
);

create trigger workspaces_updated_at before update on workspaces
    for each row execute function set_updated_at();

create table memberships (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,
    role membership_role not null,
    scope_type scope_type not null,
    scope_id uuid,
    invited_by uuid references users (id) on delete set null,
    created_at timestamptz not null default now(),
    unique nulls not distinct (workspace_id, user_id, role, scope_type, scope_id),
    constraint memberships_role_scope check (
        (role = 'workspace_admin' and scope_type = 'workspace' and scope_id is null)
        or (role = 'developer' and scope_type = 'project' and scope_id is not null)
        or (role = 'client' and scope_type in ('project', 'asset') and scope_id is not null)
        or (role = 'property_manager' and scope_type = 'asset' and scope_id is not null)
        or (role = 'tenant' and scope_type = 'asset' and scope_id is not null)
    )
);

create unique index memberships_one_workspace_admin
    on memberships (workspace_id) where role = 'workspace_admin';

create function enforce_workspace_admin_owner() returns trigger
language plpgsql
as $$
declare
    owner uuid;
begin
    if new.role = 'workspace_admin' then
        select created_by into owner from workspaces where id = new.workspace_id;
        if owner is null or owner <> new.user_id then
            raise exception 'workspace_admin must be the workspace owner'
                using errcode = '23514';
        end if;
    end if;
    return new;
end;
$$;

create trigger memberships_workspace_admin_owner
    before insert or update on memberships
    for each row execute function enforce_workspace_admin_owner();

create table invitations (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    email text not null,
    role membership_role not null,
    scope_type scope_type not null,
    scope_id uuid,
    invited_by uuid not null references users (id) on delete cascade,
    token_hash text not null unique,
    status invitation_status not null default 'pending',
    expires_at timestamptz not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint invitations_role_scope check (
        (role = 'developer' and scope_type = 'project' and scope_id is not null)
        or (role = 'client' and scope_type in ('project', 'asset') and scope_id is not null)
        or (role = 'property_manager' and scope_type = 'asset' and scope_id is not null)
        or (role = 'tenant' and scope_type = 'asset' and scope_id is not null)
    )
);

create trigger invitations_updated_at before update on invitations
    for each row execute function set_updated_at();

create unique index invitations_one_pending
    on invitations (workspace_id, email, role, scope_type, scope_id) nulls not distinct
    where status = 'pending';

create table sessions (
    id uuid primary key,
    user_id uuid not null references users (id) on delete cascade,
    token_hash text not null unique,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null
);

create index sessions_by_user on sessions (user_id);
