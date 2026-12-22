create table label_marks (
    user_id uuid not null references users (id) on delete cascade,
    chain_id bigint not null,
    address bytea not null check (length(address) = 20),
    value text not null,
    hidden boolean not null default false,
    main boolean not null default false,
    primary key (user_id, chain_id, address, value),
    check (hidden <> main)
);

create unique index label_marks_one_main on label_marks (user_id, chain_id, address) where main;
