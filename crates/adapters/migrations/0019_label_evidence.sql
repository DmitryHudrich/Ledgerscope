alter table labels add column evidence text not null default '';

alter table label_versions add column evidence text not null default '';

alter table label_marks add column evidence text;

update labels set evidence = left(concat_ws('; ',
    case source_kind
        when 'provider' then 'Reported by the service ' || source_name
        when 'agent' then 'Set by the agent ' || source_name
        else 'Derived by the heuristic ' || source_name
    end,
    'note: ' || nullif(trim(note), ''),
    'reference: ' || nullif(trim(source_ref), '')
), 1000)
where source_kind <> 'user';

update label_versions set evidence = left(concat_ws('; ',
    case source_kind
        when 'provider' then 'Reported by the service ' || source_name
        when 'agent' then 'Set by the agent ' || source_name
        else 'Derived by the heuristic ' || source_name
    end,
    'note: ' || nullif(trim(note), ''),
    'reference: ' || nullif(trim(source_ref), '')
), 1000)
where source_kind <> 'user';
