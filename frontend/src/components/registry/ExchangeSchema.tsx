import type { Dispatch, SetStateAction } from 'react';

import type { Me } from '../../api/account';
import { ENTITY_KINDS, FIELD_KINDS, KIND_TITLE, RISKS, humanize, type FieldKind, type Risk } from '../../api/registry';
import type { Current, ExchangeFile, FileCategory, FileField } from '../../lib/registryExchange';
import {
  ADD_OPTION,
  DROP_VALUE,
  canEditField,
  kindsOf,
  missingOptions,
  pointAt,
  repeats,
  usableFields,
  valuesOf,
  type CategoryChoice,
  type Choices,
  type FieldChoice,
} from '../../lib/registryImport';
import { Checkbox, Input, cx, focusRing } from '../ui';
import { Labeled, RiskBadge, Select, fieldGrid } from './common';

const KEY_RE = /^[a-z][a-z0-9_]{0,47}$/;

export function schemaProblem(file: ExchangeFile, current: Current, choices: Choices): string | null {
  const taken = new Set(usableFields(current.fields, choices.scope).map((field) => field.key));
  for (const field of file.fields) {
    const choice = choices.fields[field.key];
    if (choice.action === 'use' && !choice.target) return 'Choose which of your fields each mapped field goes to.';
    if (choice.action !== 'create') continue;
    if (!KEY_RE.test(choice.key) || !choice.label.trim()) return 'A new field needs a key of lowercase latin letters, digits and _, and a label.';
    if (taken.has(choice.key)) return 'You already have a field with this key: pick another key or map to it.';
    if (choice.kind === 'enum' && !choice.options.trim()) return 'A new enum field needs options.';
    taken.add(choice.key);
  }
  const slugs = new Set(current.categories.map((category) => category.slug));
  for (const category of file.categories) {
    const choice = choices.categories[category.slug];
    if (choice.action === 'use' && !choice.target) return 'Choose which of your categories each mapped category goes to.';
    if (choice.action !== 'create') continue;
    if (!KEY_RE.test(choice.slug) || !choice.name.trim()) return 'A new category needs a slug of lowercase latin letters, digits and _, and a name.';
    if (slugs.has(choice.slug)) return 'You already have a category with this slug: pick another slug or map to it.';
    slugs.add(choice.slug);
  }
  return null;
}

interface Props {
  me: Me;
  file: ExchangeFile;
  current: Current;
  choices: Choices;
  onChange: Dispatch<SetStateAction<Choices | null>>;
}

export function SchemaStep({ me, file, current, choices, onChange }: Props) {
  const setField = (key: string, next: FieldChoice) => onChange((held) => held && { ...held, fields: { ...held.fields, [key]: next } });
  const setCategory = (slug: string, next: CategoryChoice) => onChange((held) => held && { ...held, categories: { ...held.categories, [slug]: next } });
  const curator = me.registry_curator ?? false;

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-4">
      {file.fields.length > 0 && (
        <section className="grid gap-2">
          <h3 className="m-0 text-sm font-semibold">Identity fields</h3>
          <p className="m-0 text-xs text-text-secondary">Decide where each field of the file goes: to a field you have, to a new one, or nowhere.</p>
          {file.fields.map((field) => (
            <FieldRow key={field.key} me={me} file={file} current={current} scope={choices.scope} source={field} choice={choices.fields[field.key]} onChange={(next) => setField(field.key, next)} />
          ))}
        </section>
      )}
      {file.categories.length > 0 && (
        <section className="grid gap-2">
          <h3 className="m-0 text-sm font-semibold">Categories</h3>
          {!curator && <p className="m-0 text-xs text-text-secondary">Categories are shared by everyone, only a registry curator can add or change them. You can map them to the ones that exist or skip them.</p>}
          {file.categories.map((category) => (
            <CategoryRow key={category.slug} file={file} current={current} curator={curator} source={category} choice={choices.categories[category.slug]} onChange={(next) => setCategory(category.slug, next)} />
          ))}
        </section>
      )}
    </div>
  );
}

const rowClass = 'grid gap-2 rounded-ui-sm border border-hairline p-3 text-xs';

function FieldRow({ me, file, current, scope, source, choice, onChange }: {
  me: Me;
  file: ExchangeFile;
  current: Current;
  scope: string;
  source: FileField;
  choice: FieldChoice;
  onChange: (next: FieldChoice) => void;
}) {
  const usable = usableFields(current.fields, scope);
  const target = choice.action === 'use' ? usable.find((field) => field.key === choice.target) ?? null : null;
  const editable = target !== null && canEditField(target, me);
  const missing = target ? missingOptions(file, source, target) : [];
  const kinds = kindsOf(file, source.key);
  const alien = target && target.applies_to.length > 0 ? kinds.filter((kind) => !target.applies_to.includes(kind)) : [];
  const values = valuesOf(file, source.key);

  return (
    <div className={rowClass}>
      <div className="flex flex-wrap items-center gap-2">
        <strong data-no-i18n>{source.label}</strong>
        <span className="font-mono-ui text-[11px] text-text-muted" data-no-i18n>{source.key}</span>
        <span className="text-text-muted">{source.described ? humanize(source.kind) : 'not described in the file'}</span>
        <span className="min-w-0 max-w-[260px] truncate text-text-muted" data-no-i18n title={values.slice(0, 20).join('\n')}>{values.slice(0, 3).join(', ')}</span>
        <span className="ml-auto flex flex-wrap gap-2">
          <Select
            aria-label={`Action for ${source.key}`}
            value={choice.action}
            onChange={(event) => {
              const action = event.target.value as FieldChoice['action'];
              onChange(action === 'use' ? pointAt(choice, file, source, usable.find((field) => field.key === source.key) ?? null, me) : { ...choice, action });
            }}
          >
            <option value="use">Map to my field</option>
            <option value="create" disabled={scope === 'canvas' || scope === 'case'}>Create a field</option>
            <option value="loose">Keep as an unknown field</option>
            <option value="skip">Skip</option>
          </Select>
          {choice.action === 'use' && (
            <Select aria-label={`My field for ${source.key}`} value={choice.target} onChange={(event) => onChange(pointAt(choice, file, source, usable.find((field) => field.key === event.target.value) ?? null, me))}>
              <option value="">Choose a field…</option>
              {usable.map((field) => <option key={field.id} value={field.key}>{`${field.label} (${field.key}, ${field.kind})`}</option>)}
            </Select>
          )}
        </span>
      </div>

      {target && source.described && target.kind !== source.kind && (
        <p className="m-0 text-critical"><span>The kinds differ</span>: <span data-no-i18n>{source.kind} → {target.kind}</span>. <span>Values that do not fit will be listed after the import.</span></p>
      )}
      {target && !target.multiple && repeats(file, source.key) && (
        <Checkbox checked={choice.allowMultiple} disabled={!editable} onChange={(event) => onChange({ ...choice, allowMultiple: event.target.checked })}>
          Let my field hold several values, otherwise only the first one is taken
        </Checkbox>
      )}
      {alien.length > 0 && (
        <Checkbox checked={choice.widen} disabled={!editable} onChange={(event) => onChange({ ...choice, widen: event.target.checked })}>
          <span>Also apply my field to: {alien.map((kind) => KIND_TITLE[kind]).join(', ')}</span>
        </Checkbox>
      )}
      {missing.length > 0 && target && (
        <div className="grid gap-1">
          <span className="text-text-secondary">Values my field does not have</span>
          {missing.map((value) => (
            <div key={value} className="flex items-center gap-2">
              <span className="w-48 truncate" data-no-i18n title={value}>{value}</span>
              <Select aria-label={`Value ${value}`} value={choice.values[value] ?? DROP_VALUE} onChange={(event) => onChange({ ...choice, values: { ...choice.values, [value]: event.target.value } })}>
                <option value={ADD_OPTION} disabled={!editable}>Add it to my field</option>
                <option value={DROP_VALUE}>Skip</option>
                {target.options.map((option) => <option key={option} value={option}>{`→ ${option}`}</option>)}
              </Select>
            </div>
          ))}
        </div>
      )}

      {choice.action === 'create' && (
        <>
          <div className={fieldGrid}>
            <Labeled title="Key"><Input className="h-8 font-mono-ui" value={choice.key} invalid={!KEY_RE.test(choice.key)} onChange={(event) => onChange({ ...choice, key: event.target.value })} /></Labeled>
            <Labeled title="Label"><Input className="h-8" maxLength={64} value={choice.label} onChange={(event) => onChange({ ...choice, label: event.target.value })} /></Labeled>
            <Labeled title="Kind">
              <Select value={choice.kind} onChange={(event) => onChange({ ...choice, kind: event.target.value as FieldKind })}>
                {FIELD_KINDS.map((kind) => <option key={kind} value={kind}>{humanize(kind)}</option>)}
              </Select>
            </Labeled>
            {choice.kind === 'enum' && (
              <Labeled title="Options, comma separated" className="col-span-full"><Input className="h-8" value={choice.options} onChange={(event) => onChange({ ...choice, options: event.target.value })} /></Labeled>
            )}
          </div>
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
            <Checkbox checked={choice.multiple} onChange={(event) => onChange({ ...choice, multiple: event.target.checked })}>Several values</Checkbox>
            <Checkbox checked={choice.sensitive} onChange={(event) => onChange({ ...choice, sensitive: event.target.checked })}>Sensitive, hidden from viewers</Checkbox>
            <span className="flex flex-wrap items-center gap-1">
              {ENTITY_KINDS.map((kind) => (
                <button
                  key={kind}
                  type="button"
                  aria-pressed={choice.appliesTo.includes(kind)}
                  className={cx('cursor-pointer rounded-full border border-hairline px-2 py-0.5 text-[11px] text-text-secondary aria-pressed:border-accent aria-pressed:text-accent', focusRing)}
                  onClick={() => onChange({ ...choice, appliesTo: choice.appliesTo.includes(kind) ? choice.appliesTo.filter((item) => item !== kind) : [...choice.appliesTo, kind] })}
                >
                  {KIND_TITLE[kind]}
                </button>
              ))}
              {choice.appliesTo.length === 0 && <span className="text-[11px] text-text-muted">every kind</span>}
            </span>
          </div>
        </>
      )}
    </div>
  );
}

function CategoryRow({ file, current, curator, source, choice, onChange }: {
  file: ExchangeFile;
  current: Current;
  curator: boolean;
  source: FileCategory;
  choice: CategoryChoice;
  onChange: (next: CategoryChoice) => void;
}) {
  const target = choice.action === 'use' ? current.categories.find((category) => category.slug === choice.target) ?? null : null;
  const siblings = file.categories.filter((category) => category.slug !== source.slug && !current.categories.some((item) => item.slug === category.slug));
  return (
    <div className={rowClass}>
      <div className="flex flex-wrap items-center gap-2">
        <strong data-no-i18n>{source.name}</strong>
        <span className="font-mono-ui text-[11px] text-text-muted" data-no-i18n>{source.slug}</span>
        {source.described && <RiskBadge risk={source.default_risk} />}
        <span className="ml-auto flex flex-wrap gap-2">
          <Select aria-label={`Action for ${source.slug}`} value={choice.action} onChange={(event) => onChange({ ...choice, action: event.target.value as CategoryChoice['action'] })}>
            <option value="use">Map to my category</option>
            <option value="create" disabled={!curator}>Create a category</option>
            <option value="skip">Skip</option>
          </Select>
          {choice.action === 'use' && (
            <Select aria-label={`My category for ${source.slug}`} value={choice.target} onChange={(event) => onChange({ ...choice, target: event.target.value, takeRisk: false })}>
              <option value="">Choose a category…</option>
              {current.categories.map((category) => <option key={category.id} value={category.slug}>{`${'  '.repeat(category.depth)}${category.name}`}</option>)}
            </Select>
          )}
        </span>
      </div>
      {target && source.described && target.default_risk !== source.default_risk && (
        <Checkbox checked={choice.takeRisk} disabled={!curator} onChange={(event) => onChange({ ...choice, takeRisk: event.target.checked, risk: source.default_risk })}>
          <span>Take the risk from the file instead of mine</span> <RiskBadge risk={target.default_risk} />
        </Checkbox>
      )}
      {choice.action === 'create' && (
        <div className={fieldGrid}>
          <Labeled title="Slug"><Input className="h-8 font-mono-ui" value={choice.slug} invalid={!KEY_RE.test(choice.slug)} onChange={(event) => onChange({ ...choice, slug: event.target.value })} /></Labeled>
          <Labeled title="Name"><Input className="h-8" maxLength={64} value={choice.name} onChange={(event) => onChange({ ...choice, name: event.target.value })} /></Labeled>
          <Labeled title="Parent">
            <Select value={choice.parent} onChange={(event) => onChange({ ...choice, parent: event.target.value })}>
              <option value="">No parent</option>
              {current.categories.map((category) => <option key={category.id} value={category.slug}>{category.name}</option>)}
              {siblings.map((category) => <option key={category.slug} value={category.slug}>{category.name}</option>)}
            </Select>
          </Labeled>
          <Labeled title="Default risk">
            <Select value={choice.risk} onChange={(event) => onChange({ ...choice, risk: event.target.value as Risk })}>
              {RISKS.map((risk) => <option key={risk} value={risk}>{humanize(risk)}</option>)}
            </Select>
          </Labeled>
        </div>
      )}
    </div>
  );
}
