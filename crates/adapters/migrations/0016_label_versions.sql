alter table labels add column source_kind text not null default 'user'
    check (source_kind in ('heuristic', 'provider', 'user', 'agent'));
alter table labels add column source_name text not null default '';
alter table labels add column source_ref text not null default '';

update labels l set source_name = u.name from users u where u.id = l.created_by;

create table label_versions (
    id uuid primary key,
    label_id uuid not null references labels (id) on delete cascade,
    value text not null,
    note text not null default '',
    source_kind text not null
        check (source_kind in ('heuristic', 'provider', 'user', 'agent')),
    source_name text not null,
    source_ref text not null default '',
    changed_by uuid not null references users (id),
    created_at timestamptz not null
);

create index label_versions_label_idx on label_versions (label_id, created_at desc);

insert into label_versions (id, label_id, value, note, source_kind, source_name, source_ref, changed_by, created_at)
select gen_random_uuid(), l.id, l.value, l.note, l.source_kind, l.source_name, l.source_ref, l.created_by, l.updated_at
from labels l;
