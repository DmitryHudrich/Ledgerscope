create table shared_rpc_nodes (
    id uuid primary key,
    chain_id bigint not null,
    url text not null,
    headers jsonb not null default '[]'::jsonb,
    enabled boolean not null default true,
    source text not null,
    created_at timestamptz not null
);

create unique index shared_rpc_nodes_unique_url on shared_rpc_nodes (chain_id, url);
create index shared_rpc_nodes_chain_idx on shared_rpc_nodes (chain_id, created_at);
