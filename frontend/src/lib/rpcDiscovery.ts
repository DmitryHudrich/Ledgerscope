import { useSyncExternalStore } from 'react';

import { rpcPoolApi, type DiscoveredRpcNode, type RpcDiscovery } from '../api/account';
import { errorText } from '../components/Modal';

const POLL_MS = 1500;

export interface DiscoveryJob {
  chainId: number;
  probing: boolean;
  adding: boolean;
  total: number;
  probed: number;
  found: DiscoveredRpcNode[] | null;
  picked: ReadonlySet<string>;
  known: ReadonlySet<string>;
  error: string | null;
  notice: string | null;
  added: number;
  seen: boolean;
  watched: number;
  resumed: boolean;
}

type Jobs = ReadonlyMap<number, DiscoveryJob>;

let jobs: Jobs = new Map();
const listeners = new Set<() => void>();
const timers = new Map<number, number>();

function emit() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): Jobs {
  return jobs;
}

function blank(chainId: number): DiscoveryJob {
  return {
    chainId,
    probing: false,
    adding: false,
    total: 0,
    probed: 0,
    found: null,
    picked: new Set(),
    known: new Set(),
    error: null,
    notice: null,
    added: 0,
    seen: true,
    watched: 0,
    resumed: false,
  };
}

function patch(chainId: number, change: (job: DiscoveryJob) => DiscoveryJob) {
  const next = new Map(jobs);
  next.set(chainId, change(jobs.get(chainId) ?? blank(chainId)));
  jobs = next;
  emit();
}

export function isBusy(job: DiscoveryJob) {
  return job.probing || job.adding;
}

function settle(job: DiscoveryJob): DiscoveryJob {
  return isBusy(job) ? job : { ...job, seen: job.watched > 0 };
}

function absorb(job: DiscoveryJob, state: RpcDiscovery): DiscoveryJob {
  const known = new Set(job.known);
  const picked = new Set(job.picked);
  for (const node of state.found) {
    if (known.has(node.url)) continue;
    known.add(node.url);
    if (!node.added && !node.lagging) picked.add(node.url);
  }
  if (!state.running) {
    for (const node of state.found) {
      if (node.lagging || node.added) picked.delete(node.url);
    }
  }
  return settle({
    ...job,
    probing: state.running,
    total: state.total,
    probed: state.probed,
    found: state.found,
    known,
    picked,
    error: state.error,
  });
}

function poll(chainId: number) {
  if (timers.has(chainId)) return;
  const tick = () => {
    rpcPoolApi.discovery(chainId).then(
      (state) => {
        timers.delete(chainId);
        if (!state) {
          patch(chainId, (job) => settle({ ...job, probing: false }));
          return;
        }
        patch(chainId, (job) => absorb(job, state));
        if (state.running) poll(chainId);
      },
      (cause) => {
        timers.delete(chainId);
        patch(chainId, (job) => settle({ ...job, probing: false, error: errorText(cause) }));
      },
    );
  };
  timers.set(chainId, window.setTimeout(tick, POLL_MS));
}

export function startDiscovery(chainId: number) {
  if (jobs.get(chainId)?.probing) return;
  patch(chainId, (job) => ({ ...job, probing: true, total: 0, probed: 0, found: [], known: new Set(), picked: new Set(), error: null, notice: null }));
  rpcPoolApi.discover(chainId, true).then(
    (state) => {
      patch(chainId, (job) => absorb(job, state));
      if (state.running) poll(chainId);
    },
    (cause) => patch(chainId, (job) => settle({ ...job, probing: false, error: errorText(cause) })),
  );
}

function resume(chainId: number) {
  rpcPoolApi.discovery(chainId).then(
    (state) => {
      if (!state) return;
      const current = jobs.get(chainId);
      if (current && (current.probing || current.found !== null)) return;
      patch(chainId, (job) => absorb(job, state));
      if (state.running) poll(chainId);
    },
    () => undefined,
  );
}

const addingNow = new Map<number, AbortController>();

export function cancelAddingNodes(chainId: number) {
  addingNow.get(chainId)?.abort();
}

export function addPickedNodes(chainId: number) {
  const current = jobs.get(chainId);
  if (!current || current.adding || current.picked.size === 0) return;
  const urls = [...current.picked];
  patch(chainId, (job) => ({ ...job, adding: true, error: null, notice: null }));
  const controller = new AbortController();
  addingNow.set(chainId, controller);
  rpcPoolApi.addDiscovered(chainId, urls, controller.signal).then(
    (result) => patch(chainId, (job) => {
      const failed = new Set(result.failed.map((item) => item.url));
      return settle({
        ...job,
        adding: false,
        notice: `Added ${result.added.length}${result.failed.length > 0 ? `, ${result.failed.length} failed the check` : ''}.`,
        found: job.found?.map((node) => (urls.includes(node.url) && !failed.has(node.url) ? { ...node, added: true } : node)) ?? null,
        picked: new Set([...job.picked].filter((url) => !urls.includes(url) || failed.has(url))),
        added: job.added + 1,
      });
    }),
    (cause) => patch(chainId, (job) => settle({ ...job, adding: false, error: controller.signal.aborted ? null : errorText(cause) })),
  );
}

export function setPickedNodes(chainId: number, picked: ReadonlySet<string>) {
  patch(chainId, (job) => ({ ...job, picked }));
}

export function dismissDiscovery(chainId: number) {
  patch(chainId, (job) => ({ ...job, seen: true }));
}

export function watchDiscovery(chainId: number) {
  const first = !jobs.get(chainId)?.resumed;
  patch(chainId, (job) => ({ ...job, watched: job.watched + 1, seen: true, resumed: true }));
  if (first) resume(chainId);
  return () => patch(chainId, (job) => ({ ...job, watched: Math.max(job.watched - 1, 0) }));
}

export function useDiscoveryJobs(): Jobs {
  return useSyncExternalStore(subscribe, snapshot);
}

export function useDiscoveryJob(chainId: number): DiscoveryJob {
  const all = useDiscoveryJobs();
  return all.get(chainId) ?? blank(chainId);
}
