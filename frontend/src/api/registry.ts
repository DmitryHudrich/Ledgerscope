import { call, canvasContext, currentCanvasContext, failure } from './client';
import type { SharedTeam, UserLabel } from './account';
import { registryChanged } from '../lib/registryEvents';

export type Risk = 'none' | 'low' | 'medium' | 'high' | 'severe';
export type EntityKind = 'organization' | 'person' | 'protocol' | 'unknown_actor';
export type AddressRole = 'deposit' | 'hot_wallet' | 'cold_wallet' | 'sweeper' | 'withdrawal' | 'contract' | 'personal' | 'unknown';
export type Method = 'direct_test_tx' | 'partner' | 'law_enforcement' | 'osint' | 'sanctions_list' | 'heuristic' | 'manual';
export type FieldKind = 'text' | 'url' | 'email' | 'phone' | 'handle' | 'date' | 'country' | 'enum';
export type RelationKind = 'member_of' | 'founder_of' | 'owner_of' | 'controls' | 'alias_of' | 'same_as' | 'associated_with';
export type SourceKind = 'heuristic' | 'provider' | 'user' | 'agent';
export type KeyScope = 'read' | 'write';
export type ClaimStatus = 'pending' | 'accepted' | 'rejected';
export type AttributionPath = 'direct' | 'cluster' | 'propagation';

export type ScopeRequest =
  | { kind: 'global' }
  | { kind: 'user' }
  | { kind: 'team'; team_id: string }
  | { kind: 'canvas'; canvas_id: string }
  | { kind: 'case'; case_id: string };

export type ScopeKind = 'global' | 'user' | 'team' | 'canvas' | 'case';

export interface ScopeInfo {
  kind: ScopeKind;
  id: string | null;
}

export interface Provenance {
  method: Method;
  source_kind: SourceKind;
  source_name: string;
  confidence: number;
  evidence: string;
}

export interface ProvenanceRequest {
  method: Method;
  source_name?: string;
  confidence: number;
  evidence: string;
}

export interface EntityRef {
  id: string;
  name: string;
  kind: EntityKind;
}

export interface CategoryRef {
  id: string;
  slug: string;
  name: string;
  default_risk: Risk;
}

export interface Category extends CategoryRef {
  parent_id: string | null;
  children: Category[];
  created_at: string;
  updated_at: string;
}

export interface Entity {
  id: string;
  scope: ScopeInfo;
  shared_with: SharedTeam[];
  kind: EntityKind;
  name: string;
  aliases: string[];
  parent: EntityRef | null;
  categories: CategoryRef[];
  risk: Risk | null;
  risk_override: Risk | null;
  jurisdiction: string | null;
  website: string | null;
  description: string;
  created_by: string;
  created_at: string;
  updated_at: string;
}

export interface Fact {
  id: string;
  scope: ScopeInfo;
  field: string;
  known: boolean;
  value: string | null;
  redacted: boolean;
  provenance: Provenance;
  observed_at: string | null;
  created_by: string;
  created_at: string;
}

export interface Relation {
  id: string;
  scope: ScopeInfo;
  from: EntityRef;
  to: EntityRef;
  kind: RelationKind;
  provenance: Provenance;
  fact_ids: string[];
  valid_from: string | null;
  valid_to: string | null;
  created_by: string;
  created_at: string;
}

export interface EntityDetail {
  entity: Entity;
  children: EntityRef[];
  facts: Fact[];
  relations: Relation[];
  access: 'read' | 'write';
}

export interface Operation {
  id: string;
  scope: ScopeInfo;
  kind: string;
  reason: string;
  cluster_ids: string[];
  payload: Record<string, unknown>;
  actor_id: string;
  actor_name: string;
  source_kind: SourceKind;
  source_name: string;
  reverts: string | null;
  reverted_by: string | null;
  created_at: string;
}

export interface Attribution {
  id: string;
  scope: ScopeInfo;
  chain_id: number;
  target: { type: 'address' | 'cluster'; address: string | null; cluster_id: string | null };
  entity_id: string;
  role: AddressRole;
  provenance: Provenance;
  valid_from: string | null;
  valid_to: string | null;
  created_by: string;
  created_at: string;
  restored_from: string | null;
}

export interface Effective {
  id: string;
  entity: EntityRef | null;
  path: AttributionPath;
  derived_from: string | null;
  support: number;
  current: boolean;
  scope: ScopeInfo;
  role: AddressRole;
  method: Method;
  source_kind: SourceKind;
  source_name: string;
  confidence: number;
  evidence: string;
  valid_from: string | null;
  valid_to: string | null;
}

export interface AddressInfo {
  chain_id: number;
  address: string;
  role: AddressRole;
  cluster: { id: string; size: number; scope: ScopeInfo } | null;
  entity: (EntityRef & { parent: EntityRef | null }) | null;
  categories: CategoryRef[];
  risk: Risk | null;
  attribution: Effective | null;
  attributions: Effective[];
  labels: UserLabel[];
}

export interface Field {
  id: string;
  scope: ScopeInfo;
  key: string;
  label: string;
  kind: FieldKind;
  applies_to: EntityKind[];
  multiple: boolean;
  sensitive: boolean;
  options: string[];
  position: number;
  created_at: string;
  updated_at: string;
}

export interface Claim {
  id: string;
  scope: ScopeInfo;
  claim: { kind: 'attribution' | 'fact' | 'relation'; payload: Record<string, unknown> };
  source_kind: SourceKind;
  source_name: string;
  confidence: number;
  status: ClaimStatus;
  created_by: string;
  created_at: string;
  decided_by: string | null;
  decided_at: string | null;
  decision_note: string;
  result_id: string | null;
}

export interface ApiKey {
  id: string;
  name: string;
  scope: KeyScope;
  source_kind: SourceKind;
  created_at: string;
  last_used_at: string | null;
  revoked_at: string | null;
}

export interface Page<T> {
  items: T[];
  next_cursor: string | null;
}

export interface NewEntity {
  scope: ScopeRequest;
  kind: EntityKind;
  name: string;
  aliases?: string[];
  parent_id?: string | null;
  categories?: string[];
  jurisdiction?: string | null;
  website?: string | null;
  description?: string;
  risk_override?: Risk | null;
  share_with?: string[];
}

export interface EntityAddress {
  chain: number | string;
  address: string;
  role?: AddressRole;
}

export interface NewEntityWithAddresses extends NewEntity {
  addresses?: EntityAddress[];
  provenance?: ProvenanceRequest;
}

export type EntityPatch = Partial<Omit<NewEntity, 'scope'>>;

export interface AddressFailure {
  chain_id: number;
  address: string;
  code: string;
  error: string;
}

export interface AddressBatch {
  attributed: Attribution[];
  already: string[];
  failed: AddressFailure[];
}

export interface CreatedEntity extends Entity {
  addresses: AddressBatch;
}

export interface ExchangeAddress {
  chain: number;
  address: string;
  role?: AddressRole;
  source?: string;
}

export interface NewExchangeAddresses {
  scope: ScopeRequest;
  exchange: string;
  role?: AddressRole;
  source?: string;
  addresses: ExchangeAddress[];
}

export type ExchangeRowOutcome = 'added' | 'already' | 'conflict' | 'repeated' | 'wrong_address' | 'failed';

export interface ExchangeRow {
  chain_id: number;
  address: string;
  role: AddressRole;
  outcome: ExchangeRowOutcome;
  attribution_id: string | null;
  held_by: EntityRef[];
  message: string | null;
}

export interface ExchangeAddressesResult {
  entity: Entity | null;
  created: boolean;
  attributed: number;
  rows: ExchangeRow[];
}

export interface UnknownField {
  key: string;
  scope: ScopeInfo;
  facts: number;
  entities: number;
  retired_field: boolean;
  samples: string[];
  last_seen: string;
}

export interface NewAttribution extends ProvenanceRequest {
  scope: ScopeRequest;
  target: { type: 'address'; chain: number; address: string } | { type: 'cluster'; cluster_id: string };
  entity_id: string;
  role?: AddressRole;
  valid_from?: string | null;
  valid_to?: string | null;
}

export interface NewField {
  scope: ScopeRequest;
  key: string;
  label: string;
  kind: FieldKind;
  applies_to: EntityKind[];
  multiple: boolean;
  sensitive: boolean;
  options: string[];
  position: number;
}

export type FieldPatch = Partial<Omit<NewField, 'scope' | 'key' | 'kind'>>;

export interface GraphMember {
  address: string;
  path: AttributionPath;
  role: AddressRole;
  provenance: Provenance;
  cluster_id: string | null;
  primary: boolean;
}

export interface GraphEntity {
  entity: Entity;
  members: GraphMember[];
  facts: Fact[];
  relations: Relation[];
}

export interface EntityLink {
  from: string;
  to: string;
  kind: 'field' | 'relation';
  key: string;
  label: string;
  value: string | null;
  relation_id: string | null;
  provenance: Provenance[];
}

export interface LinkSuggestion {
  from: string;
  to: string;
  basis: string;
  label: string;
  value: string;
}

export interface LinkDismissal extends LinkSuggestion {
  id: string;
  created_at: string;
}

export interface GraphEntities {
  chain_id: number;
  entities: GraphEntity[];
  links: EntityLink[];
  suggestions: LinkSuggestion[];
  dismissed: LinkDismissal[];
  unattributed: number;
  truncated: boolean;
}

export interface InterplayTransfer {
  tx_hash: string;
  timestamp: number;
  from: string;
  to: string;
  asset: string;
  amount: string;
}

export interface PairFlow {
  from: string;
  to: string;
  asset: string;
  amount: string;
  count: number;
  first: number;
  last: number;
}

export type InterplaySignal = 'forwarder' | 'round_trip' | 'recurring' | 'layered' | 'shared_funder' | 'shared_deposit' | 'shared_gas' | 'peel_chain' | 'split_gather' | 'synchronized';

export interface InterplayFinding {
  signal: InterplaySignal;
  directed: boolean;
  from: string;
  to: string;
  via: string[];
  txs: string[];
  count: number;
  first: number;
  last: number;
  detail: string;
  confidence: number;
  source: { kind: SourceKind; name: string; version: number };
}

export interface Interplay {
  chain_id: number;
  entities: Entity[];
  pairs: PairFlow[];
  findings: InterplayFinding[];
  truncated: boolean;
}

export interface InterplayScan extends Interplay {
  transfers: number;
  graph_truncated: boolean;
  assets: Array<{ key: string; symbol: string; decimals: number | null }>;
}

export const RISKS: Risk[] = ['none', 'low', 'medium', 'high', 'severe'];
export const ENTITY_KINDS: EntityKind[] = ['organization', 'person', 'protocol', 'unknown_actor'];
export const ROLES: AddressRole[] = ['unknown', 'deposit', 'hot_wallet', 'cold_wallet', 'sweeper', 'withdrawal', 'contract', 'personal'];
export const METHODS: Method[] = ['osint', 'direct_test_tx', 'partner', 'law_enforcement', 'sanctions_list', 'heuristic', 'manual'];
export const FIELD_KINDS: FieldKind[] = ['text', 'url', 'email', 'phone', 'handle', 'date', 'country', 'enum'];
export const RELATION_KINDS: RelationKind[] = ['member_of', 'founder_of', 'owner_of', 'controls', 'alias_of', 'same_as', 'associated_with'];
export const KIND_TITLE: Record<EntityKind, string> = {
  organization: 'Organization',
  person: 'Person',
  protocol: 'Protocol',
  unknown_actor: 'Unknown actor',
};

export const RELATION_TITLE: Record<RelationKind, string> = {
  member_of: 'member of',
  founder_of: 'founder of',
  owner_of: 'owner of',
  controls: 'controls',
  alias_of: 'alias of',
  same_as: 'same as',
  associated_with: 'associated with',
};

export function humanize(value: string): string {
  const text = value.replace(/_/g, ' ');
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function scopeTitle(scope: ScopeInfo, teams: Array<{ id: string; name: string }>): string {
  if (scope.kind === 'global') return 'Global';
  if (scope.kind === 'user') return 'Only me';
  if (scope.kind === 'canvas') return 'This canvas';
  if (scope.kind === 'case') return 'This case';
  return `Team · ${teams.find((team) => team.id === scope.id)?.name ?? 'team'}`;
}

export function scopeRequest(value: string): ScopeRequest {
  if (value === 'global') return { kind: 'global' };
  if (value === 'user') return { kind: 'user' };
  if (value === 'canvas') {
    const canvas = canvasContext();
    if (!canvas) throw new Error('Open a saved canvas to keep things on it.');
    return { kind: 'canvas', canvas_id: canvas };
  }
  if (value === 'case') {
    const caseId = currentCanvasContext()?.caseId;
    if (!caseId) throw new Error('Open a canvas of the case to keep things in the case.');
    return { kind: 'case', case_id: caseId };
  }
  return { kind: 'team', team_id: value };
}

export function flattenCategories(tree: Category[], depth = 0): Array<Category & { depth: number }> {
  return tree.flatMap((category) => [{ ...category, depth }, ...flattenCategories(category.children, depth + 1)]);
}

const JSON_HEADERS = { 'content-type': 'application/json' };
const READ_ONLY_POSTS = new Set(['/addresses/lookup', '/graph/entities', '/graph/entities/interplay']);

async function send<T>(path: string, method: string, body?: unknown): Promise<T> {
  const response = await call(path, {
    method,
    headers: body === undefined ? undefined : JSON_HEADERS,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) throw await failure(response);
  if (method !== 'GET' && !READ_ONLY_POSTS.has(path)) registryChanged();
  if (response.status === 204) return undefined as T;
  return (await response.json()) as T;
}

const get = <T>(path: string) => send<T>(path, 'GET');
const post = <T>(path: string, body?: unknown) => send<T>(path, 'POST', body);
const patch = <T>(path: string, body: unknown) => send<T>(path, 'PATCH', body);
const remove = <T = void>(path: string) => send<T>(path, 'DELETE');

function query(params: Record<string, string | number | undefined | null>): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined && value !== null && value !== '') search.set(key, String(value));
  }
  return search.size > 0 ? `?${search}` : '';
}

export const registryApi = {
  address: (chainId: number, address: string, at?: string) =>
    get<AddressInfo>(`/addresses/${chainId}/${encodeURIComponent(address)}${query({ at })}`),
  lookup: (items: Array<{ chain: number; address: string }>, at?: string) =>
    post<AddressInfo[]>('/addresses/lookup', { items, at }),

  entities: (filter: { search?: string; category?: string; kind?: string; cursor?: string | null; limit?: number }) =>
    get<Page<Entity>>(`/entities${query(filter)}`),
  entity: (id: string) => get<EntityDetail>(`/entities/${id}`),
  createEntity: (entity: NewEntityWithAddresses) => post<CreatedEntity>('/entities', entity),
  addEntityAddresses: (id: string, request: { scope?: ScopeRequest; addresses: EntityAddress[]; provenance?: ProvenanceRequest }) =>
    post<AddressBatch>(`/entities/${id}/addresses`, request),
  addExchangeAddresses: (request: NewExchangeAddresses) =>
    post<ExchangeAddressesResult>('/entities/exchange-addresses', request),
  updateEntity: (id: string, change: EntityPatch) => patch<Entity>(`/entities/${id}`, change),
  entityAttributions: (id: string, cursor?: string | null) =>
    get<Page<Attribution>>(`/entities/${id}/attributions${query({ cursor })}`),
  addFact: (entityId: string, fact: { scope: ScopeRequest; field: string; value: string; observed_at?: string | null } & ProvenanceRequest) =>
    post<Fact>(`/entities/${entityId}/facts`, fact),
  retireFact: (entityId: string, factId: string) => remove(`/entities/${entityId}/facts/${factId}`),
  addRelation: (entityId: string, relation: { scope: ScopeRequest; to_entity_id: string; kind: RelationKind; fact_ids?: string[] } & ProvenanceRequest) =>
    post<Relation>(`/entities/${entityId}/relations`, relation),
  retireRelation: (entityId: string, relationId: string) => remove(`/entities/${entityId}/relations/${relationId}`),

  attribute: (attribution: NewAttribution) =>
    post<{ attribution: Attribution; operation_id: string }>('/attributions', attribution),
  retireAttribution: (id: string, reason: string) =>
    remove<Operation>(`/attributions/${id}${query({ reason })}`),

  categories: () => get<Category[]>('/categories'),
  createCategory: (category: { slug: string; name: string; parent_id?: string | null; default_risk: Risk }) =>
    post<Category>('/categories', category),
  updateCategory: (id: string, change: { name?: string; parent_id?: string | null; default_risk?: Risk }) =>
    patch<Category>(`/categories/${id}`, change),
  deleteCategory: (id: string) => remove(`/categories/${id}`),

  fields: () => get<Field[]>('/identity/fields'),
  createField: (field: NewField) => post<Field>('/identity/fields', field),
  updateField: (id: string, change: FieldPatch) => patch<Field>(`/identity/fields/${id}`, change),
  retireField: (id: string) => remove(`/identity/fields/${id}`),
  unknownFields: () => get<UnknownField[]>('/identity/unknown-fields'),
  adoptUnknown: (key: string, fieldId: string) =>
    post<{ adopted: number; left: number }>(`/identity/unknown-fields/${encodeURIComponent(key)}/adopt`, { field_id: fieldId }),
  retireUnknown: (key: string) => remove<{ retired: number }>(`/identity/unknown-fields/${encodeURIComponent(key)}`),

  claims: (status?: ClaimStatus, cursor?: string | null) => get<Page<Claim>>(`/identity/claims${query({ status, cursor })}`),
  proposeRelation: (scope: ScopeRequest, relation: { from_entity: string; to_entity: string; kind: RelationKind; provenance: ProvenanceRequest }) =>
    post<Claim>('/identity/claims', { scope, claim: { kind: 'relation', payload: relation } }),
  acceptClaim: (id: string, note: string) =>
    post<Claim>(`/identity/claims/${id}/accept`, { note }),
  rejectClaim: (id: string, note: string) => post<Claim>(`/identity/claims/${id}/reject`, { note }),

  graphEntities: (chain: number, addresses: string[]) =>
    post<GraphEntities>('/graph/entities', { chain, addresses }),
  dismissSuggestion: (suggestion: LinkSuggestion) => post<LinkDismissal>('/graph/entities/dismissals', suggestion),
  restoreSuggestion: (id: string) => remove(`/graph/entities/dismissals/${id}`),
  interplay: (chain: number, transfers: InterplayTransfer[]) =>
    post<Interplay>('/graph/entities/interplay', { chain, transfers }),

  apiKeys: () => get<ApiKey[]>('/api-keys'),
  createApiKey: (name: string, scope: KeyScope, sourceKind: SourceKind) =>
    post<{ key: ApiKey; token: string }>('/api-keys', { name, scope, source_kind: sourceKind }),
  revokeApiKey: (id: string) => remove(`/api-keys/${id}`),
};
