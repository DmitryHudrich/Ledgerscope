alter table cases alter column number drop identity;
alter table cases drop constraint cases_number_key;
create unique index cases_number_key on cases (coalesce(owner_team_id, owner_user_id), number);

create table case_counters (
    space uuid primary key,
    last bigint not null
);

insert into case_counters (space, last)
select coalesce(owner_team_id, owner_user_id), max(number) from cases group by 1;
