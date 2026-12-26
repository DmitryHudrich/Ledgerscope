import { useMemo, useState, type Dispatch, type ReactNode, type SetStateAction } from 'react';

import { KIND_TITLE, RELATION_TITLE, humanize, registryApi, type Entity } from '../../api/registry';
import type { ChainInfo } from '../../api/types';
import type { Current, ExchangeFile, FileEntity } from '../../lib/registryExchange';
import {
  categorySlug,
  entityChoice,
  entityPlan,
  type AddressMove,
  type Choices,
  type EntityChoice,
  type EntityPlan,
  type Property,
  type Side,
} from '../../lib/registryImport';
import { errorText } from '../Modal';
import { Button, Checkbox, cx, focusRing } from '../ui';
import { EntityPicker, Select, percent } from './common';

type Show = 'all' | 'new' | 'conflicts' | 'merged' | 'skipped';

const SHOW_TITLE: Record<Show, string> = { all: 'All', new: 'New', conflicts: 'With conflicts', merged: 'Merged', skipped: 'Skipped' };
const PROPERTY_TITLE: Record<Property, string> = {
  name: 'Name',
  kind: 'Kind',
  jurisdiction: 'Jurisdiction',
  website: 'Website',
  description: 'Description',
  risk_override: 'Risk',
};
const PAGE = 100;

interface Props {
  file: ExchangeFile;
  current: Current;
  choices: Choices;
  chains: ChainInfo[];
  onChange: Dispatch<SetStateAction<Choices | null>>;
  onCurrent: Dispatch<SetStateAction<Current | null>>;
}

export function EntitiesStep({ file, current, choices, chains, onChange, onCurrent }: Props) {
  const [show, setShow] = useState<Show>('all');
  const [limit, setLimit] = useState(PAGE);
  const names = useMemo(() => new Map(chains.map((chain) => [chain.chain_id, chain.name] as const)), [chains]);
  const rows = useMemo(
    () => file.entities.map((entity) => ({ entity, choice: choices.entities[entity.ref], plan: entityPlan(entity, choices, current) })),
    [choices, current, file],
  );
  const fits: Record<Show, (row: (typeof rows)[number]) => boolean> = {
    all: () => true,
    new: (row) => row.choice.action === 'create',
    conflicts: (row) => row.choice.action !== 'skip' && row.plan.conflicts > 0,
    merged: (row) => row.choice.action === 'merge',
    skipped: (row) => row.choice.action === 'skip',
  };
  const shown = rows.filter(fits[show]);

  const set = (ref: string, next: EntityChoice) => onChange((held) => held && { ...held, entities: { ...held.entities, [ref]: next } });

  const all = (run: (entity: FileEntity, choice: EntityChoice, plan: EntityPlan) => EntityChoice) => onChange((held) => held && {
    ...held,
    entities: { ...held.entities, ...Object.fromEntries(shown.map(({ entity, choice, plan }) => [entity.ref, run(entity, choice, plan)])) },
  });

  const resolve = (side: Side) => all((_, choice, plan) => ({
    ...choice,
    sides: Object.fromEntries(plan.properties.map((item) => [item.property, item.mine === null ? item.side : side])),
    moves: Object.fromEntries(plan.addresses.filter((item) => item.state === 'conflict').map((item) => [item.key, side === 'mine' ? 'skip' : 'move'])),
    facts: Object.fromEntries(plan.facts.filter((item) => item.state === 'conflict' && item.mine?.value !== null).map((item) => [item.index, side])),
  }));

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-3 text-xs">
      <div className="flex flex-wrap items-center gap-1">
        {(Object.keys(SHOW_TITLE) as Show[]).map((item) => (
          <Button key={item} aria-pressed={show === item} onClick={() => { setShow(item); setLimit(PAGE); }}>
            <span>{SHOW_TITLE[item]}</span> <span className="tabular-nums">{rows.filter(fits[item]).length}</span>
          </Button>
        ))}
        <span className="ml-auto flex flex-wrap items-center gap-1">
          <span className="text-text-muted">For the listed</span>
          <Button onClick={() => resolve('mine')}>Keep mine</Button>
          <Button onClick={() => resolve('theirs')}>Take from the file</Button>
          <Button onClick={() => all((_, choice) => ({ ...choice, action: 'skip' }))}>Skip</Button>
          <Button onClick={() => all((entity, choice) => (choice.action !== 'skip' ? choice : { ...choice, action: choice.target ? 'merge' : 'create', target: entity ? choice.target : '' }))}>Bring back</Button>
        </span>
      </div>
      <div className="grid gap-1.5">
        {shown.slice(0, limit).map(({ entity, choice, plan }) => (
          <EntityRow key={entity.ref} entity={entity} choice={choice} plan={plan} choices={choices} names={names} onChange={(next) => set(entity.ref, next)} onCurrent={onCurrent} />
        ))}
        {shown.length === 0 && <span className="py-2 text-text-muted">Nothing here</span>}
        {shown.length > limit && <Button className="justify-self-start" onClick={() => setLimit(limit + PAGE)}>Show more</Button>}
      </div>
      {file.relations.length > 0 && <Relations file={file} choices={choices} onChange={onChange} />}
    </div>
  );
}

function toggled<T>(set: ReadonlySet<T>, item: T, off: boolean): Set<T> {
  const next = new Set(set);
  if (off) next.add(item);
  else next.delete(item);
  return next;
}

function EntityRow({ entity, choice, plan, choices, names, onChange, onCurrent }: {
  entity: FileEntity;
  choice: EntityChoice;
  plan: EntityPlan;
  choices: Choices;
  names: Map<number, string>;
  onChange: (next: EntityChoice) => void;
  onCurrent: Dispatch<SetStateAction<Current | null>>;
}) {
  const [open, setOpen] = useState(false);
  const [picking, setPicking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const skipped = choice.action === 'skip';
  const lost = [...new Set(entity.categories)].filter((slug) => categorySlug(slug, choices) === null);

  const pick = async (target: Entity) => {
    setError(null);
    try {
      const detail = await registryApi.entity(target.id);
      onCurrent((held) => held && { ...held, details: new Map(held.details).set(target.id, detail) });
      onChange(entityChoice(entity, detail.entity));
      setPicking(false);
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  return (
    <article className={cx('rounded-ui-sm border', plan.conflicts > 0 && !skipped ? 'border-[color-mix(in_srgb,var(--critical)_45%,transparent)]' : 'border-hairline', skipped && 'opacity-60')}>
      <div className="flex flex-wrap items-center gap-2 px-3 py-2">
        <button type="button" className={cx('flex min-w-0 flex-1 cursor-pointer items-center gap-2 border-0 bg-transparent p-0 text-left', focusRing)} aria-expanded={open} onClick={() => setOpen(!open)}>
          <span className="w-3 text-text-muted" aria-hidden="true">{open ? '▾' : '▸'}</span>
          <strong className="truncate" data-no-i18n>{entity.name}</strong>
          <span className="text-text-muted">{KIND_TITLE[entity.kind]}</span>
          {plan.target && !skipped && <span className="truncate text-text-secondary" data-no-i18n>→ {plan.target.name}</span>}
        </button>
        {!skipped && (plan.conflicts > 0
          ? <span className="text-critical"><span>Conflicts</span> {plan.conflicts}</span>
          : choice.action === 'merge' && plan.additions === 0
            ? <span className="text-text-muted">Nothing new</span>
            : <span className="text-good"><span>Adds</span> {plan.additions}</span>)}
        <Select
          aria-label={`Action for ${entity.name}`}
          value={choice.action}
          onChange={(event) => {
            const action = event.target.value as EntityChoice['action'];
            if (action === 'merge' && !choice.target) {
              setOpen(true);
              setPicking(true);
              return;
            }
            setPicking(false);
            onChange({ ...choice, action });
          }}
        >
          <option value="create">Create</option>
          <option value="merge">Merge</option>
          <option value="skip">Skip</option>
        </Select>
      </div>
      {open && (
        <div className="grid gap-3 border-t border-hairline px-3 py-3">
          {error && <p className="m-0 text-critical" role="alert">{error}</p>}
          {(picking || choice.action === 'merge') && (
            <Section title="Merge into">
              {!picking && plan.target && (
                <div className="flex items-center gap-2"><strong data-no-i18n>{plan.target.name}</strong><Button onClick={() => setPicking(true)}>Choose another</Button></div>
              )}
              {picking && <EntityPicker onPick={(target) => void pick(target)} />}
              {!plan.writable && <p className="m-0 text-text-secondary">You cannot edit this entity. If it is global, the addresses and facts are added next to it in the chosen scope, its own description stays.</p>}
            </Section>
          )}
          {!skipped && (
            <>
              {plan.properties.length > 0 && (
                <Section title="Description">
                  {plan.properties.map((item) => (
                    <Versus
                      key={item.property}
                      title={PROPERTY_TITLE[item.property]}
                      mine={item.mine}
                      theirs={item.theirs}
                      side={item.side}
                      disabled={!plan.writable}
                      onSide={(side) => onChange({ ...choice, sides: { ...choice.sides, [item.property]: side } })}
                    />
                  ))}
                </Section>
              )}
              {plan.aliases.length > 0 && (
                <Section title="Aliases">
                  <div className="flex flex-wrap gap-x-4">
                    {plan.aliases.map((alias) => (
                      <Checkbox key={alias} checked={!choice.offAliases.has(alias)} onChange={(event) => onChange({ ...choice, offAliases: toggled(choice.offAliases, alias, !event.target.checked) })}><span data-no-i18n>{alias}</span></Checkbox>
                    ))}
                  </div>
                </Section>
              )}
              {(plan.categories.length > 0 || lost.length > 0) && (
                <Section title="Categories">
                  <div className="flex flex-wrap gap-x-4">
                    {plan.categories.map((slug) => (
                      <Checkbox key={slug} checked={!choice.offCategories.has(slug)} onChange={(event) => onChange({ ...choice, offCategories: toggled(choice.offCategories, slug, !event.target.checked) })}><span data-no-i18n>{slug}</span></Checkbox>
                    ))}
                  </div>
                  {lost.length > 0 && <span className="text-text-muted"><span>Skipped on the previous step</span>: <span data-no-i18n>{lost.join(', ')}</span></span>}
                </Section>
              )}
              {entity.parent && (
                <Checkbox checked={choice.parent} onChange={(event) => onChange({ ...choice, parent: event.target.checked })}>Take the parent entity from the file</Checkbox>
              )}
              {plan.addresses.length > 0 && <Addresses plan={plan} choice={choice} names={names} onChange={onChange} />}
              {plan.facts.length > 0 && (
                <Section title="Facts">
                  {plan.facts.map((item) => (
                    item.state === 'conflict' ? (
                      <Versus
                        key={item.index}
                        title={item.label}
                        mine={item.mine?.value ?? 'hidden from you'}
                        theirs={item.value}
                        side={choice.facts[item.index] ?? 'mine'}
                        disabled={item.mine?.value === null}
                        onSide={(side) => onChange({ ...choice, facts: { ...choice.facts, [item.index]: side } })}
                      />
                    ) : (
                      <div key={item.index} className="flex min-w-0 items-center gap-2">
                        {item.state === 'new'
                          ? <Checkbox checked={!choice.offFacts.has(item.index)} onChange={(event) => onChange({ ...choice, offFacts: toggled(choice.offFacts, item.index, !event.target.checked) })}><span className="text-xs" data-no-i18n>{item.label}: {item.value}</span></Checkbox>
                          : <span className="text-text-muted" data-no-i18n>{item.label}: {item.value}</span>}
                        {item.state === 'same' && <span className="text-text-muted">already there</span>}
                        {item.state === 'skipped' && <span className="text-text-muted">will not be imported</span>}
                      </div>
                    )
                  ))}
                </Section>
              )}
            </>
          )}
        </div>
      )}
    </article>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="grid min-w-0 gap-1">
      <h4 className="m-0 text-[10px] uppercase tracking-[0.07em] text-text-muted">{title}</h4>
      {children}
    </section>
  );
}

function Versus({ title, mine, theirs, side, disabled, onSide }: {
  title: string;
  mine: string | null;
  theirs: string;
  side: Side;
  disabled: boolean;
  onSide: (side: Side) => void;
}) {
  const option = (value: Side, label: string, text: string | null) => (
    <label className={cx('flex min-w-0 flex-1 cursor-pointer items-start gap-2 rounded-ui-sm border px-2 py-1', side === value ? 'border-accent' : 'border-hairline')}>
      <input type="radio" className="m-0 mt-0.5 accent-accent" checked={side === value} disabled={disabled} onChange={() => onSide(value)} />
      <span className="min-w-0"><span className="text-text-muted">{label}</span><br /><span className="break-words" data-no-i18n>{text ?? '—'}</span></span>
    </label>
  );
  return (
    <div className="grid grid-cols-[110px_minmax(0,1fr)] items-center gap-2" role="radiogroup" aria-label={title}>
      <span className="text-text-secondary">{title}</span>
      <div className="flex min-w-0 gap-2">{option('mine', 'Mine', mine)}{option('theirs', 'From the file', theirs)}</div>
    </div>
  );
}

function Addresses({ plan, choice, names, onChange }: {
  plan: EntityPlan;
  choice: EntityChoice;
  names: Map<number, string>;
  onChange: (next: EntityChoice) => void;
}) {
  const [limit, setLimit] = useState(PAGE);
  const free = plan.addresses.filter((item) => item.state === 'new');
  const allOn = free.every((item) => !choice.offAddresses.has(item.key));
  const ordered = [...plan.addresses].sort((a, b) => Number(b.state === 'conflict') - Number(a.state === 'conflict'));
  return (
    <Section title="Addresses">
      {free.length > 1 && (
        <Checkbox checked={allOn} onChange={(event) => onChange({ ...choice, offAddresses: event.target.checked ? new Set() : new Set(free.map((item) => item.key)) })}>All new addresses</Checkbox>
      )}
      <div className="grid max-h-72 content-start gap-1 overflow-y-auto">
        {ordered.slice(0, limit).map((item) => (
          <div key={item.key} className="flex flex-wrap items-center gap-x-2 gap-y-0.5" title={[item.item.provenance.source_name, item.item.provenance.evidence].filter(Boolean).join('\n')}>
            <input
              type="checkbox"
              className={cx('m-0 size-[14px] accent-accent', focusRing)}
              aria-label={item.item.address}
              disabled={item.state !== 'new'}
              checked={item.state === 'new' ? !choice.offAddresses.has(item.key) : item.state === 'conflict' && (choice.moves[item.key] ?? 'skip') !== 'skip'}
              onChange={(event) => onChange({ ...choice, offAddresses: toggled(choice.offAddresses, item.key, !event.target.checked) })}
            />
            <span className="break-all font-mono-ui text-[11px]" data-no-i18n>{item.item.address}</span>
            <span className="text-text-muted" data-no-i18n>{names.get(item.item.chain) ?? item.item.chain}</span>
            <span className="text-text-muted">{humanize(item.item.role)}</span>
            <span className="tabular-nums text-text-muted">{percent(item.item.provenance.confidence)}</span>
            {item.state === 'same' && <span className="text-text-muted">already there</span>}
            {item.state === 'conflict' && (
              <span className="flex items-center gap-2 text-critical">
                <span><span>Belongs to</span> <span data-no-i18n>{item.others.map((holder) => holder.name).join(', ')}</span></span>
                <Select aria-label={`Conflict on ${item.item.address}`} value={choice.moves[item.key] ?? 'skip'} onChange={(event) => onChange({ ...choice, moves: { ...choice.moves, [item.key]: event.target.value as AddressMove } })}>
                  <option value="skip">Leave as is</option>
                  <option value="move">Move here</option>
                  <option value="both">Attribute to both</option>
                </Select>
              </span>
            )}
          </div>
        ))}
        {ordered.length > limit && <Button className="justify-self-start" onClick={() => setLimit(limit + PAGE)}>Show more</Button>}
      </div>
    </Section>
  );
}

function Relations({ file, choices, onChange }: { file: ExchangeFile; choices: Choices; onChange: Dispatch<SetStateAction<Choices | null>> }) {
  const [limit, setLimit] = useState(PAGE);
  const names = new Map(file.entities.map((entity) => [entity.ref, entity.name] as const));
  return (
    <Section title="Relations">
      <div className="grid max-h-60 content-start overflow-y-auto">
        {file.relations.slice(0, limit).map((relation, index) => {
          const broken = [relation.from, relation.to].some((ref) => choices.entities[ref]?.action === 'skip');
          return (
            <Checkbox
              key={index}
              checked={!broken && !choices.offRelations.has(index)}
              disabled={broken}
              onChange={(event) => onChange((held) => held && { ...held, offRelations: toggled(held.offRelations, index, !event.target.checked) })}
            >
              <span className="text-xs"><span data-no-i18n>{names.get(relation.from)}</span> <span className="text-text-muted">{RELATION_TITLE[relation.kind]}</span> <span data-no-i18n>{names.get(relation.to)}</span></span>
            </Checkbox>
          );
        })}
        {file.relations.length > limit && <Button className="justify-self-start" onClick={() => setLimit(limit + PAGE)}>Show more</Button>}
      </div>
    </Section>
  );
}
