alter table rpc_nodes add column headers jsonb not null default '[]'::jsonb;
