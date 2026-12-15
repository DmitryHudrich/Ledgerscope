create table rpc_discovered (
    chain_id bigint primary key,
    discovered_at timestamptz not null
);

insert into rpc_discovered (chain_id, discovered_at)
select distinct chain_id, now() from shared_rpc_nodes;
