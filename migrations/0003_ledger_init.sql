create type transaction_status as enum ('pending', 'verified', 'disputed', 'voided');
create type transaction_direction as enum ('payment_in', 'expense_out', 'rent_payment');
create type ledger_scope_type as enum ('project', 'asset');
create type transaction_event_type as enum ('created', 'verified', 'disputed', 'resubmitted', 'voided');

create table transactions (
    id uuid primary key,
    workspace_id uuid not null references workspaces (id) on delete cascade,
    scope_type ledger_scope_type not null,
    scope_id uuid not null,
    milestone_id uuid references milestones (id) on delete set null,
    amount numeric(15, 2) not null,
    currency char(3) not null,
    direction transaction_direction not null,
    payment_reference varchar(255) not null,
    description text not null default '',
    paid_at date not null,
    proof_storage_key text,
    proof_file_name text,
    proof_content_type text,
    proof_file_size_bytes bigint,
    status transaction_status not null default 'pending',
    created_by_user_id uuid not null references users (id),
    created_by_role membership_role not null,
    acknowledged_by_user_id uuid references users (id),
    acknowledged_by_role membership_role,
    acknowledged_at timestamptz,
    dispute_reason text,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint transactions_amount_positive check (amount > 0),
    constraint transactions_currency_three check (currency ~ '^[A-Z]{3}$'),
    constraint transactions_creator_role check (created_by_role in ('developer', 'client')),
    constraint transactions_proof_together check (
        (proof_storage_key is null) = (proof_file_name is null)
        and (proof_storage_key is null) = (proof_content_type is null)
        and (proof_storage_key is null) = (proof_file_size_bytes is null)
    ),
    constraint transactions_proof_type check (
        proof_content_type is null
        or proof_content_type in ('image/jpeg', 'image/png', 'image/webp', 'application/pdf')
    ),
    constraint transactions_proof_size check (
        proof_file_size_bytes is null
        or proof_file_size_bytes between 1 and 10485760
    ),
    constraint transactions_ack_iff_verified check (
        (status = 'verified') = (acknowledged_by_user_id is not null)
        and (status = 'verified') = (acknowledged_by_role is not null)
        and (status = 'verified') = (acknowledged_at is not null)
    ),
    constraint transactions_ack_role check (
        acknowledged_by_role is null or acknowledged_by_role in ('developer', 'client')
    ),
    constraint transactions_dispute_iff_disputed check (
        (status = 'disputed') = (dispute_reason is not null)
    ),
    constraint transactions_dispute_reason_nonempty check (
        dispute_reason is null or length(btrim(dispute_reason)) > 0
    )
);

create trigger transactions_updated_at before update on transactions
    for each row execute function set_updated_at();

create function forbid_terminal_transaction_change() returns trigger
language plpgsql
as $$
begin
    if old.status in ('verified', 'voided') then
        raise exception 'a % transaction cannot be changed', old.status;
    end if;
    return new;
end;
$$;

create trigger transactions_terminal_immutable before update or delete on transactions
    for each row execute function forbid_terminal_transaction_change();

create index transactions_by_scope_status
    on transactions (workspace_id, scope_type, scope_id, status);

create table transaction_events (
    id uuid primary key,
    transaction_id uuid not null references transactions (id) on delete cascade,
    event_type transaction_event_type not null,
    actor_user_id uuid not null references users (id),
    actor_role membership_role not null,
    note text,
    created_at timestamptz not null default now(),
    constraint transaction_events_actor_role check (actor_role in ('developer', 'client'))
);

create index transaction_events_by_transaction
    on transaction_events (transaction_id, created_at asc);

create function forbid_transaction_event_change() returns trigger
language plpgsql
as $$
begin
    raise exception 'transaction_events are append-only';
end;
$$;

create trigger transaction_events_append_only before update or delete on transaction_events
    for each row execute function forbid_transaction_event_change();
