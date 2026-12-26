create table case_guests (
    case_id uuid not null references cases (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,
    access text not null check (access in ('view', 'edit')),
    created_at timestamptz not null default now(),
    primary key (case_id, user_id)
);

create index case_guests_user_idx on case_guests (user_id);
