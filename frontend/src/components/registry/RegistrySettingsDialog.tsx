import { useCallback, useEffect, useState, type FormEvent } from 'react';

import type { Me } from '../../api/account';
import {
  ENTITY_KINDS,
  FIELD_KINDS,
  KIND_TITLE,
  RISKS,
  flattenCategories,
  humanize,
  registryApi,
  scopeRequest,
  type ApiKey,
  type Category,
  type EntityKind,
  type Field,
  type FieldKind,
  type KeyScope,
  type Risk,
  type SourceKind,
  type UnknownField,
} from '../../api/registry';
import { formatRelative } from '../../lib/format';
import { FormError, Modal, errorText } from '../Modal';
import { Button, Checkbox, Field as FormField, FieldLabel, Input, cx, focusRing } from '../ui';
import { RiskBadge, ScopePicker, ScopeTag, Select, writableScopes } from './common';

export type SettingsTab = 'fields' | 'categories' | 'keys';

const TABS: Array<{ tab: SettingsTab; title: string }> = [
  { tab: 'fields', title: 'Identity fields' },
  { tab: 'categories', title: 'Categories' },
  { tab: 'keys', title: 'API keys' },
];

export function RegistrySettingsDialog({ me, initialTab = 'fields', onClose }: { me: Me; initialTab?: SettingsTab; onClose: () => void }) {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  return (
    <Modal title="Registry settings" subtitle="The fields entity forms are built from, the category tree and keys for scripts and agents." onClose={onClose} width="lg">
      <div className="mb-3 flex gap-1 border-b border-hairline pb-2">
        {TABS.map((item) => (
          <Button key={item.tab} variant="ghost" aria-pressed={tab === item.tab} className="h-7 text-xs" onClick={() => setTab(item.tab)}>
            {item.title}
          </Button>
        ))}
      </div>
      {tab === 'fields' && <FieldsTab me={me} />}
      {tab === 'categories' && <CategoriesTab me={me} />}
      {tab === 'keys' && <KeysTab />}
    </Modal>
  );
}

interface FieldDraft {
  scope: string;
  key: string;
  label: string;
  kind: FieldKind;
  applies_to: EntityKind[];
  multiple: boolean;
  sensitive: boolean;
  options: string;
  position: number;
}

const EMPTY_FIELD: FieldDraft = {
  scope: 'user',
  key: '',
  label: '',
  kind: 'text',
  applies_to: [],
  multiple: true,
  sensitive: false,
  options: '',
  position: 500,
};

function fieldDraft(field: Field): FieldDraft {
  return {
    scope: field.scope.kind === 'team' ? field.scope.id ?? 'user' : field.scope.kind,
    key: field.key,
    label: field.label,
    kind: field.kind,
    applies_to: field.applies_to,
    multiple: field.multiple,
    sensitive: field.sensitive,
    options: field.options.join(', '),
    position: field.position,
  };
}

function FieldsTab({ me }: { me: Me }) {
  const [fields, setFields] = useState<Field[] | null>(null);
  const [unknown, setUnknown] = useState<UnknownField[]>([]);
  const [editing, setEditing] = useState<string | 'new' | null>(null);
  const [draft, setDraft] = useState<FieldDraft>(EMPTY_FIELD);
  const [adopting, setAdopting] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const reload = useCallback(async () => {
    const [nextFields, nextUnknown] = await Promise.all([registryApi.fields(), registryApi.unknownFields()]);
    setFields(nextFields);
    setUnknown(nextUnknown);
  }, []);
  useEffect(() => { reload().catch((cause) => setError(errorText(cause))); }, [reload]);

  const adopt = async (key: string, fieldId: string) => {
    const result = await registryApi.adoptUnknown(key, fieldId);
    setNotice(result.left > 0
      ? `${result.adopted} facts of ${key} moved to the field, ${result.left} stay unknown: their values do not fit it or their scope is not yours to change.`
      : `${result.adopted} facts of ${key} moved to the field.`);
  };

  const startFromUnknown = (item: UnknownField) => {
    const own = item.scope.kind === 'user' || item.scope.kind === 'global' || item.scope.kind === 'team'
      ? (item.scope.kind === 'team' ? item.scope.id ?? 'user' : item.scope.kind)
      : 'user';
    const allowed = writableScopes(me).some((scope) => scope.value === own);
    setDraft({ ...EMPTY_FIELD, key: item.key, label: humanize(item.key), scope: allowed ? own : 'user' });
    setAdopting(item.key);
    setEditing('new');
  };

  const retireUnknown = async (key: string) => {
    if (!window.confirm(`Retire every live fact under ${key} that you can change? They stay in storage.`)) return;
    setError(null);
    try {
      const result = await registryApi.retireUnknown(key);
      setNotice(`${result.retired} facts of ${key} retired.`);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const adoptExisting = async (item: UnknownField, field: Field) => {
    setError(null);
    try {
      await adopt(item.key, field.id);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const set = <K extends keyof FieldDraft>(key: K, value: FieldDraft[K]) => setDraft((current) => ({ ...current, [key]: value }));
  const options = () => draft.options.split(',').map((option) => option.trim()).filter(Boolean);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    try {
      if (editing === 'new') {
        const created = await registryApi.createField({
          scope: scopeRequest(draft.scope),
          key: draft.key.trim(),
          label: draft.label,
          kind: draft.kind,
          applies_to: draft.applies_to,
          multiple: draft.multiple,
          sensitive: draft.sensitive,
          options: draft.kind === 'enum' ? options() : [],
          position: draft.position,
        });
        if (adopting && adopting === created.key) await adopt(adopting, created.id);
      } else if (editing) {
        await registryApi.updateField(editing, {
          label: draft.label,
          applies_to: draft.applies_to,
          multiple: draft.multiple,
          sensitive: draft.sensitive,
          options: draft.kind === 'enum' ? options() : undefined,
          position: draft.position,
        });
      }
      setEditing(null);
      setAdopting(null);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const retire = async (field: Field) => {
    try {
      await registryApi.retireField(field.id);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const toggleKind = (kind: EntityKind) => set('applies_to', draft.applies_to.includes(kind)
    ? draft.applies_to.filter((item) => item !== kind)
    : [...draft.applies_to, kind]);

  const form = (
    <form className="grid grid-cols-[minmax(0,1fr)] gap-2 rounded-ui-sm border border-hairline p-3" onSubmit={(event) => void submit(event)}>
      <div className="grid grid-cols-3 gap-2">
        <FormField>
          <FieldLabel htmlFor="field-key">Key</FieldLabel>
          <Input
            id="field-key"
            className="h-8 font-mono-ui text-xs"
            placeholder="discord"
            pattern="[a-z][a-z0-9_]{0,47}"
            title="Lowercase latin letters, digits and _, it never changes"
            disabled={editing !== 'new'}
            value={draft.key}
            onChange={(event) => set('key', event.target.value)}
          />
        </FormField>
        <FormField>
          <FieldLabel htmlFor="field-label">Label</FieldLabel>
          <Input id="field-label" className="h-8 text-xs" maxLength={64} value={draft.label} onChange={(event) => set('label', event.target.value)} />
        </FormField>
        <FormField>
          <FieldLabel>Kind</FieldLabel>
          <Select disabled={editing !== 'new'} value={draft.kind} onChange={(event) => set('kind', event.target.value as FieldKind)}>
            {FIELD_KINDS.map((kind) => <option key={kind} value={kind}>{humanize(kind)}</option>)}
          </Select>
        </FormField>
      </div>
      {draft.kind === 'enum' && (
        <FormField>
          <FieldLabel htmlFor="field-options">Options, comma separated</FieldLabel>
          <Input id="field-options" className="h-8 text-xs" value={draft.options} onChange={(event) => set('options', event.target.value)} />
        </FormField>
      )}
      <FormField>
        <FieldLabel>Applies to</FieldLabel>
        <div className="flex flex-wrap gap-1">
          {ENTITY_KINDS.map((kind) => (
            <button
              key={kind}
              type="button"
              aria-pressed={draft.applies_to.includes(kind)}
              className={cx('cursor-pointer rounded-full border border-hairline px-2 py-0.5 text-[11px] text-text-secondary aria-pressed:border-accent aria-pressed:text-accent', focusRing)}
              onClick={() => toggleKind(kind)}
            >
              {KIND_TITLE[kind]}
            </button>
          ))}
          {draft.applies_to.length === 0 && <span className="text-[11px] text-text-muted">every kind</span>}
        </div>
      </FormField>
      <div className="flex flex-wrap items-center gap-4">
        <Checkbox checked={draft.multiple} onChange={(event) => set('multiple', event.target.checked)}>Several values</Checkbox>
        <Checkbox checked={draft.sensitive} onChange={(event) => set('sensitive', event.target.checked)}>Sensitive, hidden from viewers</Checkbox>
        <label className="flex items-center gap-1.5 text-xs text-text-secondary">
          Order
          <Input type="number" className="h-7 w-20 text-xs" value={draft.position} onChange={(event) => set('position', Number(event.target.value))} />
        </label>
        {editing === 'new' && <ScopePicker me={me} value={draft.scope} onChange={(value) => set('scope', value)} noCanvas />}
      </div>
      <div className="flex gap-2">
        <Button type="submit" variant="primary" className="h-8" disabled={!draft.label.trim() || (editing === 'new' && !draft.key.trim())}>
          {editing === 'new' ? 'Create field' : 'Save'}
        </Button>
        <Button className="h-8" onClick={() => { setEditing(null); setAdopting(null); }}>Cancel</Button>
      </div>
    </form>
  );

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-2">
      <p className="m-0 text-xs text-text-secondary">
        Every value on an entity is a fact with its own source and confidence. A team may add its own fields; a key and a kind never change once facts rely on them.
      </p>
      <FormError message={error} />
      {notice && <p className="m-0 text-[11px] text-text-secondary" role="status">{notice}</p>}
      {unknown.length > 0 && (
        <UnknownFieldsCard
          me={me}
          items={unknown}
          fields={fields ?? []}
          busy={editing !== null}
          onCreate={startFromUnknown}
          onAdopt={(item, field) => void adoptExisting(item, field)}
          onRetire={(key) => void retireUnknown(key)}
        />
      )}
      {editing === null && (
        <Button className="h-8 justify-self-start" onClick={() => { setDraft({ ...EMPTY_FIELD, scope: writableScopes(me)[0]?.value ?? 'user' }); setAdopting(null); setEditing('new'); }}>
          New field
        </Button>
      )}
      {editing === 'new' && form}
      {fields === null && <p className="m-0 text-[13px] text-text-muted">Loading…</p>}
      <div className="grid grid-cols-[minmax(0,1fr)] gap-px">
        {fields?.map((field) => (
          editing === field.id ? <div key={field.id}>{form}</div> : (
            <div key={field.id} className="group flex items-center gap-3 rounded-ui-sm px-2 py-1.5 text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
              <span className="w-36 truncate font-medium">{field.label}</span>
              <span className="w-32 truncate font-mono-ui text-[11px] text-text-muted">{field.key}</span>
              <span className="w-16 text-text-secondary">{humanize(field.kind)}</span>
              <span className="min-w-0 flex-1 truncate text-text-muted">
                {field.applies_to.length === 0 ? 'every kind' : field.applies_to.map((kind) => KIND_TITLE[kind]).join(', ')}
                {field.sensitive && ' · sensitive'}
                {!field.multiple && ' · one value'}
              </span>
              <ScopeTag scope={field.scope} me={me} />
              <span className="flex gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100">
                <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => { setDraft(fieldDraft(field)); setEditing(field.id); }}>Edit</Button>
                <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" onClick={() => void retire(field)}>Retire</Button>
              </span>
            </div>
          )
        ))}
      </div>
    </div>
  );
}

function UnknownFieldsCard({ me, items, fields, busy, onCreate, onAdopt, onRetire }: {
  me: Me;
  items: UnknownField[];
  fields: Field[];
  busy: boolean;
  onCreate: (item: UnknownField) => void;
  onAdopt: (item: UnknownField, field: Field) => void;
  onRetire: (key: string) => void;
}) {
  return (
    <section className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-[color-mix(in_srgb,var(--series-token)_45%,transparent)] p-3">
      <div className="flex items-baseline gap-2">
        <h4 className="m-0 text-[11px] uppercase tracking-[0.07em] text-text-muted">Unknown fields</h4>
        <span className="text-[11px] tabular-nums text-text-muted">{items.length}</span>
      </div>
      <p className="m-0 text-xs text-text-secondary">
        Facts stored under keys no live field describes: sent through the API before the field existed, or left by a retired field. They show on entities as plain text; create the field to check and type them.
      </p>
      <div className="grid grid-cols-[minmax(0,1fr)] gap-px">
        {items.map((item) => {
          const existing = fields.find((field) => field.key === item.key);
          return (
            <div key={`${item.key}:${item.scope.kind}:${item.scope.id ?? ''}`} className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-ui-sm px-2 py-1.5 text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
              <span className="w-36 truncate font-mono-ui text-[11px]">{item.key}</span>
              <span className="tabular-nums text-text-secondary">
                {item.facts} fact{item.facts === 1 ? '' : 's'} · {item.entities} entit{item.entities === 1 ? 'y' : 'ies'}
              </span>
              <span className="min-w-0 flex-1 truncate text-text-muted" title={item.samples.join(', ')}>
                {item.retired_field && 'retired field · '}
                {item.samples.length > 0 ? item.samples.join(', ') : 'values hidden'}
              </span>
              <span className="text-text-muted">{formatRelative(Date.parse(item.last_seen) / 1000)}</span>
              <ScopeTag scope={item.scope} me={me} />
              <span className="flex gap-0.5">
                {existing ? (
                  <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={busy} onClick={() => onAdopt(item, existing)}>
                    Move to {existing.label}
                  </Button>
                ) : (
                  <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={busy} onClick={() => onCreate(item)}>Create field</Button>
                )}
                <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" disabled={busy} onClick={() => onRetire(item.key)}>Retire facts</Button>
              </span>
            </div>
          );
        })}
      </div>
    </section>
  );
}

function CategoriesTab({ me }: { me: Me }) {
  const [tree, setTree] = useState<Category[] | null>(null);
  const [slug, setSlug] = useState('');
  const [name, setName] = useState('');
  const [parent, setParent] = useState('');
  const [risk, setRisk] = useState<Risk>('medium');
  const [error, setError] = useState<string | null>(null);
  const curator = me.registry_curator ?? false;

  const reload = useCallback(async () => setTree(await registryApi.categories()), []);
  useEffect(() => { reload().catch((cause) => setError(errorText(cause))); }, [reload]);

  const attempt = async (work: () => Promise<unknown>) => {
    setError(null);
    try {
      await work();
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const flat = flattenCategories(tree ?? []);

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-2">
      <p className="m-0 text-xs text-text-secondary">
        An entity takes the highest default risk of its categories unless the entity overrides it.
        {!curator && ' Only registry curators change the tree.'}
      </p>
      <FormError message={error} />
      <div className="grid grid-cols-[minmax(0,1fr)] gap-px">
        {flat.map((category) => (
          <div key={category.id} className="group flex items-center gap-3 rounded-ui-sm px-2 py-1 text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
            <span className="min-w-0 flex-1 truncate" style={{ paddingLeft: category.depth * 16 }}>
              {category.name} <span className="font-mono-ui text-[11px] text-text-muted">{category.slug}</span>
            </span>
            {curator ? (
              <Select
                aria-label={`Default risk of ${category.name}`}
                className="h-7"
                value={category.default_risk}
                onChange={(event) => void attempt(() => registryApi.updateCategory(category.id, { default_risk: event.target.value as Risk }))}
              >
                {RISKS.map((item) => <option key={item} value={item}>{humanize(item)}</option>)}
              </Select>
            ) : <RiskBadge risk={category.default_risk} />}
            {curator && (
              <Button
                variant="ghost"
                className="h-6 px-1.5 text-[11px] text-critical opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
                onClick={() => void attempt(() => registryApi.deleteCategory(category.id))}
              >
                Delete
              </Button>
            )}
          </div>
        ))}
      </div>
      {curator && (
        <form
          className="flex flex-wrap gap-1.5 pt-2"
          onSubmit={(event) => {
            event.preventDefault();
            void attempt(async () => {
              await registryApi.createCategory({ slug: slug.trim(), name, parent_id: parent || null, default_risk: risk });
              setSlug('');
              setName('');
            });
          }}
        >
          <Input className="h-8 w-36 font-mono-ui text-xs" placeholder="slug" value={slug} onChange={(event) => setSlug(event.target.value)} />
          <Input className="h-8 min-w-0 flex-1 text-xs" placeholder="Name" value={name} onChange={(event) => setName(event.target.value)} />
          <Select aria-label="Parent" value={parent} onChange={(event) => setParent(event.target.value)}>
            <option value="">Top level</option>
            {flat.map((category) => <option key={category.id} value={category.id}>{category.name}</option>)}
          </Select>
          <Select aria-label="Default risk" value={risk} onChange={(event) => setRisk(event.target.value as Risk)}>
            {RISKS.map((item) => <option key={item} value={item}>{humanize(item)}</option>)}
          </Select>
          <Button type="submit" className="h-8" disabled={!slug.trim() || !name.trim()}>Add</Button>
        </form>
      )}
    </div>
  );
}

function KeysTab() {
  const [keys, setKeys] = useState<ApiKey[] | null>(null);
  const [name, setName] = useState('');
  const [scope, setScope] = useState<KeyScope>('read');
  const [source, setSource] = useState<SourceKind>('agent');
  const [token, setToken] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => setKeys(await registryApi.apiKeys()), []);
  useEffect(() => { reload().catch((cause) => setError(errorText(cause))); }, [reload]);

  const create = async (event: FormEvent) => {
    event.preventDefault();
    setError(null);
    try {
      const minted = await registryApi.createApiKey(name, scope, source);
      setToken(minted.token);
      setName('');
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const revoke = async (key: ApiKey) => {
    try {
      await registryApi.revokeApiKey(key.id);
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-2">
      <p className="m-0 text-xs text-text-secondary">
        Send a key as <code className="font-mono-ui">Authorization: Bearer lsk_…</code>. It acts as you, and what it writes is marked with its source: a provider for imports, an agent for automated research.
      </p>
      <form className="flex flex-wrap gap-1.5" onSubmit={(event) => void create(event)}>
        <Input className="h-8 min-w-0 flex-1 text-xs" placeholder="Key name, e.g. ofac importer" maxLength={64} value={name} onChange={(event) => setName(event.target.value)} />
        <Select aria-label="Scope" value={scope} onChange={(event) => setScope(event.target.value as KeyScope)}>
          <option value="read">Reads only</option>
          <option value="write">Reads and writes</option>
        </Select>
        <Select aria-label="Source" value={source} onChange={(event) => setSource(event.target.value as SourceKind)}>
          <option value="agent">Agent</option>
          <option value="provider">Provider</option>
          <option value="user">Me</option>
        </Select>
        <Button type="submit" variant="primary" className="h-8" disabled={!name.trim()}>Create key</Button>
      </form>
      {token && (
        <div className="grid grid-cols-[minmax(0,1fr)] gap-1 rounded-ui-sm border border-accent p-2 text-xs">
          <span>Copy the key now, it is not shown again:</span>
          <code className="select-all break-all font-mono-ui text-[11px]">{token}</code>
          <Button className="h-7 justify-self-start text-xs" onClick={() => { void navigator.clipboard.writeText(token).catch(() => undefined); setToken(null); }}>
            Copy and hide
          </Button>
        </div>
      )}
      <FormError message={error} />
      <div className="grid grid-cols-[minmax(0,1fr)] gap-px">
        {keys?.map((key) => (
          <div key={key.id} className={cx('flex items-center gap-3 rounded-ui-sm px-2 py-1.5 text-xs', key.revoked_at && 'opacity-50')}>
            <span className="min-w-0 flex-1 truncate font-medium">{key.name}</span>
            <span className="text-text-muted">{key.scope === 'write' ? 'read + write' : 'read'} · {key.source_kind}</span>
            <span className="text-text-muted">
              {key.revoked_at ? 'revoked' : key.last_used_at ? `used ${formatRelative(Date.parse(key.last_used_at) / 1000)}` : 'never used'}
            </span>
            {!key.revoked_at && <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" onClick={() => void revoke(key)}>Revoke</Button>}
          </div>
        ))}
        {keys?.length === 0 && <p className="m-0 text-xs text-text-muted">No keys yet.</p>}
      </div>
    </div>
  );
}
