create table risk_listings (
    id uuid primary key,
    list text not null,
    chain_id bigint not null,
    address bytea not null check (length(address) = 20),
    name text not null,
    evidence text not null default '',
    since timestamptz,
    until timestamptz,
    first_seen timestamptz not null,
    last_seen timestamptz not null
);

create unique index risk_listings_open_key on risk_listings (list, chain_id, address)
    where until is null;
create index risk_listings_address_idx on risk_listings (address, chain_id);

create table risk_feeds (
    name text primary key,
    cursor text not null default '',
    edition text not null default '',
    entries bigint not null default 0,
    refreshed_at timestamptz,
    error text
);

create table risk_rule_sets (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    name text not null,
    version integer not null check (version > 0),
    rules jsonb not null,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    check ((owner_user_id is null) <> (owner_team_id is null))
);

create unique index risk_rule_sets_key
    on risk_rule_sets (coalesce(owner_team_id, owner_user_id), name, version);

create table address_watches (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    case_id uuid references cases (id) on delete cascade,
    chain_id bigint not null,
    address bytea not null check (length(address) = 20),
    note text not null default '',
    created_by uuid not null references users (id) on delete cascade,
    created_at timestamptz not null,
    seen_until timestamptz not null,
    checked_at timestamptz,
    error text,
    check ((owner_user_id is null) <> (case_id is null))
);

create unique index address_watches_key
    on address_watches (coalesce(case_id, owner_user_id), chain_id, address);
create index address_watches_due_idx on address_watches (checked_at nulls first);

create table watch_events (
    id uuid primary key,
    watch_id uuid not null references address_watches (id) on delete cascade,
    fingerprint text not null,
    kind text not null check (kind in ('moved_out', 'moved_in', 'reached_service', 'listed')),
    tx_hash bytea check (tx_hash is null or length(tx_hash) = 32),
    counterparty bytea check (counterparty is null or length(counterparty) = 20),
    amount text not null default '',
    symbol text not null default '',
    decimals smallint,
    category text,
    note text not null default '',
    source_kind text not null check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    happened_at timestamptz not null,
    created_at timestamptz not null,
    unique (watch_id, fingerprint)
);

create index watch_events_recent_idx on watch_events (watch_id, happened_at desc);
