alter table registry_entities add column case_id uuid references cases (id) on delete cascade;
alter table registry_operations add column case_id uuid references cases (id) on delete cascade;
alter table registry_clusters add column case_id uuid references cases (id) on delete cascade;
alter table registry_attributions add column case_id uuid references cases (id) on delete cascade;
alter table identity_fields add column case_id uuid references cases (id) on delete cascade;
alter table identity_facts add column case_id uuid references cases (id) on delete cascade;
alter table identity_relations add column case_id uuid references cases (id) on delete cascade;
alter table identity_claims add column case_id uuid references cases (id) on delete cascade;
alter table labels add column case_id uuid references cases (id) on delete cascade;

alter table registry_entities drop constraint registry_entities_one_scope;
alter table registry_entities add constraint registry_entities_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table registry_operations drop constraint registry_operations_one_scope;
alter table registry_operations add constraint registry_operations_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table registry_clusters drop constraint registry_clusters_one_scope;
alter table registry_clusters add constraint registry_clusters_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table registry_attributions drop constraint registry_attributions_one_scope;
alter table registry_attributions add constraint registry_attributions_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table identity_fields drop constraint identity_fields_one_scope;
alter table identity_fields add constraint identity_fields_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table identity_facts drop constraint identity_facts_one_scope;
alter table identity_facts add constraint identity_facts_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table identity_relations drop constraint identity_relations_one_scope;
alter table identity_relations add constraint identity_relations_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table identity_claims drop constraint identity_claims_one_scope;
alter table identity_claims add constraint identity_claims_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);
alter table labels drop constraint labels_one_scope;
alter table labels add constraint labels_one_scope
    check (num_nonnulls(owner_user_id, owner_team_id, canvas_id, case_id) <= 1);

drop index identity_fields_key;
alter table identity_fields drop column scope;
alter table identity_fields add column scope uuid generated always as (
    coalesce(owner_team_id, owner_user_id, canvas_id, case_id, '00000000-0000-0000-0000-000000000000'::uuid)
) stored;
create unique index identity_fields_key on identity_fields (scope, key) where retired_at is null;

alter table registry_clusters drop column scope;
alter table registry_clusters add column scope uuid generated always as (
    coalesce(owner_team_id, owner_user_id, canvas_id, case_id, '00000000-0000-0000-0000-000000000000'::uuid)
) stored;

drop index labels_unique_value;
create unique index labels_unique_value on labels (
    coalesce(owner_user_id, owner_team_id, canvas_id, case_id, '00000000-0000-0000-0000-000000000000'::uuid),
    chain_id, address, lower(value)
);

create index registry_entities_case_idx on registry_entities (case_id) where case_id is not null;
create index registry_operations_case_idx on registry_operations (case_id) where case_id is not null;
create index registry_clusters_case_idx on registry_clusters (case_id) where case_id is not null;
create index registry_attributions_case_idx on registry_attributions (case_id) where case_id is not null;
create index identity_fields_case_idx on identity_fields (case_id) where case_id is not null;
create index identity_facts_case_idx on identity_facts (case_id) where case_id is not null;
create index identity_relations_case_idx on identity_relations (case_id) where case_id is not null;
create index identity_claims_case_idx on identity_claims (case_id) where case_id is not null;
create index labels_case_idx on labels (case_id) where case_id is not null;
