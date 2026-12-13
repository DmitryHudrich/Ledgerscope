create table api_keys (
    id uuid primary key,
    user_id uuid not null references users (id) on delete cascade,
    name text not null,
    scope text not null check (scope in ('read', 'write')),
    source_kind text not null check (source_kind in ('user', 'provider', 'agent')),
    digest bytea not null unique,
    created_at timestamptz not null,
    last_used_at timestamptz,
    revoked_at timestamptz
);

create index api_keys_user_idx on api_keys (user_id);

create table registry_categories (
    id uuid primary key,
    slug text not null unique,
    name text not null,
    parent_id uuid references registry_categories (id),
    default_risk text not null check (default_risk in ('none', 'low', 'medium', 'high', 'severe')),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    check (parent_id is null or parent_id <> id)
);

insert into registry_categories (id, slug, name, default_risk) values
    (gen_random_uuid(), 'exchange', 'Exchange', 'low'),
    (gen_random_uuid(), 'p2p_exchange', 'P2P exchange', 'medium'),
    (gen_random_uuid(), 'mixer', 'Mixer', 'high'),
    (gen_random_uuid(), 'bridge', 'Bridge', 'low'),
    (gen_random_uuid(), 'defi_protocol', 'DeFi protocol', 'low'),
    (gen_random_uuid(), 'gambling', 'Gambling', 'medium'),
    (gen_random_uuid(), 'merchant_services', 'Merchant services', 'low'),
    (gen_random_uuid(), 'illicit', 'Illicit', 'severe'),
    (gen_random_uuid(), 'sanctioned_entity', 'Sanctioned entity', 'severe'),
    (gen_random_uuid(), 'other', 'Other', 'none');

insert into registry_categories (id, slug, name, parent_id, default_risk)
select gen_random_uuid(), child.slug, child.name, parent.id, 'severe'
from (values
    ('darknet_market', 'Darknet market'),
    ('scam', 'Scam'),
    ('ransomware', 'Ransomware'),
    ('stolen_funds', 'Stolen funds')
) as child (slug, name)
cross join registry_categories parent
where parent.slug = 'illicit';

create table registry_entities (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    kind text not null check (kind in ('organization', 'person', 'protocol', 'unknown_actor')),
    name text not null,
    aliases text[] not null default '{}',
    parent_id uuid references registry_entities (id),
    jurisdiction text,
    website text,
    description text not null default '',
    risk_override text check (risk_override in ('none', 'low', 'medium', 'high', 'severe')),
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    updated_at timestamptz not null,
    check (owner_user_id is null or owner_team_id is null),
    check (parent_id is null or parent_id <> id)
);

create index registry_entities_name_idx on registry_entities (lower(name));
create index registry_entities_parent_idx on registry_entities (parent_id) where parent_id is not null;
create index registry_entities_team_idx on registry_entities (owner_team_id) where owner_team_id is not null;
create index registry_entities_user_idx on registry_entities (owner_user_id) where owner_user_id is not null;

create table registry_entity_categories (
    entity_id uuid not null references registry_entities (id) on delete cascade,
    category_id uuid not null references registry_categories (id),
    primary key (entity_id, category_id)
);

create index registry_entity_categories_category_idx on registry_entity_categories (category_id);

create table registry_operations (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    kind text not null check (kind in (
        'cluster_create', 'cluster_add', 'cluster_merge', 'cluster_split',
        'attribution_create', 'attribution_retire', 'revert'
    )),
    reason text not null,
    cluster_ids uuid[] not null default '{}',
    payload jsonb not null default '{}',
    actor_id uuid not null references users (id),
    source_kind text not null check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    reverts uuid references registry_operations (id),
    reverted_by uuid references registry_operations (id),
    created_at timestamptz not null,
    check (owner_user_id is null or owner_team_id is null)
);

create index registry_operations_clusters_idx on registry_operations using gin (cluster_ids);

create table registry_clusters (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    scope uuid generated always as (
        coalesce(owner_team_id, owner_user_id, '00000000-0000-0000-0000-000000000000'::uuid)
    ) stored,
    chain_id bigint not null,
    size integer not null default 0,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    updated_at timestamptz not null,
    added_by_op uuid not null references registry_operations (id),
    retired_at timestamptz,
    retired_by_op uuid references registry_operations (id),
    merged_into uuid references registry_clusters (id),
    check (owner_user_id is null or owner_team_id is null)
);

create index registry_clusters_added_idx on registry_clusters (added_by_op);
create index registry_clusters_retired_idx on registry_clusters (retired_by_op) where retired_by_op is not null;

create table registry_cluster_members (
    id uuid primary key,
    cluster_id uuid not null references registry_clusters (id),
    scope uuid not null,
    chain_id bigint not null,
    address bytea not null check (length(address) = 20),
    heuristic text not null check (heuristic in (
        'common_input_ownership', 'change_detection', 'deposit_pattern',
        'common_funder', 'common_deployer', 'behavioral', 'manual'
    )),
    added_by_op uuid not null references registry_operations (id),
    added_at timestamptz not null,
    retired_by_op uuid references registry_operations (id),
    retired_at timestamptz
);

create unique index registry_members_active_key on registry_cluster_members (scope, chain_id, address)
    where retired_at is null;
create index registry_members_cluster_idx on registry_cluster_members (cluster_id, id)
    where retired_at is null;
create index registry_members_address_idx on registry_cluster_members (chain_id, address)
    where retired_at is null;
create index registry_members_added_idx on registry_cluster_members (added_by_op);
create index registry_members_retired_idx on registry_cluster_members (retired_by_op)
    where retired_by_op is not null;

create table registry_attributions (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    target text not null check (target in ('address', 'cluster')),
    chain_id bigint not null,
    address bytea check (address is null or length(address) = 20),
    cluster_id uuid references registry_clusters (id),
    entity_id uuid not null references registry_entities (id),
    role text not null check (role in (
        'deposit', 'hot_wallet', 'cold_wallet', 'sweeper', 'withdrawal',
        'contract', 'personal', 'unknown'
    )),
    method text not null check (method in (
        'direct_test_tx', 'partner', 'law_enforcement', 'osint',
        'sanctions_list', 'heuristic', 'manual'
    )),
    source_kind text not null check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    confidence real not null check (confidence >= 0 and confidence <= 1),
    evidence text not null default '',
    valid_from timestamptz,
    valid_to timestamptz,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    added_by_op uuid not null references registry_operations (id),
    restored_from uuid references registry_attributions (id),
    retired_at timestamptz,
    retired_by_op uuid references registry_operations (id),
    check (owner_user_id is null or owner_team_id is null),
    check ((target = 'address') = (address is not null)),
    check ((target = 'cluster') = (cluster_id is not null)),
    check (valid_from is null or valid_to is null or valid_to > valid_from)
);

create index registry_attributions_address_idx on registry_attributions (chain_id, address)
    where retired_at is null and address is not null;
create index registry_attributions_cluster_idx on registry_attributions (cluster_id)
    where retired_at is null and cluster_id is not null;
create index registry_attributions_entity_idx on registry_attributions (entity_id)
    where retired_at is null;
create index registry_attributions_added_idx on registry_attributions (added_by_op);
create index registry_attributions_retired_idx on registry_attributions (retired_by_op)
    where retired_by_op is not null;

create table identity_fields (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    scope uuid generated always as (
        coalesce(owner_team_id, owner_user_id, '00000000-0000-0000-0000-000000000000'::uuid)
    ) stored,
    key text not null check (key ~ '^[a-z][a-z0-9_]{0,47}$'),
    label text not null,
    kind text not null check (kind in (
        'text', 'url', 'email', 'phone', 'handle', 'date', 'country', 'enum'
    )),
    applies_to text[] not null default '{}',
    multiple boolean not null default true,
    sensitive boolean not null default false,
    options text[] not null default '{}',
    position integer not null default 0,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    retired_at timestamptz,
    check (owner_user_id is null or owner_team_id is null)
);

create unique index identity_fields_key on identity_fields (scope, key) where retired_at is null;

insert into identity_fields (id, key, label, kind, applies_to, multiple, sensitive, options, position) values
    (gen_random_uuid(), 'full_name', 'Full name', 'text', '{person}', true, false, '{}', 10),
    (gen_random_uuid(), 'legal_name', 'Legal name', 'text', '{organization}', true, false, '{}', 20),
    (gen_random_uuid(), 'registration_number', 'Registration number', 'text', '{organization}', true, false, '{}', 30),
    (gen_random_uuid(), 'country', 'Country', 'country', '{}', true, false, '{}', 40),
    (gen_random_uuid(), 'twitter', 'X / Twitter', 'handle', '{}', true, false, '{}', 50),
    (gen_random_uuid(), 'telegram', 'Telegram', 'handle', '{}', true, false, '{}', 60),
    (gen_random_uuid(), 'github', 'GitHub', 'handle', '{}', true, false, '{}', 70),
    (gen_random_uuid(), 'farcaster', 'Farcaster', 'handle', '{}', true, false, '{}', 80),
    (gen_random_uuid(), 'ens', 'ENS name', 'text', '{}', true, false, '{}', 90),
    (gen_random_uuid(), 'linkedin', 'LinkedIn', 'url', '{}', true, false, '{}', 100),
    (gen_random_uuid(), 'email', 'Email', 'email', '{}', true, true, '{}', 110),
    (gen_random_uuid(), 'phone', 'Phone', 'phone', '{}', true, true, '{}', 120),
    (gen_random_uuid(), 'date_of_birth', 'Date of birth', 'date', '{person}', false, true, '{}', 130),
    (gen_random_uuid(), 'position', 'Position', 'enum', '{person}', true, false,
        '{founder,ceo,cto,developer,operator,employee,investor}', 140);

create table identity_facts (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    entity_id uuid not null references registry_entities (id) on delete cascade,
    field_id uuid not null references identity_fields (id),
    value text not null,
    method text not null check (method in (
        'direct_test_tx', 'partner', 'law_enforcement', 'osint',
        'sanctions_list', 'heuristic', 'manual'
    )),
    source_kind text not null check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    confidence real not null check (confidence >= 0 and confidence <= 1),
    evidence text not null default '',
    observed_at timestamptz,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    retired_at timestamptz,
    retired_by uuid references users (id),
    check (owner_user_id is null or owner_team_id is null)
);

create index identity_facts_entity_idx on identity_facts (entity_id) where retired_at is null;
create index identity_facts_value_idx on identity_facts (field_id, lower(value)) where retired_at is null;

create table identity_relations (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    from_entity uuid not null references registry_entities (id) on delete cascade,
    to_entity uuid not null references registry_entities (id) on delete cascade,
    kind text not null check (kind in (
        'member_of', 'founder_of', 'owner_of', 'controls', 'alias_of', 'same_as', 'associated_with'
    )),
    method text not null check (method in (
        'direct_test_tx', 'partner', 'law_enforcement', 'osint',
        'sanctions_list', 'heuristic', 'manual'
    )),
    source_kind text not null check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    confidence real not null check (confidence >= 0 and confidence <= 1),
    evidence text not null default '',
    valid_from timestamptz,
    valid_to timestamptz,
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    retired_at timestamptz,
    retired_by uuid references users (id),
    check (owner_user_id is null or owner_team_id is null),
    check (from_entity <> to_entity),
    check (valid_from is null or valid_to is null or valid_to > valid_from)
);

create index identity_relations_from_idx on identity_relations (from_entity) where retired_at is null;
create index identity_relations_to_idx on identity_relations (to_entity) where retired_at is null;

create table identity_claims (
    id uuid primary key,
    owner_user_id uuid references users (id) on delete cascade,
    owner_team_id uuid references teams (id) on delete cascade,
    kind text not null check (kind in ('attribution', 'fact', 'relation')),
    payload jsonb not null,
    source_kind text not null check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    confidence real not null check (confidence >= 0 and confidence <= 1),
    status text not null check (status in ('pending', 'accepted', 'rejected')),
    created_by uuid not null references users (id),
    created_at timestamptz not null,
    decided_by uuid references users (id),
    decided_at timestamptz,
    decision_note text not null default '',
    result_id uuid,
    check (owner_user_id is null or owner_team_id is null)
);

create index identity_claims_pending_idx on identity_claims (id) where status = 'pending';
