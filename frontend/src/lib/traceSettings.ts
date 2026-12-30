import type { TaintMethod, TraceDirection, TraceSettings } from '../api/types';

const KEY = 'ledgerscope:trace:v1';

export const MAX_REACH_DAYS = 90;

export const DEFAULT_TRACE: TraceSettings = {
  direction: 'both',
  hops: 2,
  minSharePercent: 1,
  maxOrigins: 48,
  stops: [],
  method: 'haircut',
  compare: false,
  ruleSet: null,
  followBridges: true,
  bridgeDataset: false,
  reachDays: 7,
};

export const METHODS: TaintMethod[] = ['haircut', 'fifo', 'poison'];
const DIRECTIONS: TraceDirection[] = ['forward', 'backward', 'both'];

function bounded(value: unknown, fallback: number, min: number, max: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(Math.max(value, min), max) : fallback;
}

export function readTrace(): TraceSettings {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? 'null') as Partial<TraceSettings> | null;
    if (!raw || typeof raw !== 'object') return DEFAULT_TRACE;
    return {
      direction: DIRECTIONS.includes(raw.direction as TraceDirection) ? raw.direction as TraceDirection : DEFAULT_TRACE.direction,
      hops: Math.round(bounded(raw.hops, DEFAULT_TRACE.hops, 1, 10)),
      minSharePercent: bounded(raw.minSharePercent, DEFAULT_TRACE.minSharePercent, 0, 100),
      maxOrigins: Math.round(bounded(raw.maxOrigins, DEFAULT_TRACE.maxOrigins, 1, 256)),
      stops: Array.isArray(raw.stops) ? raw.stops.filter((stop): stop is string => typeof stop === 'string').slice(0, 500) : [],
      method: METHODS.includes(raw.method as TaintMethod) ? raw.method as TaintMethod : DEFAULT_TRACE.method,
      compare: raw.compare === true,
      ruleSet: typeof raw.ruleSet === 'string' ? raw.ruleSet : null,
      followBridges: raw.followBridges !== false,
      bridgeDataset: false,
      reachDays: Math.round(bounded(raw.reachDays, DEFAULT_TRACE.reachDays, 1, MAX_REACH_DAYS)),
    };
  } catch {
    return DEFAULT_TRACE;
  }
}

export function writeTrace(settings: TraceSettings): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(settings));
  } catch {
    return;
  }
}

export const DIRECTION_TITLE: Record<TraceDirection, string> = {
  forward: 'Where the funds went',
  backward: 'Where the funds came from',
  both: 'Both ways',
};
