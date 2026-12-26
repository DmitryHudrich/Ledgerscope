import { get, patch, post, put, remove, type CanvasAccess, type CanvasInfo, type Owner, type OwnerRequest, type Share, type ShareAccess } from './account';

export type CaseStatus = 'new' | 'active' | 'paused' | 'closed';
export type CasePriority = 'low' | 'normal' | 'high';
export type CheckState = 'open' | 'resolved';

export interface CaseInfo {
  id: string;
  number: number;
  owner: Owner;
  access: CanvasAccess;
  guest: boolean;
  title: string;
  description: string;
  status: CaseStatus;
  priority: CasePriority;
  resolution: string;
  assignee_id: string | null;
  assignee_name: string | null;
  due_on: string | null;
  version: number;
  canvases: number;
  open_checks: number;
  created_at: string;
  updated_at: string;
  closed_at: string | null;
}

export interface CaseChange {
  title?: string;
  description?: string;
  status?: CaseStatus;
  priority?: CasePriority;
  resolution?: string;
  assignee_id?: string | null;
  due_on?: string | null;
}

export interface CaseComment {
  id: string;
  canvas_id: string | null;
  chain_id: number | null;
  address: string | null;
  tx_hash: string | null;
  body: string;
  check: CheckState | null;
  resolved_by: string | null;
  resolved_at: string | null;
  author_id: string;
  author_name: string;
  created_at: string;
  edited_at: string | null;
}

export interface CommentTarget {
  canvas_id?: string;
  chain_id?: number;
  address?: string;
  tx_hash?: string;
}

export interface SharedAddress {
  address: string;
  canvas_ids: string[];
}

export interface CanvasPreview {
  canvas_id: string;
  nodes: number;
  points: Array<[number, number]>;
  lines: Array<[number, number]>;
}

export interface LogEntry {
  id: number;
  at: string;
  actor_id: string;
  actor_name: string;
  via: 'session' | 'key' | 'agent';
  via_name: string | null;
  action: string;
  subject_kind: string | null;
  subject_id: string | null;
  title: string | null;
  details: {
    changes?: Record<string, [unknown, unknown]>;
    fields?: Record<string, unknown>;
    within?: string;
    count?: number;
    what?: string;
    role?: string;
    access?: string;
    attributed?: number;
  };
  case_id: string | null;
  canvas_id: string | null;
}

export const LOG_PAGE = 50;

const page = (before?: number, limit = LOG_PAGE) => `?limit=${limit}${before === undefined ? '' : `&before=${before}`}`;

export const caseApi = {
  list: () => get<CaseInfo[]>('/cases'),
  open: (id: string) => get<CaseInfo>(`/cases/${id}`),
  create: (owner: OwnerRequest, title: string) => post<CaseInfo>('/cases', { owner, title }),
  update: (id: string, version: number, change: CaseChange) => patch<CaseInfo>(`/cases/${id}`, { version, ...change }),
  delete: (id: string) => remove(`/cases/${id}`),
  canvases: (id: string) => get<CanvasInfo[]>(`/cases/${id}/canvases`),
  attach: (id: string, canvas: string) => put<void>(`/cases/${id}/canvases/${canvas}`, {}),
  detach: (id: string, canvas: string) => remove(`/cases/${id}/canvases/${canvas}`),
  shared: (id: string) => get<SharedAddress[]>(`/cases/${id}/shared-addresses`),
  previews: (id: string) => get<CanvasPreview[]>(`/cases/${id}/previews`),
  guests: (id: string) => get<Share[]>(`/cases/${id}/guests`),
  invite: (id: string, email: string, access: ShareAccess) => put<Share>(`/cases/${id}/guests`, { email, access }),
  dismiss: (id: string, userId: string) => remove(`/cases/${id}/guests/${userId}`),
  comments: (id: string) => get<CaseComment[]>(`/cases/${id}/comments`),
  comment: (id: string, body: string, check: boolean, target: CommentTarget) =>
    post<CaseComment>(`/cases/${id}/comments`, { body, check, ...target }),
  changeComment: (id: string, comment: string, change: { body?: string; check?: CheckState | null }) =>
    patch<CaseComment>(`/cases/${id}/comments/${comment}`, change),
  deleteComment: (id: string, comment: string) => remove(`/cases/${id}/comments/${comment}`),
  commentVersions: (id: string, comment: string) =>
    get<Array<{ body: string; replaced_at: string }>>(`/cases/${id}/comments/${comment}/versions`),
  log: (id: string, before?: number, limit?: number) => get<LogEntry[]>(`/cases/${id}/log${page(before, limit)}`),
  teamLog: (id: string, before?: number) => get<LogEntry[]>(`/teams/${id}/log${page(before)}`),
  ownLog: (before?: number) => get<LogEntry[]>(`/activity-log${page(before)}`),
  exported: (canvas: string) => post<void>(`/canvases/${canvas}/exports`),
};
