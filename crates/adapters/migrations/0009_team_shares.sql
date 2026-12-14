alter table registry_entities add column shared_team_ids uuid[] not null default '{}';
alter table registry_attributions add column shared_team_ids uuid[] not null default '{}';
alter table identity_facts add column shared_team_ids uuid[] not null default '{}';
alter table identity_relations add column shared_team_ids uuid[] not null default '{}';
alter table labels add column shared_team_ids uuid[] not null default '{}';

create index registry_entities_shared_idx on registry_entities using gin (shared_team_ids);
create index registry_attributions_shared_idx on registry_attributions using gin (shared_team_ids);
create index identity_facts_shared_idx on identity_facts using gin (shared_team_ids);
create index identity_relations_shared_idx on identity_relations using gin (shared_team_ids);
create index labels_shared_idx on labels using gin (shared_team_ids);

create function registry_inherit_shares() returns trigger language plpgsql as $$
declare
    parent uuid;
begin
    if tg_table_name = 'identity_relations' then
        parent := new.from_entity;
    else
        parent := new.entity_id;
    end if;
    select e.shared_team_ids into new.shared_team_ids
    from registry_entities e
    where e.id = parent
      and e.owner_user_id is not distinct from new.owner_user_id
      and e.owner_team_id is not distinct from new.owner_team_id
      and e.canvas_id is null
      and new.canvas_id is null;
    if new.shared_team_ids is null then
        new.shared_team_ids := '{}';
    end if;
    return new;
end;
$$;

create trigger registry_attributions_shares before insert on registry_attributions
    for each row execute function registry_inherit_shares();
create trigger identity_facts_shares before insert on identity_facts
    for each row execute function registry_inherit_shares();
create trigger identity_relations_shares before insert on identity_relations
    for each row execute function registry_inherit_shares();

create function registry_spread_shares() returns trigger language plpgsql as $$
begin
    update registry_attributions a set shared_team_ids = new.shared_team_ids
    where a.entity_id = new.id
      and a.owner_user_id is not distinct from new.owner_user_id
      and a.owner_team_id is not distinct from new.owner_team_id
      and a.canvas_id is null;
    update identity_facts x set shared_team_ids = new.shared_team_ids
    where x.entity_id = new.id
      and x.owner_user_id is not distinct from new.owner_user_id
      and x.owner_team_id is not distinct from new.owner_team_id
      and x.canvas_id is null;
    update identity_relations r set shared_team_ids = new.shared_team_ids
    where r.from_entity = new.id
      and r.owner_user_id is not distinct from new.owner_user_id
      and r.owner_team_id is not distinct from new.owner_team_id
      and r.canvas_id is null;
    return new;
end;
$$;

create trigger registry_entities_shares after update of shared_team_ids on registry_entities
    for each row when (old.shared_team_ids is distinct from new.shared_team_ids)
    execute function registry_spread_shares();

create function prune_team_shares() returns trigger language plpgsql as $$
begin
    update registry_entities set shared_team_ids = array_remove(shared_team_ids, old.id)
    where shared_team_ids @> array[old.id];
    update labels set shared_team_ids = array_remove(shared_team_ids, old.id)
    where shared_team_ids @> array[old.id];
    return old;
end;
$$;

create trigger teams_prune_shares before delete on teams
    for each row execute function prune_team_shares();
