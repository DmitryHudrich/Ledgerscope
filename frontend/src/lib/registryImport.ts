import { labelApi, type Me, type UserLabel } from '../api/account';
import {
  registryApi,
  type Entity,
  type EntityDetail,
  type EntityKind,
  type EntityPatch,
  type Fact,
  type Field,
  type FieldKind,
  type Provenance,
  type ProvenanceRequest,
  type Risk,
  type ScopeInfo,
  type ScopeRequest,
} from '../api/registry';
import { holdRegistryChanges } from './registryEvents';
import {
  addressKey,
  pooled,
  type Current,
  type ExchangeFile,
  type FileAddress,
  type FileCategory,
  type FileEntity,
  type FileFact,
  type FileField,
  type Holder,
} from './registryExchange';

const MAX_EVIDENCE = 2000;
const MAX_ALIASES = 50;
const MAX_CATEGORIES = 10;

export const ADD_OPTION = '+';
export const DROP_VALUE = '-';

export interface FieldChoice {
  action: 'use' | 'create' | 'loose' | 'skip';
  target: string;
  key: string;
  label: string;
  kind: FieldKind;
  options: string;
  multiple: boolean;
  sensitive: boolean;
  appliesTo: EntityKind[];
  values: Record<string, string>;
  allowMultiple: boolean;
  widen: boolean;
}

export interface CategoryChoice {
  action: 'use' | 'create' | 'skip';
  target: string;
  slug: string;
  name: string;
  parent: string;
  risk: Risk;
  takeRisk: boolean;
}

export type Side = 'mine' | 'theirs';
export type Property = 'name' | 'kind' | 'jurisdiction' | 'website' | 'description' | 'risk_override';
export const PROPERTIES: Property[] = ['name', 'kind', 'jurisdiction', 'website', 'description', 'risk_override'];
export type AddressMove = 'skip' | 'move' | 'both';

export interface EntityChoice {
  action: 'create' | 'merge' | 'skip';
  target: string;
  sides: Partial<Record<Property, Side>>;
  offAliases: ReadonlySet<string>;
  offCategories: ReadonlySet<string>;
  offAddresses: ReadonlySet<string>;
  offFacts: ReadonlySet<number>;
  moves: Record<string, AddressMove>;
  facts: Record<number, Side>;
  parent: boolean;
}

export type LabelChoice = 'add' | 'replace' | 'skip';

export interface Choices {
  scope: string;
  fields: Record<string, FieldChoice>;
  categories: Record<string, CategoryChoice>;
  entities: Record<string, EntityChoice>;
  labels: Record<number, LabelChoice>;
  offRelations: ReadonlySet<number>;
}

function scopeIs(scope: ScopeInfo, value: string): boolean {
  return scope.kind === 'team' ? scope.id === value : scope.kind === value;
}

export function requestOf(scope: ScopeInfo): ScopeRequest {
  if (scope.kind === 'team') return { kind: 'team', team_id: scope.id ?? '' };
  if (scope.kind === 'canvas') return { kind: 'canvas', canvas_id: scope.id ?? '' };
  if (scope.kind === 'case') return { kind: 'case', case_id: scope.id ?? '' };
  return { kind: scope.kind };
}

export function usableFields(fields: Field[], scope: string): Field[] {
  return fields.filter((field) => field.scope.kind === 'global' || scopeIs(field.scope, scope));
}

export function canEditField(field: Field, me: Me): boolean {
  return field.scope.kind !== 'global' || (me.registry_curator ?? false);
}

function fieldByKey(fields: Field[], scope: string, key: string): Field | null {
  const usable = usableFields(fields, scope).filter((field) => field.key === key);
  return usable.find((field) => field.scope.kind !== 'global') ?? usable[0] ?? null;
}

export function valuesOf(file: ExchangeFile, key: string): string[] {
  return [...new Set(file.entities.flatMap((entity) => entity.facts.filter((fact) => fact.field === key).map((fact) => fact.value)))];
}

export function kindsOf(file: ExchangeFile, key: string): EntityKind[] {
  return [...new Set(file.entities.filter((entity) => entity.facts.some((fact) => fact.field === key)).map((entity) => entity.kind))];
}

export function repeats(file: ExchangeFile, key: string): boolean {
  return file.entities.some((entity) => entity.facts.filter((fact) => fact.field === key).length > 1);
}

export function missingOptions(file: ExchangeFile, source: FileField, target: Field): string[] {
  if (target.kind !== 'enum') return [];
  return valuesOf(file, source.key).filter((value) => !target.options.includes(value));
}

export function pointAt(choice: FieldChoice, file: ExchangeFile, source: FileField, target: Field | null, me: Me): FieldChoice {
  if (!target) return { ...choice, action: 'use', target: '', values: {}, allowMultiple: false, widen: false };
  const editable = canEditField(target, me);
  const kinds = kindsOf(file, source.key);
  return {
    ...choice,
    action: 'use',
    target: target.key,
    values: Object.fromEntries(missingOptions(file, source, target).map((value) => {
      const close = target.options.find((option) => option.toLowerCase() === value.toLowerCase());
      return [value, close ?? (editable ? ADD_OPTION : DROP_VALUE)];
    })),
    allowMultiple: editable && !target.multiple && repeats(file, source.key),
    widen: editable && target.applies_to.length > 0 && kinds.some((kind) => !target.applies_to.includes(kind)),
  };
}

export function defaultFields(file: ExchangeFile, current: Current, scope: string, me: Me): Record<string, FieldChoice> {
  return Object.fromEntries(file.fields.map((field) => {
    const same = fieldByKey(current.fields, scope, field.key);
    const choice: FieldChoice = {
      action: same ? 'use' : field.described && scope !== 'canvas' && scope !== 'case' ? 'create' : 'loose',
      target: same?.key ?? '',
      key: field.key,
      label: field.label,
      kind: field.kind,
      options: field.options.join(', '),
      multiple: field.multiple,
      sensitive: field.sensitive,
      appliesTo: field.applies_to,
      values: {},
      allowMultiple: false,
      widen: false,
    };
    return [field.key, same ? pointAt(choice, file, field, same, me) : choice];
  }));
}

export function defaultCategories(file: ExchangeFile, current: Current, curator: boolean): Record<string, CategoryChoice> {
  return Object.fromEntries(file.categories.map((category) => {
    const same = current.categories.find((item) => item.slug === category.slug)
      ?? current.categories.find((item) => item.name.toLowerCase() === category.name.toLowerCase());
    const choice: CategoryChoice = {
      action: same ? 'use' : curator ? 'create' : 'skip',
      target: same?.slug ?? '',
      slug: category.slug,
      name: category.name,
      parent: category.parent ?? '',
      risk: category.default_risk,
      takeRisk: false,
    };
    return [category.slug, choice];
  }));
}

function empty(value: unknown): boolean {
  return value === null || value === undefined || value === '';
}

export function entityChoice(entity: FileEntity, target: Entity | null): EntityChoice {
  const sides: EntityChoice['sides'] = {};
  if (target) {
    for (const property of PROPERTIES) {
      if (empty(target[property]) && !empty(entity[property])) sides[property] = 'theirs';
    }
  }
  return {
    action: target ? 'merge' : 'create',
    target: target?.id ?? '',
    sides,
    offAliases: new Set(),
    offCategories: new Set(),
    offAddresses: new Set(),
    offFacts: new Set(),
    moves: {},
    facts: {},
    parent: target === null || target.parent === null,
  };
}

export function defaultEntities(file: ExchangeFile, current: Current, matches: Map<string, string>): Record<string, EntityChoice> {
  const byId = new Map(current.entities.map((entity) => [entity.id, entity] as const));
  return Object.fromEntries(file.entities.map((entity) => {
    const id = matches.get(entity.ref);
    const target = id ? current.details.get(id)?.entity ?? byId.get(id) ?? null : null;
    return [entity.ref, entityChoice(entity, target)];
  }));
}

export interface LabelState {
  state: 'new' | 'same' | 'conflict';
  mine: UserLabel | null;
}

export function labelStates(file: ExchangeFile, current: Current, scope: string): LabelState[] {
  const byAddress = new Map<string, UserLabel[]>();
  for (const label of current.labels) {
    if (!label.writable || !(label.owner.kind === 'team' ? label.owner.id === scope : label.owner.kind === scope)) continue;
    const key = addressKey(label.chain_id, label.address.toLowerCase());
    byAddress.set(key, [...(byAddress.get(key) ?? []), label]);
  }
  return file.labels.map((label) => {
    const own = byAddress.get(addressKey(label.chain, label.address)) ?? [];
    const same = own.find((item) => item.value.toLowerCase() === label.value.toLowerCase());
    if (same) return { state: 'same', mine: same };
    return own.length > 0 ? { state: 'conflict', mine: own[0] } : { state: 'new', mine: null };
  });
}

export function labelChoice(choices: Choices, index: number, state: LabelState): LabelChoice {
  return choices.labels[index] ?? (state.state === 'new' ? 'add' : 'skip');
}

export interface FactPlan {
  index: number;
  fact: FileFact;
  field: string;
  value: string;
  label: string;
  state: 'new' | 'same' | 'conflict' | 'skipped';
  mine: Fact | null;
}

function targetField(choice: FieldChoice | undefined, current: Current, scope: string): { key: string; label: string; multiple: boolean } | null {
  if (!choice || choice.action === 'skip') return null;
  if (choice.action === 'create') return { key: choice.key, label: choice.label, multiple: choice.multiple };
  if (choice.action === 'loose') return { key: choice.key, label: choice.key, multiple: true };
  const field = fieldByKey(current.fields, scope, choice.target);
  return field ? { key: field.key, label: field.label, multiple: field.multiple || choice.allowMultiple } : null;
}

export function factPlans(entity: FileEntity, detail: EntityDetail | null, choices: Choices, current: Current): FactPlan[] {
  const taken = new Map<string, string>();
  return entity.facts.map((fact, index) => {
    const choice = choices.fields[fact.field];
    const field = targetField(choice, current, choices.scope);
    const mapped = choice?.action === 'use' ? choice.values[fact.value] ?? fact.value : fact.value;
    const value = mapped === ADD_OPTION ? fact.value : mapped;
    if (!field || mapped === DROP_VALUE) {
      return { index, fact, field: fact.field, value: fact.value, label: fact.field, state: 'skipped', mine: null };
    }
    const own = (detail?.facts ?? []).filter((item) => item.field === field.key);
    const same = own.find((item) => item.value !== null && item.value.toLowerCase() === value.toLowerCase());
    const base = { index, fact, field: field.key, value, label: field.label };
    if (same) return { ...base, state: 'same', mine: same };
    if (!field.multiple) {
      if (own.length > 0) return { ...base, state: 'conflict', mine: own[0] };
      if (taken.has(field.key)) return { ...base, state: 'skipped', mine: null };
      if (!choices.entities[entity.ref]?.offFacts.has(index)) taken.set(field.key, value);
    }
    return { ...base, state: 'new', mine: null };
  });
}

export interface AddressPlan {
  key: string;
  item: FileAddress;
  state: 'new' | 'same' | 'conflict';
  others: Holder[];
}

export function addressPlans(entity: FileEntity, choice: EntityChoice, current: Current): AddressPlan[] {
  return entity.addresses.map((item) => {
    const key = addressKey(item.chain, item.address);
    const holders = current.holders.get(key) ?? [];
    const others = holders.filter((holder) => choice.action !== 'merge' || holder.id !== choice.target);
    const same = choice.action === 'merge' && others.length < holders.length;
    return { key, item, others, state: same ? 'same' : others.length > 0 ? 'conflict' : 'new' };
  });
}

export function categorySlug(slug: string, choices: Choices): string | null {
  const choice = choices.categories[slug];
  if (!choice || choice.action === 'skip') return null;
  return choice.action === 'create' ? choice.slug : choice.target || null;
}

export interface PropertyPlan {
  property: Property;
  mine: string | null;
  theirs: string;
  side: Side;
}

export function propertyPlans(entity: FileEntity, target: Entity, choice: EntityChoice): PropertyPlan[] {
  return PROPERTIES.flatMap((property) => {
    const theirs = entity[property];
    const mine = target[property];
    if (empty(theirs) || theirs === mine) return [];
    return [{ property, mine: mine || null, theirs: String(theirs), side: choice.sides[property] ?? 'mine' }];
  });
}

export interface EntityPlan {
  target: Entity | null;
  writable: boolean;
  properties: PropertyPlan[];
  aliases: string[];
  categories: string[];
  addresses: AddressPlan[];
  facts: FactPlan[];
  conflicts: number;
  additions: number;
}

export function entityPlan(entity: FileEntity, choices: Choices, current: Current): EntityPlan {
  const choice = choices.entities[entity.ref];
  const detail = choice.action === 'merge' ? current.details.get(choice.target) ?? null : null;
  const target = detail?.entity ?? null;
  const properties = target ? propertyPlans(entity, target, choice) : [];
  const known = new Set(target ? [target.name, ...target.aliases].map((name) => name.toLowerCase()) : []);
  const aliases = entity.aliases.filter((alias) => !known.has(alias.toLowerCase()));
  const own = new Set(target?.categories.map((category) => category.slug) ?? []);
  const categories = [...new Set(entity.categories.map((slug) => categorySlug(slug, choices)))]
    .filter((slug): slug is string => slug !== null && !own.has(slug));
  const addresses = addressPlans(entity, choice, current);
  const facts = factPlans(entity, detail, choices, current);
  return {
    target,
    writable: detail === null || detail.access === 'write',
    properties,
    aliases,
    categories,
    addresses,
    facts,
    conflicts: properties.filter((item) => item.mine !== null).length
      + addresses.filter((item) => item.state === 'conflict').length
      + facts.filter((item) => item.state === 'conflict').length,
    additions: aliases.length + categories.length
      + properties.filter((item) => item.mine === null).length
      + addresses.filter((item) => item.state === 'new').length
      + facts.filter((item) => item.state === 'new').length,
  };
}

export interface Problem {
  where: string;
  message: string;
}

export interface Outcome {
  fields: number;
  categories: number;
  created: number;
  merged: number;
  addresses: number;
  facts: number;
  relations: number;
  labels: number;
  problems: Problem[];
  stopped: boolean;
}

export interface Progress {
  done: number;
  total: number;
  step: 'schema' | 'entities' | 'relations' | 'labels';
}

function because(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

function carried(source: Provenance, title: string): ProvenanceRequest {
  const origin = `imported${title ? ` from “${title}”` : ''}, original source ${source.source_kind}${source.source_name ? `: ${source.source_name}` : ''}`;
  const tail = source.evidence ? `; ${origin}` : origin;
  const room = Math.max(0, MAX_EVIDENCE - [...tail].length);
  return {
    method: source.method,
    source_name: source.source_name || undefined,
    confidence: source.confidence,
    evidence: [...source.evidence].slice(0, room).join('') + tail,
  };
}

function split(options: string): string[] {
  return [...new Set(options.split(',').map((option) => option.trim()).filter(Boolean))];
}

export async function applyImport(
  file: ExchangeFile,
  current: Current,
  choices: Choices,
  scope: ScopeRequest,
  onProgress: (progress: Progress) => void,
  stopped: () => boolean,
): Promise<Outcome> {
  const out: Outcome = { fields: 0, categories: 0, created: 0, merged: 0, addresses: 0, facts: 0, relations: 0, labels: 0, problems: [], stopped: false };
  const problem = (where: string, cause: unknown) => { out.problems.push({ where, message: because(cause) }); };
  const attempt = async (where: string, run: () => Promise<unknown>): Promise<boolean> => {
    try {
      await run();
      return true;
    } catch (cause) {
      problem(where, cause);
      return false;
    }
  };
  const release = holdRegistryChanges();
  try {
    await applySchema(file, current, choices, scope, out, attempt, onProgress);

    const ids = new Map<string, { id: string; scope: ScopeRequest }>();
    const failed = new Set(out.problems.map((item) => item.where));
    const failedFields = new Set(file.fields.filter((field) => choices.fields[field.key].action === 'create' && failed.has(`field ${field.key}`)).map((field) => field.key));
    const failedCategories = new Set(Object.values(choices.categories).filter((item) => item.action === 'create' && failed.has(`category ${item.slug.trim()}`)).map((item) => item.slug));
    const active = file.entities.filter((entity) => choices.entities[entity.ref]?.action !== 'skip');
    let done = 0;
    await pooled(active, 3, async (entity) => {
      if (stopped()) return;
      await applyEntity(entity, failedFields, failedCategories);
      done += 1;
      onProgress({ done, total: active.length, step: 'entities' });
    });

    for (const entity of active) {
      if (stopped()) break;
      const child = ids.get(entity.ref);
      const parent = entity.parent ? ids.get(entity.parent) : undefined;
      if (!child || !parent || child.id === parent.id || !choices.entities[entity.ref].parent) continue;
      if (current.details.get(child.id)?.entity.parent?.id === parent.id) continue;
      await attempt(`${entity.name}: parent`, () => registryApi.updateEntity(child.id, { parent_id: parent.id }));
    }

    const relations = file.relations.filter((_, index) => !choices.offRelations.has(index));
    for (const [index, relation] of relations.entries()) {
      if (stopped()) break;
      onProgress({ done: index, total: relations.length, step: 'relations' });
      const from = ids.get(relation.from);
      const to = ids.get(relation.to);
      if (!from || !to || from.id === to.id) continue;
      const held = current.details.get(from.id)?.relations.some((item) => item.from.id === from.id && item.to.id === to.id && item.kind === relation.kind);
      if (held) continue;
      if (await attempt(`relation ${relation.kind}`, () => registryApi.addRelation(from.id, {
        scope: from.scope, to_entity_id: to.id, kind: relation.kind, ...carried(relation.provenance, file.title),
      }))) out.relations += 1;
    }

    const states = labelStates(file, current, choices.scope);
    const labels = file.labels.map((label, index) => ({ label, state: states[index], choice: labelChoice(choices, index, states[index]) }))
      .filter((item) => item.choice !== 'skip' && item.state.state !== 'same');
    let labelled = 0;
    await pooled(labels, 4, async ({ label, state, choice }) => {
      if (stopped()) return;
      const ok = await attempt(`label ${label.value}`, () => (choice === 'replace' && state.mine
        ? labelApi.update(state.mine.id, label.value, label.note, undefined, label.source)
        : labelApi.create(label.chain, label.address, label.value, label.note, scope, [], label.source)));
      if (ok) out.labels += 1;
      labelled += 1;
      onProgress({ done: labelled, total: labels.length, step: 'labels' });
    });
    out.stopped = stopped();
    return out;

    async function applyEntity(entity: FileEntity, badFields: Set<string>, badCategories: Set<string>): Promise<void> {
      const choice = choices.entities[entity.ref];
      const plan = entityPlan(entity, choices, current);
      const aliases = plan.aliases.filter((alias) => !choice.offAliases.has(alias));
      const categories = plan.categories.filter((slug) => !choice.offCategories.has(slug) && !badCategories.has(slug));
      let id: string;
      let within = scope;
      if (choice.action === 'merge') {
        if (!plan.target) {
          problem(entity.name, 'the chosen entity could not be loaded');
          return;
        }
        id = plan.target.id;
        if (plan.writable) {
          within = requestOf(plan.target.scope);
          const change: EntityPatch = {};
          for (const item of plan.properties) {
            if (item.side === 'theirs') Object.assign(change, { [item.property]: entity[item.property] });
          }
          if (aliases.length > 0) change.aliases = [...plan.target.aliases, ...aliases].slice(0, MAX_ALIASES);
          if (categories.length > 0) change.categories = [...plan.target.categories.map((category) => category.slug), ...categories].slice(0, MAX_CATEGORIES);
          if (Object.keys(change).length > 0) await attempt(entity.name, () => registryApi.updateEntity(id, change));
        } else if (plan.target.scope.kind !== 'global') {
          problem(entity.name, 'you only view this entity');
          return;
        }
        out.merged += 1;
      } else {
        try {
          const created = await registryApi.createEntity({
            scope,
            kind: entity.kind,
            name: entity.name,
            aliases: aliases.slice(0, MAX_ALIASES),
            categories: categories.slice(0, MAX_CATEGORIES),
            jurisdiction: entity.jurisdiction,
            website: entity.website,
            description: entity.description,
            risk_override: entity.risk_override,
          });
          id = created.id;
          out.created += 1;
        } catch (cause) {
          problem(entity.name, cause);
          return;
        }
      }
      ids.set(entity.ref, { id, scope: within });

      const batches = new Map<string, { provenance: ProvenanceRequest; items: AddressPlan[] }>();
      for (const item of plan.addresses) {
        if (item.state === 'same' || choice.offAddresses.has(item.key)) continue;
        if (item.state === 'conflict' && (choice.moves[item.key] ?? 'skip') === 'skip') continue;
        const from = carried(item.item.provenance, file.title);
        if (item.item.valid_from || item.item.valid_to) {
          const ok = await attempt(`${entity.name}: ${item.item.address}`, () => registryApi.attribute({
            scope: within,
            target: { type: 'address', chain: item.item.chain, address: item.item.address },
            entity_id: id,
            role: item.item.role,
            valid_from: item.item.valid_from,
            valid_to: item.item.valid_to,
            ...from,
          }));
          if (ok) await attributed(item);
          continue;
        }
        const key = JSON.stringify(from);
        const batch = batches.get(key) ?? { provenance: from, items: [] };
        batch.items.push(item);
        batches.set(key, batch);
      }
      for (const { provenance, items } of batches.values()) {
        for (let at = 0; at < items.length; at += 500) {
          const part = items.slice(at, at + 500);
          await attempt(`${entity.name}: addresses`, async () => {
            const result = await registryApi.addEntityAddresses(id, {
              scope: within,
              addresses: part.map(({ item }) => ({ chain: item.chain, address: item.address, role: item.role })),
              provenance,
            });
            const failed = new Set(result.failed.map((item) => addressKey(item.chain_id, item.address.toLowerCase())));
            for (const item of result.failed) problem(`${entity.name}: ${item.address}`, item.error);
            for (const item of part) if (!failed.has(item.key)) await attributed(item);
          });
        }
      }

      async function attributed(item: AddressPlan): Promise<void> {
        out.addresses += 1;
        if (item.state !== 'conflict' || choice.moves[item.key] !== 'move') return;
        for (const holder of item.others) {
          for (const attribution of holder.attributions) {
            await attempt(`${holder.name}: ${item.item.address}`, () => registryApi.retireAttribution(attribution, `moved to ${entity.name} on import`));
          }
        }
      }

      for (const item of plan.facts) {
        if (item.state === 'same' || item.state === 'skipped' || choice.offFacts.has(item.index)) continue;
        const where = `${entity.name}: ${item.label}`;
        if (badFields.has(item.fact.field)) {
          problem(where, 'its field was not created');
          continue;
        }
        const add = () => registryApi.addFact(id, {
          scope: within, field: item.field, value: item.value, observed_at: item.fact.observed_at, ...carried(item.fact.provenance, file.title),
        });
        if (item.state === 'conflict') {
          const mine = item.mine;
          if (choice.facts[item.index] !== 'theirs' || !mine || mine.value === null) continue;
          const old = mine.value;
          const retired = await attempt(where, () => registryApi.retireFact(id, mine.id));
          if (!retired) continue;
          if (await attempt(where, add)) out.facts += 1;
          else {
            await attempt(`${where}, putting the old value back`, () => registryApi.addFact(id, {
              scope: requestOf(mine.scope), field: mine.field, value: old, observed_at: mine.observed_at,
              method: mine.provenance.method, source_name: mine.provenance.source_name, confidence: mine.provenance.confidence, evidence: mine.provenance.evidence,
            }));
          }
          continue;
        }
        if (await attempt(where, add)) out.facts += 1;
      }
    }
  } finally {
    release();
  }
}

async function applySchema(
  file: ExchangeFile,
  current: Current,
  choices: Choices,
  scope: ScopeRequest,
  out: Outcome,
  attempt: (where: string, run: () => Promise<unknown>) => Promise<boolean>,
  onProgress: (progress: Progress) => void,
): Promise<void> {
  const total = file.fields.length + file.categories.length;
  let done = 0;
  for (const source of file.fields) {
    onProgress({ done, total, step: 'schema' });
    done += 1;
    const choice = choices.fields[source.key];
    if (choice.action === 'create') {
      if (await attempt(`field ${source.key}`, () => registryApi.createField({
        scope,
        key: choice.key.trim(),
        label: choice.label.trim(),
        kind: choice.kind,
        applies_to: choice.appliesTo,
        multiple: choice.multiple,
        sensitive: choice.sensitive,
        options: choice.kind === 'enum' ? split(choice.options) : [],
        position: 100,
      }))) out.fields += 1;
      continue;
    }
    if (choice.action !== 'use') continue;
    const target = fieldByKey(current.fields, choices.scope, choice.target);
    if (!target) continue;
    const added = missingOptions(file, source, target).filter((value) => choice.values[value] === ADD_OPTION);
    const kinds = kindsOf(file, source.key);
    const change = {
      ...(added.length > 0 ? { options: [...target.options, ...added] } : {}),
      ...(choice.allowMultiple && !target.multiple ? { multiple: true } : {}),
      ...(choice.widen && target.applies_to.length > 0 ? { applies_to: [...new Set([...target.applies_to, ...kinds])] } : {}),
    };
    if (Object.keys(change).length > 0 && await attempt(`field ${source.key}`, () => registryApi.updateField(target.id, change))) out.fields += 1;
  }

  const idBySlug = new Map(current.categories.map((category) => [category.slug, category.id] as const));
  let waiting: FileCategory[] = [];
  for (const category of file.categories) {
    const choice = choices.categories[category.slug];
    if (choice.action === 'create') waiting.push(category);
    if (choice.action === 'use' && choice.takeRisk) {
      const id = idBySlug.get(choice.target);
      if (id && await attempt(`category ${choice.target}`, () => registryApi.updateCategory(id, { default_risk: choice.risk }))) out.categories += 1;
    }
  }
  while (waiting.length > 0) {
    const pending = new Set(waiting.map((category) => choices.categories[category.slug].slug));
    const ready = waiting.filter((category) => !pending.has(parentSlug(category)) || parentSlug(category) === choices.categories[category.slug].slug);
    const batch = ready.length > 0 ? ready : waiting;
    for (const category of batch) {
      onProgress({ done, total, step: 'schema' });
      done += 1;
      const choice = choices.categories[category.slug];
      const slug = choice.slug.trim();
      if (await attempt(`category ${slug}`, async () => {
        const created = await registryApi.createCategory({
          slug, name: choice.name.trim(), parent_id: idBySlug.get(parentSlug(category)) ?? null, default_risk: choice.risk,
        });
        idBySlug.set(created.slug, created.id);
      })) out.categories += 1;
    }
    waiting = waiting.filter((category) => !batch.includes(category));
  }

  function parentSlug(category: FileCategory): string {
    const parent = choices.categories[category.slug].parent;
    return choices.categories[parent] ? categorySlug(parent, choices) ?? '' : parent;
  }
}
