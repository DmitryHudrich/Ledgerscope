import { call, failure } from './client';

export interface LabelMark {
  chain_id: number;
  address: string;
  value: string;
  hidden: boolean;
  main: boolean;
  confidence: number | null;
  evidence: string | null;
}

export interface LabelMarkVersion {
  id: string;
  confidence: number | null;
  evidence: string | null;
  changed_by_name: string;
  created_at: string;
  current: boolean;
}

export const labelMarksApi = {
  versions: async (chain_id: number, address: string, value: string) => {
    const params = new URLSearchParams({ chain_id: String(chain_id), address, value });
    const response = await call(`/label-marks/versions?${params}`, { method: 'GET' });
    if (!response.ok) throw await failure(response);
    return (await response.json()) as LabelMarkVersion[];
  },
  eraseVersion: async (id: string) => {
    const response = await call(`/label-marks/versions/${id}`, { method: 'DELETE' });
    if (!response.ok) throw await failure(response);
  },
  list: async (signal?: AbortSignal) => {
    const response = await call('/label-marks', { method: 'GET' }, signal);
    if (!response.ok) throw await failure(response);
    return (await response.json()) as LabelMark[];
  },
  set: async (mark: LabelMark) => {
    const response = await call('/label-marks', {
      method: 'PUT',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(mark),
    });
    if (!response.ok) throw await failure(response);
  },
};
