import type { LabelSourceInput, LabelSourceKind, UserLabel } from './account';
import { call, failure } from './client';
import type { ScopeRequest } from './registry';

export type LabelOrigin = 'user' | 'team' | 'global' | 'canvas' | 'case' | 'shared' | 'provider';

export interface LabelTableQuery {
  chain_id?: number[];
  origin?: LabelOrigin[];
  kind?: LabelSourceKind[];
  source?: string[];
  author?: string[];
  from?: number;
  until?: number;
  q?: string;
  conflicts?: boolean;
  offset?: number;
  limit?: number;
}

export interface ProviderRow {
  value: string;
  source: string;
  warning: boolean;
  fetched_at: number | null;
  evidence: string;
}

export interface LabelTableRow {
  own: UserLabel | null;
  provider: ProviderRow | null;
  matched: boolean;
  versions: number;
}

export interface LabelGroup {
  chain_id: number;
  address: string;
  conflict: boolean;
  labels: LabelTableRow[];
}

export interface WritableLabel {
  id: string;
  chain_id: number;
  address: string;
}

export interface LabelTablePage {
  groups: LabelGroup[];
  total_addresses: number;
  total_labels: number;
  conflicts: number;
  writable: WritableLabel[];
  writable_truncated: boolean;
  sources: string[];
  authors: Array<{ id: string; name: string }>;
}

export type LabelBulkAction =
  | { type: 'delete' }
  | { type: 'share'; team_ids: string[] }
  | { type: 'move'; scope: ScopeRequest }
  | { type: 'source'; source: LabelSourceInput };

export interface LabelBulkResult {
  done: number;
  failed: Array<{ id: string; code: string; error: string }>;
}

async function read<T>(response: Response): Promise<T> {
  if (!response.ok) throw await failure(response);
  return (await response.json()) as T;
}

export const labelTableApi = {
  page: async (query: LabelTableQuery, signal?: AbortSignal) => {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(query)) {
      for (const item of Array.isArray(value) ? value : [value]) {
        if (item !== undefined && item !== '' && item !== false) params.append(key, String(item));
      }
    }
    return read<LabelTablePage>(await call(`/label-table?${params}`, { method: 'GET' }, signal));
  },
  bulk: async (ids: string[], action: LabelBulkAction) =>
    read<LabelBulkResult>(await call('/label-table/bulk', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ ids, action }),
    })),
};
