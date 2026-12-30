import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';

import type { Me } from '../../api/account';
import type { ChainInfo } from '../../api/types';
import {
  ENTITY_KINDS,
  KIND_TITLE,
  RELATION_KINDS,
  RELATION_TITLE,
  RISKS,
  flattenCategories,
  humanize,
  registryApi,
  scopeRequest,
  ROLES,
  type AddressBatch,
  type AddressRole,
  type Attribution,
  type Category,
  type Entity,
  type EntityDetail,
  type Relation,
  type EntityKind,
  type EntityPatch,
  type Fact,
  type Field,
  type ProvenanceRequest,
  type RelationKind,
  type Risk,
} from '../../api/registry';
import { formatRelative } from '../../lib/format';
import { FormError, errorText } from '../Modal';
import { IconChevron, IconHighlight, IconLock, IconPencil, IconSameValue, IconSearch } from '../Icons';
import { Button, Checkbox, Field as FormField, FieldLabel, Input, cx, focusRing } from '../ui';
import {
  DEFAULT_PROVENANCE,
  EntityPicker,
  ProvenanceFields,
  RiskBadge,
  BasisFactsPicker,
  ScopePicker,
  ShareTeams,
  SharedTags,
  ScopeTag,
  Select,
  scopeValue,
  percent,
  useDebounced,
} from './common';
import { ExchangeAddressesForm } from './ExchangeAddressesForm';
import { addressName } from '../../lib/labelDisplay';
import { readStored, text, useStored, writeStored, type Parse } from '../../lib/stored';

export interface CanvasBridge {
  valueAddresses: (field: string, value: string) => string[];
  isHighlighted: (ids: string[]) => boolean;
  onHighlight: (ids: string[]) => void;
  onUnhighlight: (ids: string[]) => void;
  selectedEntities: Array<{ id: string; name: string }>;
  plainEntities: ReadonlySet<string>;
  onTogglePlain: (entityId: string) => void;
}

interface Props {
  me: Me;
  chains: ChainInfo[];
  defaultChain: number | null;
  initialEntity: string | null;
  onFocusAddress: (chainId: number, address: string) => void;
  canvas?: CanvasBridge;
}

type View = { kind: 'list' } | { kind: 'entity'; id: string } | { kind: 'new'; name: string } | { kind: 'exchange' };

const storedView: Parse<View> = (raw) => {
  if (typeof raw !== 'object' || raw === null) return undefined;
  const { kind, id } = raw as { kind?: unknown; id?: unknown };
  if (kind === 'list') return { kind };
  return kind === 'entity' && typeof id === 'string' ? { kind, id } : undefined;
};

export function EntityRegistryPanel({ me, chains, defaultChain, initialEntity, onFocusAddress, canvas }: Props) {
  const [view, setView] = useState<View>(() => (initialEntity ? { kind: 'entity', id: initialEntity } : readStored<View>('registry.view', { kind: 'list' }, storedView)));
  useEffect(() => {
    if (view.kind === 'list' || view.kind === 'entity') writeStored('registry.view', view);
  }, [view]);
  const [trail, setTrail] = useState<View[]>([]);
  const [categories, setCategories] = useState<Category[]>([]);
  const [fields, setFields] = useState<Field[]>([]);

  useEffect(() => {
    registryApi.categories().then(setCategories).catch(() => undefined);
    registryApi.fields().then(setFields).catch(() => undefined);
  }, []);

  const go = (next: View) => {
    setTrail((current) => [...current, view]);
    setView(next);
  };
  const back = () => {
    setView(trail[trail.length - 1] ?? { kind: 'list' });
    setTrail((current) => current.slice(0, -1));
  };

  const chainName = (id: number) => chains.find((chain) => chain.chain_id === id)?.name ?? `Chain ${id}`;

  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-3 [&_*]:leading-[1.25]">
      {view.kind !== 'list' && (
        <Button variant="ghost" className="mb-2 h-7 px-2 text-xs" onClick={back}>← Back</Button>
      )}
      {view.kind === 'list' && (
        <EntityList categories={categories} onOpen={(id) => go({ kind: 'entity', id })} onCreate={(name) => go({ kind: 'new', name })} onExchange={() => go({ kind: 'exchange' })} />
      )}
      {view.kind === 'exchange' && (
        <ExchangeAddressesForm
          me={me}
          chains={chains}
          initialChain={startChain(chains, defaultChain)}
          chainName={chainName}
          onOpen={(id) => go({ kind: 'entity', id })}
        />
      )}
      {view.kind === 'new' && (
        <EntityForm
          me={me}
          chains={chains}
          defaultChain={defaultChain}
          categories={categories}
          initialName={view.name}
          onSaved={(entity) => setView({ kind: 'entity', id: entity.id })}
        />
      )}
      {view.kind === 'entity' && (
        <EntityCard
          key={view.id}
          me={me}
          id={view.id}
          categories={categories}
          fields={fields}
          chains={chains}
          defaultChain={defaultChain}
          chainName={chainName}
          onOpen={(id) => go({ kind: 'entity', id })}
          onFocusAddress={onFocusAddress}
          canvas={canvas}
        />
      )}
    </div>
  );
}

function EntityList({ categories, onOpen, onCreate, onExchange }: {
  categories: Category[];
  onOpen: (id: string) => void;
  onCreate: (name: string) => void;
  onExchange: () => void;
}) {
  const [search, setSearch] = useState('');
  const [category, setCategory] = useStored('registry.category', '', text);
  const [kind, setKind] = useStored('registry.kind', '', text);
  const [items, setItems] = useState<Entity[] | null>(null);
  const [cursor, setCursor] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const needle = useDebounced(search.trim());

  useEffect(() => {
    let live = true;
    setItems(null);
    registryApi.entities({ search: needle, category, kind, limit: 50 })
      .then((page) => {
        if (!live) return;
        setItems(page.items);
        setCursor(page.next_cursor);
      })
      .catch((cause) => { if (live) { setError(errorText(cause)); setItems([]); } });
    return () => { live = false; };
  }, [needle, category, kind]);

  const more = async () => {
    try {
      const page = await registryApi.entities({ search: needle, category, kind, limit: 50, cursor });
      setItems((current) => [...(current ?? []), ...page.items]);
      setCursor(page.next_cursor);
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex h-8 min-w-[200px] flex-1 items-center gap-2 rounded-ui-sm border border-hairline bg-plane px-2.5 text-text-muted focus-within:border-accent">
          <IconSearch size={14} />
          <input
            className="h-full min-w-0 flex-1 bg-transparent text-[13px] text-text-primary outline-none placeholder:text-text-muted"
            placeholder="Name or alias"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
        </label>
        <Select aria-label="Category" value={category} onChange={(event) => setCategory(event.target.value)}>
          <option value="">Any category</option>
          {flattenCategories(categories).map((item) => (
            <option key={item.id} value={item.slug}>{'  '.repeat(item.depth)}{item.name}</option>
          ))}
        </Select>
        <Select aria-label="Kind" value={kind} onChange={(event) => setKind(event.target.value)}>
          <option value="">Any kind</option>
          {ENTITY_KINDS.map((item) => <option key={item} value={item}>{KIND_TITLE[item]}</option>)}
        </Select>
        <Button variant="primary" className="h-8" onClick={() => onCreate(search.trim())}>New entity</Button>
        <Button className="h-8" onClick={onExchange}>Exchange addresses</Button>
      </div>
      <FormError message={error} />
      {items === null && <p className="m-0 text-[13px] text-text-muted">Loading…</p>}
      {items !== null && items.length === 0 && (
        <p className="m-0 py-6 text-center text-[13px] text-text-muted">Nothing found.</p>
      )}
      <div className="grid grid-cols-[minmax(0,1fr)] gap-px">
        {items?.map((entity) => (
          <button
            key={entity.id}
            type="button"
            className={cx('flex cursor-pointer items-center gap-3 rounded-ui-sm px-2.5 py-2 text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]', focusRing)}
            onClick={() => onOpen(entity.id)}
          >
            <div className="min-w-0 flex-1">
              <div className="truncate text-[13px] font-medium">{entity.name}</div>
              <div className="truncate text-[11px] text-text-muted">
                {KIND_TITLE[entity.kind]}
                {entity.parent && ` · part of ${entity.parent.name}`}
                {entity.categories.length > 0 && ` · ${entity.categories.map((item) => item.name).join(', ')}`}
                {entity.aliases.length > 0 && ` · aka ${entity.aliases.slice(0, 3).join(', ')}`}
              </div>
            </div>
            <span className="text-[10px] uppercase tracking-[0.06em] text-text-muted">{entity.scope.kind}</span>
            <RiskBadge risk={entity.risk} />
          </button>
        ))}
      </div>
      {cursor && <Button className="h-8" onClick={() => void more()}>Load more</Button>}
    </div>
  );
}

interface Draft {
  scope: string;
  kind: EntityKind;
  name: string;
  aliases: string;
  parent: { id: string; name: string } | null;
  categories: string[];
  jurisdiction: string;
  website: string;
  description: string;
  risk_override: Risk | '';
  shared: string[];
}

function draftOf(entity: Entity | null, name = ''): Draft {
  return {
    scope: entity ? scopeValue(entity.scope) : 'user',
    shared: entity?.shared_with.map((team) => team.id) ?? [],
    kind: entity?.kind ?? 'organization',
    name: entity?.name ?? name,
    aliases: entity?.aliases.join(', ') ?? '',
    parent: entity?.parent ? { id: entity.parent.id, name: entity.parent.name } : null,
    categories: entity?.categories.map((category) => category.slug) ?? [],
    jurisdiction: entity?.jurisdiction ?? '',
    website: entity?.website ?? '',
    description: entity?.description ?? '',
    risk_override: entity?.risk_override ?? '',
  };
}

export interface AddressDraft {
  chain: string;
  text: string;
  role: AddressRole;
}

export function startChain(chains: ChainInfo[], preferred: number | null): string {
  const chosen = chains.find((chain) => chain.chain_id === preferred) ?? chains[0];
  return String(chosen?.chain_id ?? preferred ?? 1);
}

export function parseAddressList(text: string): string[] {
  return [...new Set(text.split(/[\s,;]+/).map((item) => item.trim()).filter(Boolean))];
}

export function batchSummary(batch: AddressBatch): string | null {
  const parts = [
    batch.attributed.length > 0 ? `${batch.attributed.length} added` : null,
    batch.already.length > 0 ? `${batch.already.length} already there` : null,
    batch.failed.length > 0 ? `${batch.failed.length} failed` : null,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join(' · ') : null;
}

export function AddressListInput({ chains, value, onChange, id }: {
  chains: ChainInfo[];
  value: AddressDraft;
  onChange: (value: AddressDraft) => void;
  id?: string;
}) {
  const count = parseAddressList(value.text).length;
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-1.5">
      <textarea
        id={id}
        className={cx('min-h-16 rounded-ui-sm border border-hairline bg-plane px-2.5 py-1.5 font-mono-ui text-[11px] hover:border-hairline-strong focus:border-accent focus:outline-none', focusRing)}
        placeholder="One address per line, or separated by commas"
        value={value.text}
        onChange={(event) => onChange({ ...value, text: event.target.value })}
      />
      <div className="flex flex-wrap items-center gap-1.5">
        <Select className="h-7 text-xs" aria-label="Chain" value={value.chain} onChange={(event) => onChange({ ...value, chain: event.target.value })}>
          {chains.map((chain) => <option key={chain.chain_id} value={String(chain.chain_id)}>{chain.name}</option>)}
        </Select>
        <Select className="h-7 text-xs" aria-label="Role" value={value.role} onChange={(event) => onChange({ ...value, role: event.target.value as AddressRole })}>
          {ROLES.map((role) => <option key={role} value={role}>{role === 'unknown' ? 'Any role' : humanize(role)}</option>)}
        </Select>
        {count > 0 && <span className="text-[11px] text-text-muted tabular-nums">{count} address{count === 1 ? '' : 'es'}</span>}
      </div>
    </div>
  );
}

export function addressRequests(draft: AddressDraft) {
  return parseAddressList(draft.text).map((address) => ({
    chain: Number(draft.chain),
    address,
    role: draft.role,
  }));
}

function BatchFailures({ batch }: { batch: AddressBatch | null }) {
  if (!batch) return null;
  const summary = batchSummary(batch);
  return (
    <div className="grid gap-0.5 text-[11px]">
      {summary && <span className="text-text-secondary">{summary}</span>}
      {batch.failed.map((item) => (
        <span key={`${item.chain_id}:${item.address}`} className="text-critical [overflow-wrap:anywhere]">
          {addressName(item.address, 8, 6)}: {item.error}
        </span>
      ))}
    </div>
  );
}

function AddAddresses({ chains, defaultChain, entityId, onChanged }: {
  chains: ChainInfo[];
  defaultChain: number | null;
  entityId: string;
  onChanged: () => void;
}) {
  const [draft, setDraft] = useState<AddressDraft>(() => ({ chain: startChain(chains, defaultChain), text: '', role: 'unknown' }));
  const [provenance, setProvenance] = useState<ProvenanceRequest>({ method: 'manual', confidence: 1, evidence: '' });
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [batch, setBatch] = useState<AddressBatch | null>(null);
  const [error, setError] = useState<string | null>(null);

  if (!open) {
    return (
      <Button variant="ghost" className="h-7 justify-self-start px-2 text-xs" onClick={() => setOpen(true)}>Add addresses</Button>
    );
  }

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const result = await registryApi.addEntityAddresses(entityId, { addresses: addressRequests(draft), provenance });
      setBatch(result);
      if (result.failed.length === 0) setDraft((current) => ({ ...current, text: '' }));
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline p-2">
      <AddressListInput chains={chains} value={draft} onChange={setDraft} />
      <ProvenanceFields value={provenance} onChange={setProvenance} />
      <div className="flex gap-1.5">
        <Button variant="primary" className="h-7 text-xs" disabled={busy || parseAddressList(draft.text).length === 0} onClick={() => void submit()}>Attribute</Button>
        <Button variant="ghost" className="h-7 text-xs" onClick={() => { setOpen(false); setBatch(null); }}>Close</Button>
      </div>
      <BatchFailures batch={batch} />
      <FormError message={error} />
    </div>
  );
}

function EntityForm({ me, chains, defaultChain, categories, entity, initialName, onSaved, onCancel }: {
  me: Me;
  chains: ChainInfo[];
  defaultChain: number | null;
  categories: Category[];
  entity?: Entity;
  initialName?: string;
  onSaved: (entity: Entity) => void;
  onCancel?: () => void;
}) {
  const [draft, setDraft] = useState<Draft>(() => draftOf(entity ?? null, initialName));
  const [addresses, setAddresses] = useState<AddressDraft>(() => ({ chain: startChain(chains, defaultChain), text: '', role: 'unknown' }));
  const [batch, setBatch] = useState<AddressBatch | null>(null);
  const [created, setCreated] = useState<Entity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const flat = useMemo(() => flattenCategories(categories), [categories]);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((current) => ({ ...current, [key]: value }));

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const body: EntityPatch = {
      kind: draft.kind,
      name: draft.name,
      aliases: draft.aliases.split(',').map((alias) => alias.trim()).filter(Boolean),
      parent_id: draft.parent?.id ?? null,
      categories: draft.categories,
      jurisdiction: draft.jurisdiction.trim() || null,
      website: draft.website.trim() || null,
      description: draft.description,
      risk_override: draft.risk_override || null,
      share_with: draft.shared,
    };
    try {
      if (entity) {
        onSaved(await registryApi.updateEntity(entity.id, body));
        return;
      }
      const created = await registryApi.createEntity({
        ...body,
        scope: scopeRequest(draft.scope),
        kind: draft.kind,
        name: draft.name,
        addresses: addressRequests(addresses),
        provenance: { method: 'manual', confidence: 1, evidence: '' },
      });
      if (created.addresses.failed.length > 0) {
        setBatch(created.addresses);
        setCreated(created);
        setError('The entity is created, but some addresses were not added. Open it to retry them.');
        return;
      }
      onSaved(created);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const toggle = (slug: string) => set('categories', draft.categories.includes(slug)
    ? draft.categories.filter((item) => item !== slug)
    : [...draft.categories, slug]);

  return (
    <form className="grid grid-cols-[minmax(0,1fr)] gap-3" onSubmit={(event) => void submit(event)}>
      <div className="grid grid-cols-[1fr_auto] gap-2">
        <FormField>
          <FieldLabel htmlFor="entity-name">Name</FieldLabel>
          <Input id="entity-name" className="h-8 text-[13px]" maxLength={120} required value={draft.name} onChange={(event) => set('name', event.target.value)} />
        </FormField>
        <FormField>
          <FieldLabel>Kind</FieldLabel>
          <Select value={draft.kind} onChange={(event) => set('kind', event.target.value as EntityKind)}>
            {ENTITY_KINDS.map((kind) => <option key={kind} value={kind}>{KIND_TITLE[kind]}</option>)}
          </Select>
        </FormField>
      </div>
      {!entity && (
        <FormField>
          <FieldLabel>Who sees it</FieldLabel>
          <ScopePicker me={me} value={draft.scope} onChange={(value) => set('scope', value)} />
        </FormField>
      )}
      <ShareTeams scope={draft.scope} value={draft.shared} onChange={(teams) => set('shared', teams)} />
      {!entity && (
        <FormField>
          <FieldLabel htmlFor="entity-addresses">Addresses, optional</FieldLabel>
          <AddressListInput id="entity-addresses" chains={chains} value={addresses} onChange={setAddresses} />
        </FormField>
      )}
      <FormField>
        <FieldLabel htmlFor="entity-aliases">Aliases, comma separated</FieldLabel>
        <Input id="entity-aliases" className="h-8 text-xs" value={draft.aliases} onChange={(event) => set('aliases', event.target.value)} />
      </FormField>
      <FormField>
        <FieldLabel>Part of</FieldLabel>
        {draft.parent ? (
          <div className="flex items-center gap-2 text-xs">
            <span className="flex-1">{draft.parent.name}</span>
            <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => set('parent', null)}>Remove</Button>
          </div>
        ) : (
          <EntityPicker placeholder="Parent entity, optional" exclude={entity?.id} onPick={(picked) => set('parent', { id: picked.id, name: picked.name })} />
        )}
      </FormField>
      <FormField>
        <FieldLabel>Categories</FieldLabel>
        <div className="flex flex-wrap gap-1">
          {flat.map((category) => (
            <button
              key={category.id}
              type="button"
              aria-pressed={draft.categories.includes(category.slug)}
              className={cx(
                'cursor-pointer rounded-full border border-hairline px-2 py-0.5 text-[11px] text-text-secondary aria-pressed:border-accent aria-pressed:text-accent',
                focusRing,
              )}
              onClick={() => toggle(category.slug)}
            >
              {category.name}
            </button>
          ))}
        </div>
      </FormField>
      <div className="grid grid-cols-3 gap-2">
        <FormField>
          <FieldLabel htmlFor="entity-jurisdiction">Jurisdiction</FieldLabel>
          <Input id="entity-jurisdiction" className="h-8 text-xs uppercase" placeholder="RU, US…" maxLength={2} value={draft.jurisdiction} onChange={(event) => set('jurisdiction', event.target.value)} />
        </FormField>
        <FormField className="col-span-2">
          <FieldLabel htmlFor="entity-website">Website</FieldLabel>
          <Input id="entity-website" className="h-8 text-xs" placeholder="https://" value={draft.website} onChange={(event) => set('website', event.target.value)} />
        </FormField>
      </div>
      <FormField>
        <FieldLabel htmlFor="entity-description">Description</FieldLabel>
        <textarea
          id="entity-description"
          className={cx('min-h-16 rounded-ui-sm border border-hairline bg-plane px-2.5 py-1.5 text-xs hover:border-hairline-strong focus:border-accent focus:outline-none', focusRing)}
          maxLength={4000}
          value={draft.description}
          onChange={(event) => set('description', event.target.value)}
        />
      </FormField>
      <FormField>
        <FieldLabel>Risk</FieldLabel>
        <Select value={draft.risk_override} onChange={(event) => set('risk_override', event.target.value as Risk | '')}>
          <option value="">From categories</option>
          {RISKS.map((risk) => <option key={risk} value={risk}>{humanize(risk)}</option>)}
        </Select>
      </FormField>
      <FormError message={error} />
      <BatchFailures batch={batch} />
      <div className="flex gap-2">
        {created
          ? <Button variant="primary" onClick={() => onSaved(created)}>Open the entity</Button>
          : <Button type="submit" variant="primary" disabled={busy || !draft.name.trim()}>{entity ? 'Save' : 'Create'}</Button>}
        {onCancel && <Button onClick={onCancel}>Cancel</Button>}
      </div>
    </form>
  );
}

function EntityCard({ me, id, categories, fields, chains, defaultChain, chainName, onOpen, onFocusAddress, canvas }: {
  me: Me;
  id: string;
  categories: Category[];
  fields: Field[];
  chains: ChainInfo[];
  defaultChain: number | null;
  chainName: (id: number) => string;
  onOpen: (id: string) => void;
  onFocusAddress: (chainId: number, address: string) => void;
  canvas?: CanvasBridge;
}) {
  const [detail, setDetail] = useState<EntityDetail | null>(null);
  const [attributions, setAttributions] = useState<Attribution[]>([]);
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => {
    const [next, owned] = await Promise.all([
      registryApi.entity(id),
      registryApi.entityAttributions(id),
    ]);
    setDetail(next);
    setAttributions(owned.items);
  }, [id]);

  useEffect(() => {
    reload().catch((cause) => setError(errorText(cause)));
  }, [reload]);

  if (!detail) return error ? <FormError message={error} /> : <p className="m-0 text-[13px] text-text-muted">Loading…</p>;

  const { entity } = detail;

  if (editing) {
    return (
      <EntityForm
        me={me}
        chains={chains}
        defaultChain={defaultChain}
        categories={categories}
        entity={entity}
        onSaved={() => { setEditing(false); void reload(); }}
        onCancel={() => setEditing(false)}
      />
    );
  }

  return (
    <div className="-mx-3 -mt-1 grid grid-cols-[minmax(0,1fr)] divide-y divide-hairline [&>p]:px-3 [&>section]:px-3 [&>section]:py-2.5 [&>section:first-child]:pt-1 [&>section:last-of-type]:pb-0">
      <section className="grid grid-cols-[minmax(0,1fr)] gap-1">
        <div className="flex items-center gap-2">
          <h3 className="m-0 min-w-0 flex-1 truncate text-lg font-semibold">{entity.name}</h3>
          <RiskBadge risk={entity.risk} />
          {detail.access === 'write' && <Button variant="ghost" className="h-6 px-2 text-[11px] text-text-muted hover:text-text-primary" onClick={() => setEditing(true)}>Edit</Button>}
        </div>
        <dl className="m-0 mt-1 grid grid-cols-[96px_minmax(0,1fr)] items-baseline gap-x-2 gap-y-1.5 text-xs [&_dd]:m-0 [&_dd]:min-w-0 [&_dd]:[overflow-wrap:anywhere] [&_dt]:text-text-muted [&_dt]:[overflow-wrap:anywhere]">
          <dt>Kind</dt>
          <dd>{KIND_TITLE[entity.kind]}</dd>
          <dt>Visible to</dt>
          <dd className="flex flex-wrap items-center gap-1.5"><ScopeTag scope={entity.scope} me={me} /><SharedTags teams={entity.shared_with} /></dd>
          {entity.parent && (
            <>
              <dt>Part of</dt>
              <dd>
                <button type="button" className={cx('cursor-pointer text-left text-text-primary hover:text-accent', focusRing)} onClick={() => onOpen(entity.parent!.id)}>
                  {entity.parent.name}
                </button>
              </dd>
            </>
          )}
          {entity.aliases.length > 0 && (<><dt>Aliases</dt><dd>{entity.aliases.join(', ')}</dd></>)}
          {entity.jurisdiction && (<><dt>Jurisdiction</dt><dd>{entity.jurisdiction}</dd></>)}
          {entity.website && (
            <>
              <dt>Website</dt>
              <dd><a className="text-accent hover:underline" href={entity.website} target="_blank" rel="noreferrer noopener">{entity.website}</a></dd>
            </>
          )}
          {(entity.risk_override ?? entity.risk) && (
            <>
              <dt>Risk</dt>
              <dd>
                {humanize((entity.risk_override ?? entity.risk)!)}{' '}
                <span className="text-text-muted">({entity.risk_override ? 'set by hand' : 'from categories'})</span>
              </dd>
            </>
          )}
          {entity.categories.length > 0 && (
            <>
              <dt>Categories</dt>
              <dd className="flex flex-wrap gap-1">
                {entity.categories.map((category) => (
                  <span key={category.id} className="rounded-full border border-hairline px-2 py-px text-[11px] text-text-secondary">{category.name}</span>
                ))}
              </dd>
            </>
          )}
          {entity.description && (<><dt>Description</dt><dd className="whitespace-pre-wrap text-text-secondary">{entity.description}</dd></>)}
          {detail.children.length > 0 && (
            <>
              <dt>Includes</dt>
              <dd className="flex flex-wrap gap-x-2">
                {detail.children.map((child) => (
                  <button key={child.id} type="button" className={cx('cursor-pointer text-text-secondary hover:text-accent', focusRing)} onClick={() => onOpen(child.id)}>
                    {child.name}
                  </button>
                ))}
              </dd>
            </>
          )}
        </dl>
        {canvas && (
          <Checkbox
            checked={canvas.plainEntities.has(entity.id)}
            title="Its addresses keep their usual colour and get no outline, whatever the view settings say"
            onChange={() => canvas.onTogglePlain(entity.id)}
          >
            Do not colour or outline on the canvas
          </Checkbox>
        )}
      </section>

      <IdentitySection me={me} entity={entity} facts={detail.facts} fields={fields} canvas={canvas} onChanged={() => void reload()} />
      <RelationsSection me={me} detail={detail} canvas={canvas} onOpen={onOpen} onChanged={() => void reload()} />

      <section className="@container grid grid-cols-[minmax(0,1fr)] gap-1">
        <h4 className="m-0 text-[11px] uppercase tracking-[0.07em] text-text-muted">Addresses{attributions.length > 0 && <span className="ml-1.5 tabular-nums">{attributions.length}</span>}</h4>
        {attributions.length === 0 && (
          <p className="m-0 text-xs text-text-muted">No addresses yet. Add them here or attribute one from the graph.</p>
        )}
        {detail.access === 'write' && <AddAddresses chains={chains} defaultChain={defaultChain} entityId={entity.id} onChanged={() => void reload()} />}
        <div className="grid grid-cols-1 gap-x-5 @[26rem]:grid-cols-[repeat(auto-fill,minmax(24rem,1fr))]">
          {attributions.filter((item) => item.target.type === 'address').map((item) => (
            <div key={item.id} className="grid grid-cols-[auto_minmax(0,1fr)] items-baseline gap-x-3 border-t border-hairline py-0.5 text-xs @[26rem]:grid-cols-[auto_minmax(0,1fr)_auto]">
              <button
                type="button"
                className={cx('cursor-pointer justify-self-start font-mono-ui text-[11px] hover:text-accent', focusRing)}
                title={item.target.address ?? ''}
                onClick={() => onFocusAddress(item.chain_id, item.target.address ?? '')}
              >
                {addressName(item.target.address ?? '', 8, 6)}
              </button>
              <span className="min-w-0 truncate text-text-muted">{item.role !== 'unknown' ? humanize(item.role) : ''}</span>
              <span className="col-span-2 text-[10px] text-text-muted @[26rem]:col-span-1 @[26rem]:whitespace-nowrap @[26rem]:text-xs">
                {humanize(item.provenance.method)} · {percent(item.provenance.confidence)} · {chainName(item.chain_id)}
              </span>
            </div>
          ))}
        </div>
      </section>
      <FormError message={error} />
    </div>
  );
}

function FieldMenu({ fields, onPick }: { fields: Field[]; onPick: (key: string) => void }) {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ left: number; top?: number; bottom?: number } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const toggle = () => {
    if (open) {
      setOpen(false);
      return;
    }
    const box = button.current?.getBoundingClientRect();
    if (!box) return;
    const width = 176;
    const left = Math.max(8, Math.min(box.right - width, window.innerWidth - width - 8));
    const below = window.innerHeight - box.bottom;
    setPos(below < 240 && box.top > below ? { left, bottom: window.innerHeight - box.top + 4 } : { left, top: box.bottom + 4 });
    setOpen(true);
  };

  useEffect(() => {
    if (!open) return;
    const close = (event: Event) => {
      const node = event.target as Node;
      if (list.current?.contains(node) || button.current?.contains(node)) return;
      setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false);
    };
    const dismiss = () => setOpen(false);
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', escape);
    window.addEventListener('resize', dismiss);
    window.addEventListener('scroll', dismiss, true);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', escape);
      window.removeEventListener('resize', dismiss);
      window.removeEventListener('scroll', dismiss, true);
    };
  }, [open]);

  return (
    <>
      <button
        ref={button}
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        className={cx('inline-flex h-5 cursor-pointer items-center gap-1 rounded-ui-sm border border-transparent bg-transparent px-1.5 text-[11px] text-text-muted hover:border-hairline hover:text-text-primary aria-expanded:border-hairline aria-expanded:text-text-primary', focusRing)}
        onClick={toggle}
      >
        <span aria-hidden="true">+</span> Add field
        <IconChevron size={9} />
      </button>
      {open && pos && (
        <div
          ref={list}
          role="listbox"
          className="fixed z-50 max-h-60 w-44 overflow-y-auto rounded-ui-sm border border-hairline-strong bg-surface-1 p-0.5 shadow-pop"
          style={pos}
        >
          {fields.map((field) => (
            <button
              key={field.id}
              type="button"
              role="option"
              aria-selected={false}
              className={cx('flex w-full cursor-pointer items-center justify-between gap-2 rounded-[3px] border-0 bg-transparent px-2 py-1 text-left text-xs text-text-secondary hover:bg-[color-mix(in_srgb,var(--text-primary)_8%,transparent)] hover:text-text-primary', focusRing)}
              onClick={() => { setOpen(false); onPick(field.key); }}
            >
              <span className="min-w-0 flex-1 truncate">{field.label}</span>
              {field.sensitive && <IconLock size={9} />}
            </button>
          ))}
        </div>
      )}
    </>
  );
}

function IdentitySection({ me, entity, facts, fields, canvas, onChanged }: {
  me: Me;
  canvas?: CanvasBridge;
  entity: Entity;
  facts: Fact[];
  fields: Field[];
  onChanged: () => void;
}) {
  const [adding, setAdding] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const applicable = fields.filter((field) => field.applies_to.length === 0 || field.applies_to.includes(entity.kind));
  const byField = (key: string) => facts.filter((fact) => fact.field === key);
  const orphan = facts.filter((fact) => !applicable.some((field) => field.key === fact.field));

  const retire = async (fact: Fact) => {
    try {
      await registryApi.retireFact(entity.id, fact.id);
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const filled = applicable.filter((field) => byField(field.key).length > 0);
  const empty = applicable.filter((field) => byField(field.key).length === 0);
  const addable = applicable.filter((field) => field.multiple || byField(field.key).length === 0);

  return (
    <section className="@container grid grid-cols-[minmax(0,1fr)] gap-1 !py-1.5">
      <div className="flex flex-wrap items-center gap-x-2">
        <h4 className="m-0 flex-1 text-[11px] uppercase tracking-[0.07em] text-text-muted">Identity</h4>
        {addable.length > 0 && (
          <FieldMenu fields={addable} onPick={(key) => setAdding(key)} />
        )}
      </div>
      {filled.length === 0 && orphan.length === 0 && <p className="m-0 text-xs text-text-muted">Nothing known yet.</p>}
      <div className="grid gap-x-4 gap-y-0.5 @[28rem]:grid-cols-2 @[54rem]:grid-cols-3">
      {[...filled.map((field) => ({ key: field.key, label: field.label, field })), ...orphan.map((fact) => ({ key: fact.field, label: humanize(fact.field), field: undefined }))]
        .filter((row, index, rows) => rows.findIndex((other) => other.key === row.key) === index)
        .map((row) => (
          <div key={row.key} className="group/row grid grid-cols-1 gap-0 border-t border-hairline pt-0.5 text-xs @[17rem]:grid-cols-[84px_minmax(0,1fr)] @[17rem]:gap-x-2">
            <div className="flex items-start justify-between gap-1">
              <span className="text-[11px] leading-4 text-text-muted [overflow-wrap:anywhere]">{row.label}{!row.field && <span className="ml-1 text-[10px] text-series-token" title="No live field describes this key. Registry settings → Identity fields lists it under unknown fields.">unknown</span>}{row.field?.sensitive && <span className="ml-1 inline-flex align-middle text-text-muted" title="Private: only people with write access can see these values" aria-label="Private"><IconLock size={9} /></span>}</span>
              {row.field && row.field.multiple && adding !== row.key && (
                <Button variant="ghost" icon className="size-4 shrink-0 text-[13px] leading-none text-text-muted opacity-0 focus-visible:opacity-100 group-hover/row:opacity-100" aria-label={`Add ${row.label}`} title={`Add another ${row.label}`} onClick={() => setAdding(row.key)}>+</Button>
              )}
            </div>
            <div className="grid grid-cols-[minmax(0,1fr)] divide-y divide-hairline [&>*]:py-0.5 [&>*:first-child]:pt-0 [&>*:last-child]:pb-0">
              {byField(row.key).map((fact) => <FactRow key={fact.id} me={me} fact={fact} canvas={canvas} onRetire={() => void retire(fact)} />)}
              {row.field && adding === row.key && (
                <FactForm me={me} entity={entity} field={row.field} onDone={() => { setAdding(null); onChanged(); }} onCancel={() => setAdding(null)} />
              )}
            </div>
          </div>
        ))}
      </div>
      {adding && empty.some((field) => field.key === adding) && (
        <FactForm
          me={me}
          entity={entity}
          field={empty.find((field) => field.key === adding)!}
          onDone={() => { setAdding(null); onChanged(); }}
          onCancel={() => setAdding(null)}
        />
      )}
      <FormError message={error} />
    </section>
  );
}

function FactRow({ me, fact, canvas, onRetire }: { me: Me; fact: Fact; canvas?: CanvasBridge; onRetire: () => void }) {
  const ids = canvas && fact.value && !fact.redacted ? canvas.valueAddresses(fact.field, fact.value) : [];
  const active = !!canvas && ids.length > 0 && canvas.isHighlighted(ids);
  const isLink = fact.value !== null && /^https?:\/\//i.test(fact.value);
  return (
    <div className="group grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-1.5">
      <span className="min-w-0 leading-4 text-text-primary [overflow-wrap:anywhere]">
        {fact.redacted ? <span className="italic text-text-muted">hidden, needs write access</span>
          : isLink ? <a className="text-accent hover:underline" href={fact.value!} target="_blank" rel="noreferrer noopener">{fact.value}</a>
            : fact.value}
      </span>
      <span className="flex items-center gap-0.5">
        {canvas && (
          <Button
            variant="ghost"
            icon
            className="size-4"
            aria-pressed={active}
            disabled={ids.length === 0}
            aria-label={`Select every address with the same ${humanize(fact.field)}`}
            title={ids.length === 0 ? 'No address with this value on the canvas' : active ? 'Clear the selection of addresses with this value' : `Select every address with this value (${ids.length})`}
            onClick={() => (active ? canvas.onUnhighlight(ids) : canvas.onHighlight(ids))}
          >
            <IconSameValue size={11} />
          </Button>
        )}
        <ScopeTag scope={fact.scope} me={me} />
        <Button variant="ghost" icon className="size-4 text-[12px] leading-none text-critical opacity-0 group-hover:opacity-100 focus-visible:opacity-100" aria-label="Remove" onClick={onRetire}>×</Button>
      </span>
      <span className="col-span-2 text-[10px] leading-4 text-text-muted [overflow-wrap:anywhere]" title={fact.provenance.evidence || undefined}>
        {humanize(fact.provenance.method)} · {percent(fact.provenance.confidence)} · {fact.provenance.source_name}
      </span>
    </div>
  );
}

function FactForm({ me, entity, field, onDone, onCancel }: {
  me: Me;
  entity: Entity;
  field: Field;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [value, setValue] = useState('');
  const [scope, setScope] = useState('user');
  const [provenance, setProvenance] = useState<ProvenanceRequest>(DEFAULT_PROVENANCE);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await registryApi.addFact(entity.id, { scope: scopeRequest(scope), field: field.key, value, ...provenance });
      onDone();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const inputType = { date: 'date', url: 'url', email: 'email', phone: 'tel' }[field.kind as string] ?? 'text';

  return (
    <form className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)] p-1.5" onSubmit={(event) => void submit(event)}>
      <div className="flex gap-1.5">
        {field.kind === 'enum' ? (
          <Select className="h-7 min-w-0 flex-1 text-xs" value={value} onChange={(event) => setValue(event.target.value)}>
            <option value="">{field.label}…</option>
            {field.options.map((option) => <option key={option} value={option}>{humanize(option)}</option>)}
          </Select>
        ) : (
          <Input
            className="h-7 min-w-0 flex-1 text-xs"
            type={inputType}
            placeholder={field.kind === 'handle' ? '@handle' : field.kind === 'country' ? 'ISO code, e.g. RU' : field.label}
            maxLength={500}
            autoFocus
            value={value}
            onChange={(event) => setValue(event.target.value)}
          />
        )}
        <ScopePicker me={me} value={scope} onChange={setScope} />
      </div>
      <ProvenanceFields value={provenance} onChange={setProvenance} />
      {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      <div className="flex gap-1.5">
        <Button type="submit" variant="primary" className="h-6 px-2 text-[11px]" disabled={busy || !value.trim()}>Add</Button>
        <Button variant="ghost" className="h-6 px-2 text-[11px]" onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  );
}

const MAX_SELECTION_ENTITIES = 10;
const MAX_SELECTION_PAIRS = (MAX_SELECTION_ENTITIES * (MAX_SELECTION_ENTITIES - 1)) / 2;

export function RelationEditor({ me, relation, onDone, onCancel }: {
  me: Me;
  relation: Relation;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [kind, setKind] = useState<RelationKind>(relation.kind);
  const [swapped, setSwapped] = useState(false);
  const [scope, setScope] = useState(scopeValue(relation.scope));
  const [provenance, setProvenance] = useState<ProvenanceRequest>({
    ...DEFAULT_PROVENANCE,
    method: relation.provenance.method,
    confidence: relation.provenance.confidence,
    evidence: relation.provenance.evidence,
  });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const from = swapped ? relation.to : relation.from;
  const to = swapped ? relation.from : relation.to;
  const changed = kind !== relation.kind
    || swapped
    || scope !== scopeValue(relation.scope)
    || provenance.method !== relation.provenance.method
    || provenance.confidence !== relation.provenance.confidence
    || provenance.evidence !== relation.provenance.evidence;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await registryApi.addRelation(from.id, { scope: scopeRequest(scope), to_entity_id: to.id, kind, ...provenance });
    } catch (cause) {
      setError(errorText(cause));
      setBusy(false);
      return;
    }
    try {
      await registryApi.retireRelation(relation.from.id, relation.id);
    } catch (cause) {
      setError(`Saved, but the old relation was not retired: ${errorText(cause)}`);
      setBusy(false);
      onDone();
      return;
    }
    setBusy(false);
    onDone();
  };

  return (
    <form className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)] p-1.5 text-xs" onSubmit={(event) => void submit(event)}>
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="min-w-0 truncate font-medium">{from.name}</span>
        <Select className="h-7 text-xs" aria-label="Relation" value={kind} onChange={(event) => setKind(event.target.value as RelationKind)}>
          {RELATION_KINDS.map((item) => <option key={item} value={item}>{RELATION_TITLE[item]}</option>)}
        </Select>
        <span className="min-w-0 truncate font-medium">{to.name}</span>
        <Button variant="ghost" className="h-6 px-1.5 text-[11px]" title="Swap the direction" onClick={() => setSwapped((value) => !value)}>⇄ Swap</Button>
        <span className="flex-1" />
        <ScopePicker me={me} value={scope} onChange={setScope} />
      </div>
      <ProvenanceFields value={provenance} onChange={setProvenance} />
      {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      <div className="flex gap-1.5">
        <Button type="submit" variant="primary" className="h-6 px-2 text-[11px]" disabled={busy || !changed}>Save</Button>
        <Button variant="ghost" className="h-6 px-2 text-[11px]" onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  );
}

function RelationsSection({ me, detail, canvas, onOpen, onChanged }: {
  me: Me;
  canvas?: CanvasBridge;
  detail: EntityDetail;
  onOpen: (id: string) => void;
  onChanged: () => void;
}) {
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<RelationKind>('associated_with');
  const [target, setTarget] = useState<Entity | null>(null);
  const [scope, setScope] = useState('user');
  const [provenance, setProvenance] = useState<ProvenanceRequest>(DEFAULT_PROVENANCE);
  const [error, setError] = useState<string | null>(null);
  const [fromSelection, setFromSelection] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [basis, setBasis] = useState<string[]>([]);
  const { entity } = detail;
  const selected = canvas?.selectedEntities ?? [];
  const pairs = useMemo(() => {
    const out: Array<[string, string]> = [];
    for (let i = 0; i < selected.length; i += 1) {
      for (let j = i + 1; j < selected.length; j += 1) out.push([selected[i].id, selected[j].id]);
    }
    return out;
  }, [selected]);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (fromSelection) {
      if (pairs.length === 0) return;
      if (pairs.length > MAX_SELECTION_PAIRS) {
        setError(`Too many pairs (${pairs.length}). Select at most ${MAX_SELECTION_ENTITIES} entities.`);
        return;
      }
      let failed = 0;
      for (const [from, to] of pairs) {
        try {
          await registryApi.addRelation(from, { scope: scopeRequest(scope), to_entity_id: to, kind, ...provenance });
        } catch {
          failed += 1;
        }
      }
      onChanged();
      if (failed > 0) {
        setError(`${failed} of ${pairs.length} relations were not created (they may already exist).`);
        return;
      }
      setError(null);
      setAdding(false);
      setFromSelection(false);
      return;
    }
    if (!target) return;
    try {
      await registryApi.addRelation(entity.id, { scope: scopeRequest(scope), to_entity_id: target.id, kind, fact_ids: basis, ...provenance });
      setAdding(false);
      setTarget(null);
      setBasis([]);
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const retire = async (relationId: string) => {
    try {
      await registryApi.retireRelation(entity.id, relationId);
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  return (
    <section className="grid grid-cols-[minmax(0,1fr)] gap-1.5">
      <h4 className="m-0 text-[11px] uppercase tracking-[0.07em] text-text-muted">Relations</h4>
      {detail.relations.length === 0 && !adding && <p className="m-0 text-xs text-text-muted">No relations yet.</p>}
      {detail.relations.map((relation) => {
        const other = relation.from.id === entity.id ? relation.to : relation.from;
        const outgoing = relation.from.id === entity.id;
        if (editing === relation.id) {
          return <RelationEditor key={relation.id} me={me} relation={relation} onDone={() => { setEditing(null); onChanged(); }} onCancel={() => setEditing(null)} />;
        }
        return (
          <div key={relation.id} className="group flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs">
            <span className="text-text-muted">{outgoing ? RELATION_TITLE[relation.kind] : `← ${RELATION_TITLE[relation.kind]}`}</span>
            <button type="button" className={cx('cursor-pointer font-medium hover:text-accent', focusRing)} onClick={() => onOpen(other.id)}>
              {other.name}
            </button>
            <span className="text-[10px] text-text-muted">{KIND_TITLE[other.kind]}</span>
            <span className="flex-1" />
            <span className="text-[10px] text-text-muted" title={relation.provenance.evidence || undefined}>
              {humanize(relation.provenance.method)} · {percent(relation.provenance.confidence)}{relation.fact_ids.length > 0 ? ` · ${relation.fact_ids.length} ${relation.fact_ids.length === 1 ? 'fact' : 'facts'}` : ''} · {formatRelative(Date.parse(relation.created_at) / 1000)}
            </span>
            <ScopeTag scope={relation.scope} me={me} />
            <Button variant="ghost" icon className="size-4 opacity-0 group-hover:opacity-100 focus-visible:opacity-100" aria-label="Edit relation" title="Edit relation" onClick={() => setEditing(relation.id)}>
              <IconPencil size={11} />
            </Button>
            <Button variant="ghost" className="h-5 px-1 text-[10px] text-critical opacity-0 group-hover:opacity-100 group-focus-within:opacity-100" onClick={() => void retire(relation.id)}>×</Button>
          </div>
        );
      })}
      {adding ? (
        <form className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline p-2" onSubmit={(event) => void submit(event)}>
          <div className="flex flex-wrap items-center gap-1.5 text-xs">
            {fromSelection ? (
              <span className="min-w-0 flex-1 text-text-secondary">
                {selected.length < 2
                  ? 'Select at least two entities on the canvas'
                  : `Every pair of ${selected.length} selected entities (${pairs.length} ${pairs.length === 1 ? 'relation' : 'relations'}):`}
              </span>
            ) : (
              <span className="truncate font-medium">{entity.name}</span>
            )}
            <Select aria-label="Relation" value={kind} onChange={(event) => setKind(event.target.value as RelationKind)}>
              {RELATION_KINDS.map((item) => <option key={item} value={item}>{RELATION_TITLE[item]}</option>)}
            </Select>
            {!fromSelection && target && (
              <>
                <span className="min-w-0 flex-1 truncate font-medium">{target.name}</span>
                <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setTarget(null)}>Change</Button>
              </>
            )}
          </div>
          {fromSelection && selected.length > 0 && (
            <div className="flex flex-wrap gap-1">
              {selected.map((item) => <span key={item.id} className="rounded-full border border-hairline px-2 py-px text-[11px] text-text-secondary">{item.name}</span>)}
            </div>
          )}
          {!fromSelection && !target && (
            <div className="flex items-center gap-1.5">
              <div className="min-w-0 flex-1"><EntityPicker exclude={entity.id} onPick={setTarget} /></div>
              {canvas && (
                <Button
                  variant="ghost"
                  icon
                  className="size-6"
                  title="Build relations between the entities of the selected nodes"
                  aria-label="Use the selected nodes"
                  onClick={() => { setFromSelection(true); setError(null); }}
                >
                  <IconHighlight size={13} />
                </Button>
              )}
            </div>
          )}
          {!fromSelection && target && (
            <BasisFactsPicker entities={[{ id: entity.id, name: entity.name }, { id: target.id, name: target.name }]} value={basis} onChange={setBasis} />
          )}
          <div className="flex justify-end"><ScopePicker me={me} value={scope} onChange={setScope} /></div>
          <ProvenanceFields value={provenance} onChange={setProvenance} />
          <div className="flex gap-1.5">
            <Button type="submit" variant="primary" className="h-7 text-xs" disabled={fromSelection ? pairs.length === 0 : !target}>{fromSelection ? `Add ${pairs.length || ""}`.trim() : "Add relation"}</Button>
            {fromSelection && <Button variant="ghost" className="h-7 text-xs" onClick={() => setFromSelection(false)}>Pick one</Button>}
            <Button className="h-7 text-xs" onClick={() => { setAdding(false); setFromSelection(false); }}>Cancel</Button>
          </div>
        </form>
      ) : (
        <Button variant="ghost" className="h-6 justify-start px-1 text-[11px]" onClick={() => setAdding(true)}>+ relation</Button>
      )}
      <FormError message={error} />
    </section>
  );
}
