alter table labels add column confidence smallint not null default 100
    check (confidence between 0 and 100);

alter table label_versions add column confidence smallint not null default 100
    check (confidence between 0 and 100);

alter table label_marks add column confidence smallint
    check (confidence between 0 and 100);

alter table label_marks drop constraint label_marks_check;

alter table label_marks add constraint label_marks_check check (not (hidden and main));
