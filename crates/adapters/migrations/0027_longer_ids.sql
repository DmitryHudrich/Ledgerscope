do $$
declare
    held record;
    wider text;
begin
    for held in
        select c.conname, c.conrelid::regclass as place, pg_get_constraintdef(c.oid) as body
        from pg_constraint c
        join pg_namespace n on n.oid = c.connamespace
        where c.contype = 'c'
          and n.nspname = current_schema()
          and pg_get_constraintdef(c.oid) ~ 'length\((address|tx_hash)\) = (20|32)'
    loop
        wider := regexp_replace(held.body, 'length\(address\) = 20', 'length(address) between 20 and 64', 'g');
        wider := regexp_replace(wider, 'length\(tx_hash\) = 32', 'length(tx_hash) between 32 and 64', 'g');
        execute format('alter table %s drop constraint %I', held.place, held.conname);
        execute format('alter table %s add constraint %I %s', held.place, held.conname, wider);
    end loop;
end
$$;
