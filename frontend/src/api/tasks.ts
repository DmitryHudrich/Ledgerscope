import { call, failure } from './client';

export type ServerTaskKind = 'labels' | 'nodes' | 'discovery' | 'backfill' | 'survey';

export interface ServerTask {
  kind: ServerTaskKind;
  chain_id: number;
  running: boolean;
  paused: boolean;
  done: number;
  total: number;
  failed: number;
  found: number | null;
  provider: string | null;
  note: string | null;
}

export async function fetchTasks(): Promise<ServerTask[]> {
  const response = await call('/tasks', { method: 'GET' });
  if (!response.ok) throw await failure(response);
  return (await response.json()) as ServerTask[];
}

export async function stopTask(kind: 'backfill' | 'nodes' | 'survey' | 'scan' | 'build', id: number): Promise<void> {
  const response = await call(`/tasks/${kind}/${id}`, { method: 'DELETE' });
  if (!response.ok) throw await failure(response);
}
