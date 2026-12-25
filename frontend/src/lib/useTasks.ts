import { useCallback, useEffect, useMemo, useState } from 'react';

import { formatDuration, type BuildJob, type BuildStage, type ScanJob } from '../api/monitor';
import { fetchTasks, type ServerTask } from '../api/tasks';
import { errorText } from '../components/Modal';
import { formatCount } from './format';
import { useDiscoveryJobs, type DiscoveryJob } from './rpcDiscovery';
import { useStoredSet } from './stored';

const BUSY_MS = 1500;
const IDLE_MS = 5000;
const KEPT_FINISHED = 20;

export type TaskKind = 'labels' | 'nodes' | 'discovery' | 'backfill' | 'survey' | 'scan' | 'build';

export interface BackgroundTask {
  key: string;
  signature: string;
  kind: TaskKind;
  chainId: number | null;
  title: string;
  running: boolean;
  percent: number | null;
  details: string[];
  error: string | null;
  finishedAt: number;
  cancellable?: boolean;
  own?: boolean;
  paused?: boolean;
}

export interface Tasks {
  running: BackgroundTask[];
  finished: BackgroundTask[];
  unreachable: string | null;
  clearFinished: () => void;
  refresh: () => void;
}

interface Options {
  enabled: boolean;
  watching: boolean;
  scans: ScanJob[];
  builds: BuildJob[];
  labelError: string | null;
  loading: { chainId: number | null; key: string | null } | null;
}

const BUILD_STAGE: Record<BuildStage, string> = {
  coverage: 'Coverage',
  walk: 'Walking',
  index: 'Reading index',
  classify: 'Classifying',
  actors: 'Resolving',
  tags: 'Tagging',
};

function share(done: number, total: number): number | null {
  return total > 0 ? Math.min(100, Math.max(0, (done / total) * 100)) : null;
}

function fromServer(task: ServerTask): BackgroundTask {
  const counted = `${formatCount(task.done)} of ${formatCount(task.total)}`;
  const details: string[] = [];
  let title: string;
  let error: string | null = null;
  if (task.kind === 'labels') {
    title = task.paused ? 'Fetching labels — paused' : 'Fetching labels';
    if (task.total > 0) details.push(`${formatCount(task.done - task.failed)} of ${formatCount(task.total)} asked`);
    if (task.provider) details.push(task.provider);
    if (task.failed > 0) error = `${formatCount(task.failed)} could not be asked`;
    if (task.note) details.push(task.note);
  } else if (task.kind === 'backfill') {
    title = 'Loading raw data';
    details.push(`${counted} blocks`);
    if (task.failed > 0) error = `${formatCount(task.failed)} blocks could not be loaded`;
    if (task.note) details.push(task.note);
  } else if (task.kind === 'survey') {
    title = 'Checking what nodes serve';
    details.push(`${counted} probed`);
  } else if (task.kind === 'nodes') {
    title = 'Checking RPC nodes';
    details.push(`${counted} probed`);
  } else {
    title = 'Searching public RPC nodes';
    if (task.total > 0) details.push(`${counted} probed`);
    if (task.found !== null) details.push(`${formatCount(task.found)} answered`);
    error = task.note;
  }
  const key = `${task.kind}:${task.chain_id}`;
  return {
    key,
    signature: `${key}:${task.done}:${task.total}:${task.failed}:${task.note ?? ''}`,
    kind: task.kind,
    chainId: task.chain_id,
    title,
    running: task.running,
    paused: task.paused,
    cancellable: task.running,
    percent: share(task.done, task.total),
    details,
    error,
    finishedAt: 0,
  };
}

function fromScan(job: ScanJob): BackgroundTask {
  const details = [`${formatCount(job.done_blocks)} / ${formatCount(job.total_blocks)} blocks`, `${formatCount(job.txs)} txs`];
  if (job.running && job.eta_ms !== null) details.push(`~${formatDuration(job.eta_ms)} left`);
  if (job.running && job.transfer) details.push(`Downloading ${job.transfer.label}`);
  return {
    key: `scan:${job.id}`,
    signature: `scan:${job.id}`,
    kind: 'scan',
    chainId: job.chain_id,
    title: job.source === 'dataset' ? 'Fetching blocks from the AWS dataset' : 'Fetching blocks over RPC',
    running: job.running,
    cancellable: job.running,
    percent: share(job.done_blocks, job.total_blocks),
    details,
    error: job.error,
    finishedAt: job.finished_ms ?? job.updated_ms,
  };
}

function fromBuild(job: BuildJob): BackgroundTask {
  return {
    key: `build:${job.id}`,
    signature: `build:${job.id}`,
    kind: 'build',
    chainId: job.chain_id,
    title: 'Building investigation graph',
    running: job.running,
    cancellable: job.running,
    percent: Math.min(100, Math.max(0, job.percent)),
    details: [...(job.running ? [BUILD_STAGE[job.stage]] : []), `${formatCount(job.txs)} txs read`],
    error: job.error,
    finishedAt: job.finished_ms ?? job.updated_ms,
  };
}

function fromAdding(job: DiscoveryJob): BackgroundTask {
  return {
    key: `adding:${job.chainId}`,
    signature: `adding:${job.chainId}`,
    kind: 'discovery',
    chainId: job.chainId,
    title: 'Adding RPC nodes',
    running: true,
    cancellable: true,
    percent: null,
    details: [`Checking ${formatCount(job.picked.size)} nodes`],
    error: null,
    finishedAt: 0,
  };
}

export function useTasks({ enabled, watching, scans, builds, labelError, loading }: Options): Tasks {
  const [server, setServer] = useState<ServerTask[]>([]);
  const [unreachable, setUnreachable] = useState<string | null>(null);
  const [cleared, setCleared] = useStoredSet('tasks.cleared');
  const discoveries = useDiscoveryJobs();
  const [asked, setAsked] = useState(0);
  const refresh = useCallback(() => setAsked((value) => value + 1), []);
  const busy = watching || server.some((task) => task.running);

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    let timer: number | undefined;
    const tick = () => {
      fetchTasks()
        .then((next) => {
          if (!alive) return;
          setServer(next);
          setUnreachable(null);
        })
        .catch((cause) => {
          if (alive) setUnreachable(errorText(cause));
        })
        .finally(() => {
          if (alive) timer = window.setTimeout(tick, busy ? BUSY_MS : IDLE_MS);
        });
    };
    tick();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [enabled, busy, asked]);

  const all = useMemo(() => {
    const list = [
      ...[...discoveries.values()].filter((job) => job.adding).map(fromAdding),
      ...server.map(fromServer),
      ...scans.map(fromScan),
      ...builds.map(fromBuild),
    ];
    if (labelError) {
      list.push({
        key: 'labels:request',
        signature: `labels:request:${labelError}`,
        kind: 'labels',
        chainId: null,
        title: 'Fetching labels',
        running: false,
        percent: null,
        details: [],
        error: labelError,
        finishedAt: 0,
      });
    }
    if (loading && loading.key === null) {
      list.unshift({
        key: 'load',
        signature: 'load',
        kind: 'build',
        chainId: loading.chainId,
        title: 'Building investigation graph',
        running: true,
        percent: null,
        details: ['Stored blocks answer immediately. Missing live blocks can take longer over JSON-RPC.'],
        error: null,
        finishedAt: 0,
        cancellable: true,
        own: true,
      });
    }
    return list.map((task) => (loading && task.key === loading.key ? { ...task, cancellable: true, own: true } : task));
  }, [discoveries, server, scans, builds, labelError, loading?.chainId, loading?.key, loading === null]);

  const running = useMemo(() => all.filter((task) => task.running), [all]);
  const finished = useMemo(
    () => all
      .filter((task) => !task.running && !cleared.has(task.signature))
      .sort((a, b) => b.finishedAt - a.finishedAt)
      .slice(0, KEPT_FINISHED),
    [all, cleared],
  );

  const clearFinished = useCallback(() => {
    setCleared((current) => new Set([...current, ...all.filter((task) => !task.running).map((task) => task.signature)]));
  }, [all]);

  return { running, finished, unreachable, clearFinished, refresh };
}
