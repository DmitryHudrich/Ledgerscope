alter table registry_entities add column canvas_id uuid references canvases (id);
alter table registry_operations add column canvas_id uuid references canvases (id);
alter table registry_clusters add column canvas_id uuid references canvases (id);
alter table registry_attributions add column canvas_id uuid references canvases (id);
alter table identity_fields add column canvas_id uuid references canvases (id);
alter table identity_facts add column canvas_id uuid references canvases (id);
alter table identity_relations add column canvas_id uuid references canvases (id);
alter table identity_claims add column canvas_id uuid references canvases (id);

alter table registry_entities add constraint registry_entities_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table registry_operations add constraint registry_operations_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table registry_clusters add constraint registry_clusters_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table registry_attributions add constraint registry_attributions_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table identity_fields add constraint identity_fields_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table identity_facts add constraint identity_facts_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table identity_relations add constraint identity_relations_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);
alter table identity_claims add constraint identity_claims_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);

drop index identity_fields_key;
alter table identity_fields drop column scope;
alter table identity_fields add column scope uuid generated always as (
    coalesce(owner_team_id, owner_user_id, canvas_id, '00000000-0000-0000-0000-000000000000'::uuid)
) stored;
create unique index identity_fields_key on identity_fields (scope, key) where retired_at is null;

alter table registry_clusters drop column scope;
alter table registry_clusters add column scope uuid generated always as (
    coalesce(owner_team_id, owner_user_id, canvas_id, '00000000-0000-0000-0000-000000000000'::uuid)
) stored;

create index registry_entities_canvas_idx on registry_entities (canvas_id) where canvas_id is not null;
create index registry_operations_canvas_idx on registry_operations (canvas_id) where canvas_id is not null;
create index registry_clusters_canvas_idx on registry_clusters (canvas_id) where canvas_id is not null;
create index registry_attributions_canvas_idx on registry_attributions (canvas_id) where canvas_id is not null;
create index identity_fields_canvas_idx on identity_fields (canvas_id) where canvas_id is not null;
create index identity_facts_canvas_idx on identity_facts (canvas_id) where canvas_id is not null;
create index identity_relations_canvas_idx on identity_relations (canvas_id) where canvas_id is not null;
create index identity_claims_canvas_idx on identity_claims (canvas_id) where canvas_id is not null;

alter table identity_facts add column field_key text;
update identity_facts x set field_key = f.key from identity_fields f where f.id = x.field_id;
alter table identity_facts alter column field_key set not null;
alter table identity_facts alter column field_id drop not null;
alter table identity_facts add constraint identity_facts_field_key
    check (field_key ~ '^[a-z][a-z0-9_]{0,47}$');
create index identity_facts_key_idx on identity_facts (field_key) where retired_at is null;

do $$
declare
    found record;
begin
    for found in
        select conname from pg_constraint
        where conrelid = 'labels'::regclass and contype = 'c'
          and pg_get_constraintdef(oid) like '%owner_team_id%'
    loop
        execute format('alter table labels drop constraint %I', found.conname);
    end loop;
end
$$;

alter table labels add column canvas_id uuid references canvases (id) on delete cascade;
alter table labels add constraint labels_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id) <= 1);

drop index labels_unique_value;
create unique index labels_unique_value on labels (
    coalesce(owner_user_id, owner_team_id, canvas_id, '00000000-0000-0000-0000-000000000000'::uuid),
    chain_id, address, lower(value)
);
create index labels_canvas_idx on labels (canvas_id) where canvas_id is not null;
create index labels_global_idx on labels (chain_id, address)
    where owner_user_id is null and owner_team_id is null and canvas_id is null;
