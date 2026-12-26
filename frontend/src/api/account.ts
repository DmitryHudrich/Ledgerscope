import { call, failure } from './client';
import type { ScopeRequest } from './registry';

export type TeamRole = 'owner' | 'admin' | 'editor' | 'viewer';
export type ShareAccess = 'view' | 'edit';
export type CanvasAccess = 'view' | 'edit' | 'manage';

export type OwnerRequest = { kind: 'user' } | { kind: 'team'; team_id: string };

export interface Owner {
  kind: 'user' | 'team';
  id: string;
  team_name: string | null;
}

export interface User {
  id: string;
  email: string;
  name: string;
  created_at: string;
}

export interface Team {
  id: string;
  name: string;
  role: TeamRole;
  members: number;
  created_at: string;
}

export interface Me {
  user: User;
  teams: Team[];
  registry_curator?: boolean;
  currency?: string | null;
}

export interface Member {
  user: User;
  role: TeamRole;
  joined_at: string;
}

export interface TeamDetail {
  team: Team;
  members: Member[];
}

export interface AuthConfig {
  enabled: boolean;
  registration_open: boolean;
  personal_rpc: boolean;
  rpc_secrets: boolean;
}

export type CanvasOpening = 'latest' | 'snapshot';
export type VersionKind = 'snapshot' | 'autosave';

export interface CanvasVersion {
  id: string;
  kind: VersionKind;
  label: string;
  chain_id: number;
  canvas_version: number;
  created_by: string;
  author: string;
  created_at: string;
}

export interface CanvasInfo {
  id: string;
  title: string;
  chain_id: number;
  version: number;
  opening: CanvasOpening;
  case_id: string | null;
  owner: Owner;
  access: CanvasAccess;
  frozen: boolean;
  created_by: string;
  updated_by: string;
  created_at: string;
  updated_at: string;
}

export interface CanvasWithDocument {
  canvas: CanvasInfo;
  document: unknown;
  opened: CanvasVersion | null;
}

export interface PublicCanvas {
  title: string;
  chain_id: number;
  updated_at: string;
  document: unknown;
}

export interface Share {
  user: User;
  access: ShareAccess;
  created_at: string;
}

export interface PublicLink {
  id: string;
  created_by: string;
  created_at: string;
  revoked_at: string | null;
}

export interface LabelOwner {
  kind: 'global' | 'user' | 'team' | 'canvas' | 'case';
  id: string | null;
  team_name: string | null;
}

export interface LabelFailure {
  address: string;
  code: string;
  error: string;
}

export interface LabelBatch {
  created: UserLabel[];
  failed: LabelFailure[];
}

export interface UserLabel {
  id: string;
  chain_id: number;
  address: string;
  value: string;
  note: string;
  owner: LabelOwner;
  shared_with: SharedTeam[];
  shared_via: string | null;
  writable: boolean;
  source: LabelSource;
  created_by: string;
  created_at: string;
  updated_at: string;
}

export type LabelSourceKind = 'user' | 'provider' | 'agent' | 'heuristic';

export interface LabelSource {
  kind: LabelSourceKind;
  name: string;
  reference: string;
  confidence: number;
  evidence: string;
}

export interface LabelSourceInput {
  kind?: LabelSourceKind;
  name?: string;
  reference?: string;
  confidence?: number;
  evidence?: string;
}

export interface LabelVersion {
  id: string;
  label_id: string;
  value: string;
  note: string;
  source: LabelSource;
  changed_by: string;
  changed_by_name: string;
  created_at: string;
  current: boolean;
}

export const LABEL_SOURCE_KINDS: Array<{ id: LabelSourceKind; label: string; hint: string }> = [
  { id: 'user', label: 'Person', hint: 'An investigator, a witness, a victim, a court record' },
  { id: 'provider', label: 'External service', hint: 'Arkham, TRM, Elliptic, Tronscan, an exchange answer' },
  { id: 'agent', label: 'Agent', hint: 'Claude or another agent working through the API' },
  { id: 'heuristic', label: 'Heuristic', hint: 'An algorithm: name it and its version' },
];

export function sourceKindName(kind: LabelSourceKind): string {
  return LABEL_SOURCE_KINDS.find((entry) => entry.id === kind)?.label ?? kind;
}

export interface PersonalRpcNode {
  id: string;
  chain_id: number;
  label: string;
  headers: string[];
  enabled: boolean;
  created_at: string;
}

export interface SharedRpcNode extends PersonalRpcNode {
  source: string;
}

export interface RpcHeaderInput {
  name: string;
  value?: string;
}

export interface DiscoveredRpcNode {
  url: string;
  latency_ms: number;
  head: number;
  lagging: boolean;
  added: boolean;
}

export interface RpcDiscovery {
  chain_id: number;
  running: boolean;
  total: number;
  probed: number;
  found: DiscoveredRpcNode[];
  error: string | null;
  started_at: string;
}

export interface DiscoveredBatch {
  added: SharedRpcNode[];
  failed: { url: string; reason: string }[];
}

export const ROLE_TITLE: Record<TeamRole, string> = {
  owner: 'Owner',
  admin: 'Admin',
  editor: 'Editor',
  viewer: 'Viewer',
};

const JSON_HEADERS = { 'content-type': 'application/json' };

async function send<T>(path: string, method: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const response = await call(path, {
    method,
    headers: body === undefined ? undefined : JSON_HEADERS,
    body: body === undefined ? undefined : JSON.stringify(body),
  }, signal);
  if (!response.ok) throw await failure(response);
  if (response.status === 204) return undefined as T;
  return (await response.json()) as T;
}

export const get = <T>(path: string) => send<T>(path, 'GET');
export const post = <T>(path: string, body?: unknown, signal?: AbortSignal) => send<T>(path, 'POST', body, signal);
export const patch = <T>(path: string, body: unknown) => send<T>(path, 'PATCH', body);
export const put = <T>(path: string, body: unknown) => send<T>(path, 'PUT', body);
export const remove = <T = void>(path: string) => send<T>(path, 'DELETE');

export const accountApi = {
  config: () => get<AuthConfig>('/auth/config'),
  me: () => get<Me>('/auth/me'),
  register: (email: string, name: string, password: string) => post<Me>('/auth/register', { email, name, password }),
  login: (email: string, password: string) => post<Me>('/auth/login', { email, password }),
  logout: () => post<void>('/auth/logout'),
  logoutEverywhere: () => post<void>('/auth/logout-everywhere'),
  rename: (name: string) => patch<Me>('/auth/me', { name }),
  setCurrency: (currency: string) => patch<Me>('/auth/me', { currency }),
  changePassword: (current: string, next: string) => post<Me>('/auth/password', { current, next }),
};

export interface SharedTeam {
  id: string;
  name: string;
}

export const teamApi = {
  list: () => get<Team[]>('/teams'),
  directory: () => get<SharedTeam[]>('/teams/directory'),
  create: (name: string) => post<Team>('/teams', { name }),
  detail: (id: string) => get<TeamDetail>(`/teams/${id}`),
  rename: (id: string, name: string) => patch<Team>(`/teams/${id}`, { name }),
  delete: (id: string) => remove(`/teams/${id}`),
  addMember: (id: string, email: string, role: TeamRole) => post<Member>(`/teams/${id}/members`, { email, role }),
  changeRole: (id: string, userId: string, role: TeamRole) => patch<void>(`/teams/${id}/members/${userId}`, { role }),
  removeMember: (id: string, userId: string) => remove(`/teams/${id}/members/${userId}`),
};

export const canvasApi = {
  list: () => get<CanvasInfo[]>('/canvases'),
  open: (id: string, at?: CanvasOpening | string) =>
    get<CanvasWithDocument>(`/canvases/${id}${at ? `?at=${encodeURIComponent(at)}` : ''}`),
  versions: (id: string) => get<CanvasVersion[]>(`/canvases/${id}/versions`),
  autosave: (id: string, document: unknown) => post<CanvasVersion>(`/canvases/${id}/autosaves`, { document }),
  deleteVersion: (id: string, versionId: string) => remove(`/canvases/${id}/versions/${versionId}`),
  create: (title: string, chainId: number, owner: OwnerRequest, document: unknown) =>
    post<CanvasInfo>('/canvases', { title, chain_id: chainId, owner, document }),
  update: (
    id: string,
    version: number,
    change: { title?: string; chain_id?: number; document?: unknown; opening?: CanvasOpening; snapshot_label?: string },
  ) =>
    patch<CanvasInfo>(`/canvases/${id}`, { version, ...change }),
  delete: (id: string) => remove(`/canvases/${id}`),
  transfer: (id: string, teamId: string) => post<CanvasInfo>(`/canvases/${id}/transfer`, { team_id: teamId }),
  shares: (id: string) => get<Share[]>(`/canvases/${id}/shares`),
  share: (id: string, email: string, access: ShareAccess) => put<Share>(`/canvases/${id}/shares`, { email, access }),
  unshare: (id: string, userId: string) => remove(`/canvases/${id}/shares/${userId}`),
  links: (id: string) => get<PublicLink[]>(`/canvases/${id}/links`),
  createLink: (id: string) => post<{ link: PublicLink; token: string }>(`/canvases/${id}/links`),
  revokeLink: (id: string, linkId: string) => remove(`/canvases/${id}/links/${linkId}`),
  openPublic: (token: string) => get<PublicCanvas>(`/public/canvases/${encodeURIComponent(token)}`),
};

export const labelApi = {
  list: (chainId?: number, addresses?: string[]) => {
    const params = new URLSearchParams();
    if (chainId !== undefined) params.set('chain_id', String(chainId));
    if (addresses && addresses.length > 0) params.set('addresses', addresses.join(','));
    const suffix = params.size > 0 ? `?${params}` : '';
    return get<UserLabel[]>(`/labels${suffix}`);
  },
  create: (chainId: number, address: string, value: string, note: string, scope: ScopeRequest, shareWith: string[] = [], source?: LabelSourceInput) =>
    post<UserLabel>('/labels', { chain_id: chainId, address, value, note, scope, share_with: shareWith, source }),
  createMany: (chainId: number, addresses: string[], value: string, note: string, scope: ScopeRequest, shareWith: string[] = []) =>
    post<LabelBatch>('/labels/batch', { chain_id: chainId, addresses, value, note, scope, share_with: shareWith }),
  update: (id: string, value: string, note: string, shareWith?: string[], source?: LabelSourceInput) =>
    patch<UserLabel>(`/labels/${id}`, {
      value,
      note,
      ...(shareWith === undefined ? {} : { share_with: shareWith }),
      ...(source === undefined ? {} : { source }),
    }),
  delete: (id: string) => remove(`/labels/${id}`),
  versions: (id: string) => get<LabelVersion[]>(`/labels/${id}/versions`),
  deleteVersion: (id: string, versionId: string) =>
    remove<{ label: UserLabel | null }>(`/labels/${id}/versions/${versionId}`),
};

export interface LabelProvider {
  name: string;
  refetchable: boolean;
  labels: number;
}

export interface SourcedLabel {
  address: string;
  value: string;
  source: string;
  warning: boolean;
  fetched_at: number | null;
}

export interface RefetchProgress {
  running: boolean;
  paused: boolean;
  provider: string | null;
  total: number;
  done: number;
  failed: number;
  note: string | null;
}

export interface LabelSources {
  chain_id: number;
  total: number;
  providers: LabelProvider[];
  labels: SourcedLabel[];
  progress: RefetchProgress;
}

export const labelSourceApi = {
  control: (chainId: number, action: 'pause' | 'resume' | 'cancel') =>
    post<RefetchProgress>('/label-sources/control', { chain: String(chainId), action }),
  list: (chainId: number, options: { provider?: string; q?: string; limit?: number } = {}) => {
    const params = new URLSearchParams({ chain: String(chainId) });
    if (options.provider) params.set('provider', options.provider);
    if (options.q) params.set('q', options.q);
    if (options.limit) params.set('limit', String(options.limit));
    return get<LabelSources>(`/label-sources?${params}`);
  },
  fetch: (chainId: number, addresses: string[], options: { force?: boolean; provider?: string } = {}) =>
    post<RefetchProgress>('/label-sources/fetch', { chain: String(chainId), addresses, force: options.force ?? false, provider: options.provider }),
  stored: (chainId: number, addresses: string[]) =>
    post<{ chain_id: number; labels: SourcedLabel[] }>('/label-sources/labels', { chain: String(chainId), addresses }),
  progress: (chainId: number) => get<RefetchProgress>(`/label-sources/progress?chain=${chainId}`),
};

export const rpcNodeApi = {
  list: (chainId?: number) => get<PersonalRpcNode[]>(`/rpc-nodes${chainId === undefined ? '' : `?chain_id=${chainId}`}`),
  add: (chainId: number, url: string, headers: RpcHeaderInput[] = []) =>
    post<PersonalRpcNode>('/rpc-nodes', { chain_id: chainId, url, headers }),
  update: (id: string, change: { url?: string; headers?: RpcHeaderInput[]; enabled?: boolean }) =>
    patch<PersonalRpcNode>(`/rpc-nodes/${id}`, change),
  delete: (id: string) => remove(`/rpc-nodes/${id}`),
};

export const rpcPoolApi = {
  list: (chainId?: number) => get<SharedRpcNode[]>(`/rpc-pool${chainId === undefined ? '' : `?chain_id=${chainId}`}`),
  add: (chainId: number, url: string, headers: RpcHeaderInput[] = []) =>
    post<SharedRpcNode>('/rpc-pool', { chain_id: chainId, url, headers }),
  update: (id: string, change: { url?: string; headers?: RpcHeaderInput[]; enabled?: boolean }) =>
    patch<SharedRpcNode>(`/rpc-pool/${id}`, change),
  delete: (id: string) => remove(`/rpc-pool/${id}`),
  discover: (chainId: number, refresh: boolean) =>
    post<RpcDiscovery>('/rpc-pool/discover', { chain_id: chainId, refresh }),
  cancelDiscovery: (chainId: number) => remove(`/rpc-pool/discover?chain_id=${chainId}`),
  discovery: (chainId: number) => get<RpcDiscovery | null>(`/rpc-pool/discover?chain_id=${chainId}`),
  addDiscovered: (chainId: number, urls: string[], signal?: AbortSignal) =>
    post<DiscoveredBatch>('/rpc-pool/discovered', { chain_id: chainId, urls }, signal),
};

export function ownerName(owner: Owner | LabelOwner): string {
  if (owner.kind === 'global') return 'Global';
  if (owner.kind === 'canvas') return 'This canvas';
  if (owner.kind === 'case') return 'This case';
  return owner.kind === 'team' ? (owner.team_name ?? 'Team') : 'Personal';
}

export function labelOwnerName(label: UserLabel): string {
  return label.shared_via ? `Shared · ${label.shared_via}` : ownerName(label.owner);
}

export function canEditCanvas(canvas: CanvasInfo): boolean {
  return canvas.access !== 'view' && !canvas.frozen;
}

export function canHandOver(canvas: CanvasInfo, me: Me): boolean {
  return canvas.owner.kind === 'user' && canvas.owner.id === me.user.id && !canvas.case_id;
}

export function canManageTeam(role: TeamRole): boolean {
  return role === 'owner' || role === 'admin';
}

export function canEditTeam(role: TeamRole): boolean {
  return role !== 'viewer';
}

export function isUserLabelSource(source: string): boolean {
  return source === 'you' || source === 'global' || source === 'canvas' || source === 'case' || source.startsWith('team:');
}
