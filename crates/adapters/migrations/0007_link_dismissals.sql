create table registry_link_dismissals (
    id uuid primary key,
    user_id uuid not null references users (id) on delete cascade,
    low_entity uuid not null references registry_entities (id) on delete cascade,
    high_entity uuid not null references registry_entities (id) on delete cascade,
    basis text not null check (length(basis) between 1 and 300),
    label text not null default '',
    value text not null default '',
    created_at timestamptz not null,
    check (low_entity < high_entity),
    unique (user_id, low_entity, high_entity, basis)
);

create index registry_link_dismissals_user_idx on registry_link_dismissals (user_id);
