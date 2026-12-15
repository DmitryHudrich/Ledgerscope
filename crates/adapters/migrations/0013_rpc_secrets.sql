alter table rpc_nodes add column url_hash text;
alter table shared_rpc_nodes add column url_hash text;

drop index rpc_nodes_unique_url;
create unique index rpc_nodes_unique_url on rpc_nodes (user_id, chain_id, coalesce(url_hash, url));

drop index shared_rpc_nodes_unique_url;
create unique index shared_rpc_nodes_unique_url on shared_rpc_nodes (chain_id, coalesce(url_hash, url));
