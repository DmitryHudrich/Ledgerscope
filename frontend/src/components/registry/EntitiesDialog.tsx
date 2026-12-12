import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';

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
  type Attribution,
  type Category,
  type Cluster,
  type Entity,
  type EntityDetail,
  type EntityKind,
  type EntityPatch,
  type Fact,
  type Field,
  type ProvenanceRequest,
  type RelationKind,
  type Risk,
} from '../../api/registry';
import { displayAddress } from '../../lib/chain';
import { formatRelative, shortAddress } from '../../lib/format';
import { FormError, Modal, errorText } from '../Modal';
import { IconSearch } from '../Icons';
import { Button, Field as FormField, FieldLabel, Input, cx, focusRing } from '../ui';
import {
  DEFAULT_PROVENANCE,
  EntityPicker,
  ProvenanceFields,
  RiskBadge,
  ScopePicker,
  ScopeTag,
  Select,
  percent,
  useDebounced,
  writableScopes,
} from './common';

interface Props {
  me: Me;
  chains: ChainInfo[];
  initialEntity: string | null;
  onFocusAddress: (chainId: number, address: string) => void;
  onOpenCluster: (id: string) => void;
  onClose: () => void;
}

type View = { kind: 'list' } | { kind: 'entity'; id: string } | { kind: 'new'; name: string };

export function EntitiesDialog({ me, chains, initialEntity, onFocusAddress, onOpenCluster, onClose }: Props) {
  const [view, setView] = useState<View>(initialEntity ? { kind: 'entity', id: initialEntity } : { kind: 'list' });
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
    <Modal
      title={view.kind === 'list' ? 'Entities' : view.kind === 'new' ? 'New entity' : 'Entity'}
      subtitle="Organizations, people, protocols and unknown actors behind the addresses."
      onClose={onClose}
      width="lg"
    >
      {view.kind !== 'list' && (
        <Button variant="ghost" className="mb-2 h-7 px-2 text-xs" onClick={back}>← Back</Button>
      )}
      {view.kind === 'list' && (
        <EntityList categories={categories} onOpen={(id) => go({ kind: 'entity', id })} onCreate={(name) => go({ kind: 'new', name })} />
      )}
      {view.kind === 'new' && (
        <EntityForm
          me={me}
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
          chainName={chainName}
          onOpen={(id) => go({ kind: 'entity', id })}
          onFocusAddress={onFocusAddress}
          onOpenCluster={onOpenCluster}
        />
      )}
    </Modal>
  );
}

function EntityList({ categories, onOpen, onCreate }: {
  categories: Category[];
  onOpen: (id: string) => void;
  onCreate: (name: string) => void;
}) {
  const [search, setSearch] = useState('');
  const [category, setCategory] = useState('');
  const [kind, setKind] = useState('');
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
}

function draftOf(entity: Entity | null, name = ''): Draft {
  return {
    scope: 'user',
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

function EntityForm({ me, categories, entity, initialName, onSaved, onCancel }: {
  me: Me;
  categories: Category[];
  entity?: Entity;
  initialName?: string;
  onSaved: (entity: Entity) => void;
  onCancel?: () => void;
}) {
  const [draft, setDraft] = useState<Draft>(() => draftOf(entity ?? null, initialName));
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
    };
    try {
      onSaved(entity
        ? await registryApi.updateEntity(entity.id, body)
        : await registryApi.createEntity({ ...body, scope: scopeRequest(draft.scope), kind: draft.kind, name: draft.name }));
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
      {!entity && writableScopes(me).length > 1 && (
        <FormField>
          <FieldLabel>Who sees it</FieldLabel>
          <ScopePicker me={me} value={draft.scope} onChange={(value) => set('scope', value)} />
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
      <div className="flex gap-2">
        <Button type="submit" variant="primary" disabled={busy || !draft.name.trim()}>{entity ? 'Save' : 'Create'}</Button>
        {onCancel && <Button onClick={onCancel}>Cancel</Button>}
      </div>
    </form>
  );
}

function EntityCard({ me, id, categories, fields, chainName, onOpen, onFocusAddress, onOpenCluster }: {
  me: Me;
  id: string;
  categories: Category[];
  fields: Field[];
  chainName: (id: number) => string;
  onOpen: (id: string) => void;
  onFocusAddress: (chainId: number, address: string) => void;
  onOpenCluster: (id: string) => void;
}) {
  const [detail, setDetail] = useState<EntityDetail | null>(null);
  const [attributions, setAttributions] = useState<Attribution[]>([]);
  const [clusters, setClusters] = useState<Cluster[]>([]);
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => {
    const [next, owned, groups] = await Promise.all([
      registryApi.entity(id),
      registryApi.entityAttributions(id),
      registryApi.entityClusters(id),
    ]);
    setDetail(next);
    setAttributions(owned.items);
    setClusters(groups);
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
        categories={categories}
        entity={entity}
        onSaved={() => { setEditing(false); void reload(); }}
        onCancel={() => setEditing(false)}
      />
    );
  }

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-4">
      <section className="grid grid-cols-[minmax(0,1fr)] gap-1">
        <div className="flex items-center gap-2">
          <h3 className="m-0 min-w-0 flex-1 truncate text-lg font-semibold">{entity.name}</h3>
          <RiskBadge risk={entity.risk} />
          {detail.access === 'write' && <Button className="h-7 text-xs" onClick={() => setEditing(true)}>Edit</Button>}
        </div>
        <div className="flex flex-wrap gap-x-2 text-xs text-text-muted">
          <span>{KIND_TITLE[entity.kind]}</span>
          <ScopeTag scope={entity.scope} me={me} />
          {entity.parent && (
            <button type="button" className={cx('cursor-pointer hover:text-accent', focusRing)} onClick={() => onOpen(entity.parent!.id)}>
              part of {entity.parent.name}
            </button>
          )}
          {entity.jurisdiction && <span>{entity.jurisdiction}</span>}
          {entity.website && <a className="text-accent hover:underline" href={entity.website} target="_blank" rel="noreferrer noopener">{entity.website}</a>}
        </div>
        {entity.aliases.length > 0 && <div className="text-xs text-text-secondary">aka {entity.aliases.join(', ')}</div>}
        {entity.categories.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {entity.categories.map((category) => (
              <span key={category.id} className="rounded-full border border-hairline px-2 py-px text-[11px] text-text-secondary">{category.name}</span>
            ))}
          </div>
        )}
        {entity.description && <p className="m-0 whitespace-pre-wrap text-xs text-text-secondary">{entity.description}</p>}
        {detail.children.length > 0 && (
          <div className="flex flex-wrap gap-x-2 text-xs text-text-muted">
            Includes
            {detail.children.map((child) => (
              <button key={child.id} type="button" className={cx('cursor-pointer text-text-secondary hover:text-accent', focusRing)} onClick={() => onOpen(child.id)}>
                {child.name}
              </button>
            ))}
          </div>
        )}
      </section>

      <IdentitySection me={me} entity={entity} facts={detail.facts} fields={fields} onChanged={() => void reload()} />
      <RelationsSection me={me} detail={detail} onOpen={onOpen} onChanged={() => void reload()} />

      <section className="grid grid-cols-[minmax(0,1fr)] gap-1.5">
        <h4 className="m-0 text-[11px] uppercase tracking-[0.07em] text-text-muted">Addresses and clusters</h4>
        {attributions.length === 0 && clusters.length === 0 && (
          <p className="m-0 text-xs text-text-muted">No addresses yet. Attribute one from the graph.</p>
        )}
        {clusters.map((cluster) => (
          <button
            key={cluster.id}
            type="button"
            className={cx('flex cursor-pointer items-center gap-2 rounded-ui-sm px-2 py-1 text-left text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]', focusRing)}
            onClick={() => onOpenCluster(cluster.id)}
          >
            <span className="flex-1">Cluster · {cluster.size} addresses</span>
            <span className="text-text-muted">{chainName(cluster.chain_id)}</span>
          </button>
        ))}
        {attributions.filter((item) => item.target.type === 'address').map((item) => (
          <div key={item.id} className="flex items-center gap-2 px-2 text-xs">
            <button
              type="button"
              className={cx('cursor-pointer font-mono-ui text-[11px] hover:text-accent', focusRing)}
              title={item.target.address ?? ''}
              onClick={() => onFocusAddress(item.chain_id, item.target.address ?? '')}
            >
              {shortAddress(displayAddress(item.target.address ?? ''), 8, 6)}
            </button>
            <span className="text-text-muted">{item.role !== 'unknown' ? humanize(item.role) : ''}</span>
            <span className="flex-1" />
            <span className="text-text-muted">{humanize(item.provenance.method)} · {percent(item.provenance.confidence)} · {chainName(item.chain_id)}</span>
          </div>
        ))}
      </section>
      <FormError message={error} />
    </div>
  );
}

function IdentitySection({ me, entity, facts, fields, onChanged }: {
  me: Me;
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

  return (
    <section className="grid grid-cols-[minmax(0,1fr)] gap-1.5">
      <h4 className="m-0 text-[11px] uppercase tracking-[0.07em] text-text-muted">Identity</h4>
      {filled.length === 0 && orphan.length === 0 && <p className="m-0 text-xs text-text-muted">Nothing known yet.</p>}
      {[...filled.map((field) => ({ key: field.key, label: field.label, field })), ...orphan.map((fact) => ({ key: fact.field, label: humanize(fact.field), field: undefined }))]
        .filter((row, index, rows) => rows.findIndex((other) => other.key === row.key) === index)
        .map((row) => (
          <div key={row.key} className="grid grid-cols-[140px_1fr] gap-2 text-xs">
            <span className="pt-1 text-text-muted">{row.label}{row.field?.sensitive && <span className="ml-1 text-[10px] uppercase">private</span>}</span>
            <div className="grid grid-cols-[minmax(0,1fr)] gap-1">
              {byField(row.key).map((fact) => <FactRow key={fact.id} me={me} fact={fact} onRetire={() => void retire(fact)} />)}
              {row.field && (row.field.multiple || byField(row.key).length === 0) && adding !== row.key && (
                <Button variant="ghost" className="h-6 justify-start px-1 text-[11px]" onClick={() => setAdding(row.key)}>+ add</Button>
              )}
              {row.field && adding === row.key && (
                <FactForm me={me} entity={entity} field={row.field} onDone={() => { setAdding(null); onChanged(); }} onCancel={() => setAdding(null)} />
              )}
            </div>
          </div>
        ))}
      {empty.length > 0 && (
        <div className="flex flex-wrap items-center gap-1 pt-1">
          <span className="text-[11px] text-text-muted">Add</span>
          {empty.map((field) => (
            <Button key={field.id} variant="ghost" aria-pressed={adding === field.key} className="h-6 px-1.5 text-[11px]" onClick={() => setAdding(field.key)}>
              {field.label}
            </Button>
          ))}
        </div>
      )}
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

function FactRow({ me, fact, onRetire }: { me: Me; fact: Fact; onRetire: () => void }) {
  const isLink = fact.value !== null && /^https?:\/\//i.test(fact.value);
  return (
    <div className="group flex items-center gap-2">
      <span className="min-w-0 flex-1 truncate">
        {fact.redacted ? <span className="italic text-text-muted">hidden, needs write access</span>
          : isLink ? <a className="text-accent hover:underline" href={fact.value!} target="_blank" rel="noreferrer noopener">{fact.value}</a>
            : fact.value}
      </span>
      <span className="text-[10px] text-text-muted" title={fact.provenance.evidence || undefined}>
        {humanize(fact.provenance.method)} · {percent(fact.provenance.confidence)} · {fact.provenance.source_name}
      </span>
      <ScopeTag scope={fact.scope} me={me} />
      <Button variant="ghost" className="h-5 px-1 text-[10px] text-critical opacity-0 group-hover:opacity-100 group-focus-within:opacity-100" onClick={onRetire}>×</Button>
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
    <form className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline p-2" onSubmit={(event) => void submit(event)}>
      <div className="flex gap-1.5">
        {field.kind === 'enum' ? (
          <Select className="min-w-0 flex-1" value={value} onChange={(event) => setValue(event.target.value)}>
            <option value="">{field.label}…</option>
            {field.options.map((option) => <option key={option} value={option}>{humanize(option)}</option>)}
          </Select>
        ) : (
          <Input
            className="h-8 min-w-0 flex-1 text-xs"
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
        <Button type="submit" variant="primary" className="h-7 text-xs" disabled={busy || !value.trim()}>Add {field.label}</Button>
        <Button className="h-7 text-xs" onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  );
}

function RelationsSection({ me, detail, onOpen, onChanged }: {
  me: Me;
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
  const { entity } = detail;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!target) return;
    try {
      await registryApi.addRelation(entity.id, { scope: scopeRequest(scope), to_entity_id: target.id, kind, ...provenance });
      setAdding(false);
      setTarget(null);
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
        return (
          <div key={relation.id} className="group flex items-center gap-2 text-xs">
            <span className="text-text-muted">{outgoing ? RELATION_TITLE[relation.kind] : `← ${RELATION_TITLE[relation.kind]}`}</span>
            <button type="button" className={cx('cursor-pointer font-medium hover:text-accent', focusRing)} onClick={() => onOpen(other.id)}>
              {other.name}
            </button>
            <span className="text-[10px] text-text-muted">{KIND_TITLE[other.kind]}</span>
            <span className="flex-1" />
            <span className="text-[10px] text-text-muted" title={relation.provenance.evidence || undefined}>
              {humanize(relation.provenance.method)} · {percent(relation.provenance.confidence)} · {formatRelative(Date.parse(relation.created_at) / 1000)}
            </span>
            <ScopeTag scope={relation.scope} me={me} />
            <Button variant="ghost" className="h-5 px-1 text-[10px] text-critical opacity-0 group-hover:opacity-100 group-focus-within:opacity-100" onClick={() => void retire(relation.id)}>×</Button>
          </div>
        );
      })}
      {adding ? (
        <form className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline p-2" onSubmit={(event) => void submit(event)}>
          <div className="flex items-center gap-1.5 text-xs">
            <span className="truncate font-medium">{entity.name}</span>
            <Select aria-label="Relation" value={kind} onChange={(event) => setKind(event.target.value as RelationKind)}>
              {RELATION_KINDS.map((item) => <option key={item} value={item}>{RELATION_TITLE[item]}</option>)}
            </Select>
            {target && (
              <>
                <span className="min-w-0 flex-1 truncate font-medium">{target.name}</span>
                <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setTarget(null)}>Change</Button>
              </>
            )}
          </div>
          {!target && <EntityPicker exclude={entity.id} onPick={setTarget} />}
          <div className="flex justify-end"><ScopePicker me={me} value={scope} onChange={setScope} /></div>
          <ProvenanceFields value={provenance} onChange={setProvenance} />
          <div className="flex gap-1.5">
            <Button type="submit" variant="primary" className="h-7 text-xs" disabled={!target}>Add relation</Button>
            <Button className="h-7 text-xs" onClick={() => setAdding(false)}>Cancel</Button>
          </div>
        </form>
      ) : (
        <Button variant="ghost" className="h-6 justify-start px-1 text-[11px]" onClick={() => setAdding(true)}>+ relation</Button>
      )}
      <FormError message={error} />
    </section>
  );
}
