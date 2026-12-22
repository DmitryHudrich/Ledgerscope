create table label_mark_versions (
    id uuid primary key,
    user_id uuid not null references users (id) on delete cascade,
    chain_id bigint not null,
    address bytea not null check (length(address) = 20),
    value text not null,
    confidence smallint check (confidence between 0 and 100),
    evidence text,
    created_at timestamptz not null
);

create index label_mark_versions_key_idx
    on label_mark_versions (user_id, chain_id, address, value, created_at desc);

insert into label_mark_versions (id, user_id, chain_id, address, value, confidence, evidence, created_at)
select gen_random_uuid(), user_id, chain_id, address, value, confidence, evidence, now()
from label_marks
where confidence is not null or evidence is not null;
