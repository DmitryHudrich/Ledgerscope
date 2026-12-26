create table cases (
    id uuid primary key,
    number bigint generated always as identity unique,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    title text not null,
    description text not null default '',
    status text not null default 'new' check (status in ('new', 'active', 'paused', 'closed')),
    priority text not null default 'normal' check (priority in ('low', 'normal', 'high')),
    resolution text not null default '',
    assignee_id uuid references users (id) on delete set null,
    due_on date,
    version bigint not null default 1,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    updated_at timestamptz not null,
    closed_at timestamptz,
    check ((owner_user_id is null) <> (owner_team_id is null))
);

create index cases_owner_user_idx on cases (owner_user_id) where owner_user_id is not null;
create index cases_owner_team_idx on cases (owner_team_id) where owner_team_id is not null;

alter table canvases add column case_id uuid references cases (id) on delete set null;
create index canvases_case_idx on canvases (case_id) where case_id is not null;

create table case_comments (
    id uuid primary key,
    case_id uuid not null references cases (id) on delete cascade,
    canvas_id uuid references canvases (id) on delete set null,
    chain_id bigint,
    address bytea check (address is null or length(address) = 20),
    tx_hash bytea check (tx_hash is null or length(tx_hash) = 32),
    body text not null,
    check_state text check (check_state in ('open', 'resolved')),
    resolved_by uuid references users (id) on delete set null,
    resolved_at timestamptz,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    edited_at timestamptz,
    check (address is null or tx_hash is null),
    check ((address is null and tx_hash is null) or chain_id is not null)
);

create index case_comments_case_idx on case_comments (case_id, created_at);

create table case_comment_versions (
    comment_id uuid not null references case_comments (id) on delete cascade,
    body text not null,
    replaced_at timestamptz not null default now()
);

create index case_comment_versions_idx on case_comment_versions (comment_id, replaced_at);

create table activity_log (
    id bigint generated always as identity primary key,
    at timestamptz not null default now(),
    actor_id uuid not null,
    actor_name text not null,
    via text not null check (via in ('session', 'key', 'agent')),
    via_name text,
    action text not null,
    subject_kind text,
    subject_id text,
    subject_title text,
    details jsonb not null default '{}',
    owner_user_id uuid,
    owner_team_id uuid,
    case_id uuid,
    canvas_id uuid
);

create index activity_log_actor_idx on activity_log (actor_id, id desc);
create index activity_log_team_idx on activity_log (owner_team_id, id desc) where owner_team_id is not null;
create index activity_log_case_idx on activity_log (case_id, id desc) where case_id is not null;

create function activity_log_is_append_only() returns trigger language plpgsql as $$
begin
    raise exception 'the activity log only grows';
end;
$$;

create trigger activity_log_no_change before update or delete on activity_log
    for each row execute function activity_log_is_append_only();
create trigger activity_log_no_truncate before truncate on activity_log
    for each statement execute function activity_log_is_append_only();
