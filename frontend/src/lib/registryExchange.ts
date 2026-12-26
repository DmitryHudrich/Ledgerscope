import { labelApi, type LabelSource, type LabelSourceKind, type UserLabel } from '../api/account';
import {
  ENTITY_KINDS,
  FIELD_KINDS,
  METHODS,
  RELATION_KINDS,
  RISKS,
  ROLES,
  flattenCategories,
  registryApi,
  type AddressRole,
  type Attribution,
  type Category,
  type Entity,
  type EntityDetail,
  type EntityKind,
  type Field,
  type FieldKind,
  type Provenance,
  type RelationKind,
  type Risk,
  type SourceKind,
} from '../api/registry';
import { parseAddressInput, toTronBase58 } from './chain';

export const EXCHANGE_KIND = 'ledgerscope.registry';
export const EXCHANGE_VERSION = 1;
export const MAX_FILE_BYTES = 64 * 1024 * 1024;

const TRON_CHAINS = new Set([728_126_428, 3_448_148_188, 2_494_104_990]);
const SOURCE_KINDS: SourceKind[] = ['heuristic', 'provider', 'user', 'agent'];

export interface FileField {
  key: string;
  label: string;
  kind: FieldKind;
  applies_to: EntityKind[];
  multiple: boolean;
  sensitive: boolean;
  options: string[];
  described: boolean;
}

export interface FileCategory {
  slug: string;
  name: string;
  parent: string | null;
  default_risk: Risk;
  described: boolean;
}

export interface FileAddress {
  chain: number;
  address: string;
  role: AddressRole;
  provenance: Provenance;
  valid_from: string | null;
  valid_to: string | null;
}

export interface FileFact {
  field: string;
  value: string;
  observed_at: string | null;
  provenance: Provenance;
}

export interface FileEntity {
  ref: string;
  kind: EntityKind;
  name: string;
  aliases: string[];
  parent: string | null;
  categories: string[];
  jurisdiction: string | null;
  website: string | null;
  description: string;
  risk_override: Risk | null;
  addresses: FileAddress[];
  facts: FileFact[];
}

export interface FileRelation {
  from: string;
  to: string;
  kind: RelationKind;
  provenance: Provenance;
}

export interface FileLabel {
  chain: number;
  address: string;
  value: string;
  note: string;
  source: LabelSource;
}

export interface ExchangeFile {
  title: string;
  exportedAt: string | null;
  fields: FileField[];
  categories: FileCategory[];
  entities: FileEntity[];
  relations: FileRelation[];
  labels: FileLabel[];
  dropped: string[];
}

type Raw = Record<string, unknown>;

function record(value: unknown): Raw | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Raw) : null;
}

function records(value: unknown): Raw[] {
  return Array.isArray(value) ? value.map(record).filter((item): item is Raw => item !== null) : [];
}

function text(value: unknown): string {
  return typeof value === 'string' ? value.trim() : '';
}

function maybe(value: unknown): string | null {
  return text(value) || null;
}

function texts(value: unknown): string[] {
  return Array.isArray(value) ? [...new Set(value.map(text).filter(Boolean))] : [];
}

function oneOf<T extends string>(value: unknown, known: readonly T[], fallback: T): T {
  return known.includes(value as T) ? (value as T) : fallback;
}

function share(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : fallback;
}

function percentage(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.round(Math.min(100, Math.max(0, value))) : 50;
}

function provenance(value: unknown): Provenance {
  const raw = record(value) ?? {};
  return {
    method: oneOf(raw.method, METHODS, 'manual'),
    source_kind: oneOf(raw.source_kind, SOURCE_KINDS, 'user'),
    source_name: text(raw.source_name),
    confidence: share(raw.confidence, 0.5),
    evidence: text(raw.evidence),
  };
}

export function parseExchange(raw: string): ExchangeFile {
  let root: Raw | null;
  try {
    root = record(JSON.parse(raw));
  } catch {
    throw new Error('This is not a JSON file.');
  }
  if (!root || root.kind !== EXCHANGE_KIND) throw new Error('This is not a Ledgerscope registry file.');
  if (root.version !== EXCHANGE_VERSION) throw new Error('The file was made by another version of Ledgerscope, this one cannot read it.');

  const dropped: string[] = [];
  const fields = new Map<string, FileField>();
  for (const item of records(root.fields)) {
    const key = text(item.key);
    if (!key || fields.has(key)) continue;
    fields.set(key, {
      key,
      label: text(item.label) || key,
      kind: oneOf(item.kind, FIELD_KINDS, 'text'),
      applies_to: texts(item.applies_to).filter((kind): kind is EntityKind => ENTITY_KINDS.includes(kind as EntityKind)),
      multiple: item.multiple === true,
      sensitive: item.sensitive === true,
      options: texts(item.options),
      described: true,
    });
  }
  const categories = new Map<string, FileCategory>();
  for (const item of records(root.categories)) {
    const slug = text(item.slug);
    if (!slug || categories.has(slug)) continue;
    categories.set(slug, {
      slug,
      name: text(item.name) || slug,
      parent: maybe(item.parent),
      default_risk: oneOf(item.default_risk, RISKS, 'none'),
      described: true,
    });
  }

  const entities: FileEntity[] = [];
  const refs = new Set<string>();
  records(root.entities).forEach((item, index) => {
    const name = text(item.name);
    if (!name) {
      dropped.push(`entity #${index + 1}: no name`);
      return;
    }
    let ref = text(item.ref) || `entity-${index + 1}`;
    if (refs.has(ref)) {
      dropped.push(`${name}: the ref ${ref} is taken by another entity`);
      ref = `${ref}#${index + 1}`;
    }
    refs.add(ref);
    const addresses = new Map<string, FileAddress>();
    for (const entry of records(item.addresses)) {
      const chain = Number(entry.chain);
      const address = parseAddressInput(text(entry.address));
      if (!Number.isSafeInteger(chain) || chain <= 0 || !address) {
        dropped.push(`${name}: ${text(entry.address) || 'address'}`);
        continue;
      }
      const key = `${chain}:${address}`;
      if (addresses.has(key)) continue;
      addresses.set(key, {
        chain,
        address,
        role: oneOf(entry.role, ROLES, 'unknown'),
        provenance: provenance(entry.provenance),
        valid_from: maybe(entry.valid_from),
        valid_to: maybe(entry.valid_to),
      });
    }
    const facts = records(item.facts).flatMap((entry): FileFact[] => {
      const field = text(entry.field);
      const value = text(entry.value);
      if (!field || !value) return [];
      if (!fields.has(field)) {
        fields.set(field, { key: field, label: field, kind: 'text', applies_to: [], multiple: true, sensitive: false, options: [], described: false });
      }
      return [{ field, value, observed_at: maybe(entry.observed_at), provenance: provenance(entry.provenance) }];
    });
    const slugs = texts(item.categories);
    for (const slug of slugs) {
      if (!categories.has(slug)) categories.set(slug, { slug, name: slug, parent: null, default_risk: 'none', described: false });
    }
    entities.push({
      ref,
      kind: oneOf(item.kind, ENTITY_KINDS, 'unknown_actor'),
      name,
      aliases: texts(item.aliases),
      parent: maybe(item.parent),
      categories: slugs,
      jurisdiction: maybe(item.jurisdiction),
      website: maybe(item.website),
      description: text(item.description),
      risk_override: RISKS.includes(item.risk_override as Risk) ? (item.risk_override as Risk) : null,
      addresses: [...addresses.values()],
      facts,
    });
  });

  const relations = records(root.relations).flatMap((item): FileRelation[] => {
    const from = text(item.from);
    const to = text(item.to);
    if (!refs.has(from) || !refs.has(to) || from === to || !RELATION_KINDS.includes(item.kind as RelationKind)) {
      dropped.push(`relation ${from || '?'} → ${to || '?'}`);
      return [];
    }
    return [{ from, to, kind: item.kind as RelationKind, provenance: provenance(item.provenance) }];
  });

  const labels = new Map<string, FileLabel>();
  for (const item of records(root.labels)) {
    const chain = Number(item.chain);
    const address = parseAddressInput(text(item.address));
    const value = text(item.value);
    if (!Number.isSafeInteger(chain) || chain <= 0 || !address || !value) {
      dropped.push(`label ${value || text(item.address) || '?'}`);
      continue;
    }
    const source = record(item.source) ?? {};
    labels.set(`${chain}:${address}:${value.toLowerCase()}`, {
      chain,
      address,
      value,
      note: text(item.note),
      source: {
        kind: oneOf<LabelSourceKind>(source.kind, SOURCE_KINDS, 'user'),
        name: text(source.name),
        reference: text(source.reference),
        confidence: percentage(source.confidence),
        evidence: text(source.evidence),
      },
    });
  }

  return {
    title: text(root.title),
    exportedAt: maybe(root.exported_at),
    fields: [...fields.values()],
    categories: [...categories.values()],
    entities,
    relations,
    labels: [...labels.values()],
    dropped,
  };
}

export async function pooled<T, R>(items: readonly T[], width: number, run: (item: T, index: number) => Promise<R>): Promise<R[]> {
  const out = new Array<R>(items.length);
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(width, items.length) }, async () => {
    while (next < items.length) {
      const index = next;
      next += 1;
      out[index] = await run(items[index], index);
    }
  }));
  return out;
}

export async function allEntities(): Promise<Entity[]> {
  const out: Entity[] = [];
  let cursor: string | null = null;
  do {
    const page: { items: Entity[]; next_cursor: string | null } = await registryApi.entities({ cursor, limit: 200 });
    out.push(...page.items);
    cursor = page.next_cursor;
  } while (cursor);
  return out;
}

async function allAttributions(id: string): Promise<Attribution[]> {
  const out: Attribution[] = [];
  let cursor: string | null = null;
  do {
    const page: { items: Attribution[]; next_cursor: string | null } = await registryApi.entityAttributions(id, cursor);
    out.push(...page.items);
    cursor = page.next_cursor;
  } while (cursor);
  return out;
}

function written(chain: number, address: string): string {
  const id = parseAddressInput(address) ?? address;
  return TRON_CHAINS.has(chain) ? toTronBase58(id) : id;
}

export interface ExportRequest {
  title: string;
  entities: string[];
  labels: UserLabel[];
  sensitive: boolean;
}

export interface ExportResult {
  document: Record<string, unknown>;
  hiddenFacts: number;
  clusters: number;
}

export async function buildExport(request: ExportRequest, onProgress: (done: number, total: number) => void): Promise<ExportResult> {
  const [fields, tree] = await Promise.all([registryApi.fields(), registryApi.categories()]);
  let done = 0;
  const loaded = await pooled(request.entities, 6, async (id) => {
    const [detail, attributions] = await Promise.all([registryApi.entity(id), allAttributions(id)]);
    done += 1;
    onProgress(done, request.entities.length);
    return { detail, attributions };
  });
  const chosen = new Set(request.entities);
  const secret = new Set(fields.filter((field) => field.sensitive).map((field) => field.key));
  const known = new Set(fields.map((field) => field.key));
  const usedFields = new Set<string>();
  const usedCategories = new Set<string>();
  const relations = new Map<string, unknown>();
  let hiddenFacts = 0;
  let clusters = 0;

  const entities = loaded.map(({ detail, attributions }) => {
    const { entity } = detail;
    for (const category of entity.categories) usedCategories.add(category.slug);
    for (const relation of detail.relations) {
      if (!chosen.has(relation.from.id) || !chosen.has(relation.to.id)) continue;
      relations.set(relation.id, { from: relation.from.id, to: relation.to.id, kind: relation.kind, provenance: relation.provenance });
    }
    const facts = detail.facts.flatMap((fact) => {
      if (fact.value === null || (!request.sensitive && (secret.has(fact.field) || !known.has(fact.field)))) {
        hiddenFacts += 1;
        return [];
      }
      usedFields.add(fact.field);
      return [{ field: fact.field, value: fact.value, observed_at: fact.observed_at, provenance: fact.provenance }];
    });
    const addresses = attributions.flatMap((item) => {
      if (item.target.type !== 'address' || !item.target.address) {
        clusters += 1;
        return [];
      }
      return [{
        chain: item.chain_id,
        address: written(item.chain_id, item.target.address),
        role: item.role,
        provenance: item.provenance,
        valid_from: item.valid_from,
        valid_to: item.valid_to,
      }];
    });
    return {
      ref: entity.id,
      kind: entity.kind,
      name: entity.name,
      aliases: entity.aliases,
      parent: entity.parent && chosen.has(entity.parent.id) ? entity.parent.id : null,
      categories: entity.categories.map((category) => category.slug),
      jurisdiction: entity.jurisdiction,
      website: entity.website,
      description: entity.description,
      risk_override: entity.risk_override,
      addresses,
      facts,
    };
  });

  const flat = flattenCategories(tree);
  const byId = new Map(flat.map((category) => [category.id, category] as const));
  for (const slug of [...usedCategories]) {
    let current = flat.find((category) => category.slug === slug);
    while (current) {
      usedCategories.add(current.slug);
      current = current.parent_id ? byId.get(current.parent_id) : undefined;
    }
  }

  return {
    document: {
      kind: EXCHANGE_KIND,
      version: EXCHANGE_VERSION,
      title: request.title,
      exported_at: new Date().toISOString(),
      fields: fields.filter((field) => usedFields.has(field.key)).map((field) => ({
        key: field.key,
        label: field.label,
        kind: field.kind,
        applies_to: field.applies_to,
        multiple: field.multiple,
        sensitive: field.sensitive,
        options: field.options,
      })),
      categories: flat.filter((category) => usedCategories.has(category.slug)).map((category) => ({
        slug: category.slug,
        name: category.name,
        parent: category.parent_id ? byId.get(category.parent_id)?.slug ?? null : null,
        default_risk: category.default_risk,
      })),
      entities,
      relations: [...relations.values()],
      labels: request.labels.map((label) => ({
        chain: label.chain_id,
        address: written(label.chain_id, label.address),
        value: label.value,
        note: label.note,
        source: label.source,
      })),
    },
    hiddenFacts,
    clusters,
  };
}

export interface Holder {
  id: string;
  name: string;
  attributions: string[];
}

export interface Current {
  entities: Entity[];
  fields: Field[];
  categories: Array<Category & { depth: number }>;
  labels: UserLabel[];
  holders: Map<string, Holder[]>;
  details: Map<string, EntityDetail>;
}

export function addressKey(chain: number, address: string): string {
  return `${chain}:${address}`;
}

function bestMatch(entity: FileEntity, holders: Map<string, Holder[]>, names: Map<string, string>): string | null {
  const counts = new Map<string, number>();
  for (const item of entity.addresses) {
    for (const holder of holders.get(addressKey(item.chain, item.address)) ?? []) {
      counts.set(holder.id, (counts.get(holder.id) ?? 0) + 1);
    }
  }
  const [top] = [...counts].sort((a, b) => b[1] - a[1]);
  if (top) return top[0];
  for (const name of [entity.name, ...entity.aliases]) {
    const id = names.get(name.toLowerCase());
    if (id) return id;
  }
  return null;
}

export async function loadCurrent(file: ExchangeFile): Promise<{ current: Current; matches: Map<string, string> }> {
  const [entities, fields, tree, labels] = await Promise.all([
    file.entities.length > 0 ? allEntities() : Promise.resolve([]),
    registryApi.fields(),
    registryApi.categories(),
    file.labels.length > 0 ? labelApi.list() : Promise.resolve([]),
  ]);
  const wanted = new Map<string, { chain: number; address: string }>();
  for (const entity of file.entities) {
    for (const item of entity.addresses) wanted.set(addressKey(item.chain, item.address), { chain: item.chain, address: item.address });
  }
  const items = [...wanted.values()];
  const chunks: Array<typeof items> = [];
  for (let at = 0; at < items.length; at += 500) chunks.push(items.slice(at, at + 500));
  const holders = new Map<string, Holder[]>();
  for (const infos of await pooled(chunks, 3, (chunk) => registryApi.lookup(chunk))) {
    for (const info of infos) {
      const found = new Map<string, Holder>();
      for (const item of info.attributions) {
        if (!item.entity || item.path !== 'direct') continue;
        const holder = found.get(item.entity.id) ?? { id: item.entity.id, name: item.entity.name, attributions: [] };
        holder.attributions.push(item.id);
        found.set(item.entity.id, holder);
      }
      if (found.size > 0) holders.set(addressKey(info.chain_id, parseAddressInput(info.address) ?? info.address), [...found.values()]);
    }
  }
  const names = new Map<string, string>();
  for (const entity of entities) for (const alias of entity.aliases) names.set(alias.toLowerCase(), entity.id);
  for (const entity of entities) names.set(entity.name.toLowerCase(), entity.id);
  const matches = new Map<string, string>();
  for (const entity of file.entities) {
    const id = bestMatch(entity, holders, names);
    if (id) matches.set(entity.ref, id);
  }
  const details = new Map<string, EntityDetail>();
  await pooled([...new Set(matches.values())], 6, async (id) => {
    details.set(id, await registryApi.entity(id));
  });
  return { current: { entities, fields, categories: flattenCategories(tree), labels, holders, details }, matches };
}
