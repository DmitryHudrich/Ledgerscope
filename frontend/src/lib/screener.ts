import type { ActivityEvent } from '../api/types';
import type { BlockSpan } from './blockRange';
import { nativeDecimals, nativeSymbol } from './chain';

const ESTIMATE_SLACK_SECONDS = 300;

export interface Preset {
  label: string;
  seconds: number;
}

export const GAP_PRESETS: Preset[] = [
  { label: '10 min', seconds: 600 },
  { label: '1 hour', seconds: 3_600 },
  { label: '6 hours', seconds: 21_600 },
  { label: '1 day', seconds: 86_400 },
  { label: '1 week', seconds: 604_800 },
];

export const PAD_PRESETS: Preset[] = [
  { label: '±1 min', seconds: 60 },
  { label: '±10 min', seconds: 600 },
  { label: '±1 hour', seconds: 3_600 },
];

export function blockSeconds(events: ActivityEvent[], fallbackMs: number): number {
  const fallback = Math.max(fallbackMs, 1) / 1000;
  if (events.length < 2) return fallback;
  let low = events[0];
  let high = events[0];
  for (const event of events) {
    if (event.block < low.block) low = event;
    if (event.block > high.block) high = event;
  }
  const blocks = high.block - low.block;
  const seconds = high.timestamp - low.timestamp;
  if (blocks < 100 || seconds < 3_600) return fallback;
  return seconds / blocks;
}

export function toBlocks(seconds: number, perBlock: number): number {
  return Math.max(Math.ceil(seconds / Math.max(perBlock, 0.001)), 1);
}

export interface AssetFlow {
  key: string;
  symbol: string;
  decimals: number;
  incoming: bigint;
  outgoing: bigint;
  moves: number;
}

export interface ActivityWindow {
  id: string;
  from: number;
  to: number;
  firstBlock: number;
  lastBlock: number;
  start: number;
  end: number;
  count: number;
  incoming: number;
  outgoing: number;
  estimated: boolean;
  counterparties: number;
  assets: AssetFlow[];
}

export function eventKey(event: ActivityEvent): string {
  return [event.tx_hash, event.direction, event.token?.address ?? event.token?.symbol ?? '', event.amount].join(':');
}

export function mergeEvents(current: ActivityEvent[], older: ActivityEvent[]): ActivityEvent[] {
  const seen = new Set(current.map(eventKey));
  return [...current, ...older.filter((event) => !seen.has(eventKey(event)))].sort((a, b) => a.block - b.block || a.timestamp - b.timestamp);
}

function units(raw: string): bigint {
  try {
    return BigInt(raw);
  } catch {
    return 0n;
  }
}

function summarize(group: ActivityEvent[], padBlocks: number, slackBlocks: number, head: number | null): ActivityWindow {
  const firstBlock = group[0].block;
  const lastBlock = group[group.length - 1].block;
  const estimated = group.some((event) => !event.exact);
  const pad = padBlocks + (estimated ? slackBlocks : 0);
  const ceiling = head ?? Number.POSITIVE_INFINITY;
  const flows = new Map<string, AssetFlow>();
  const counterparties = new Set<string>();
  let incoming = 0;
  let outgoing = 0;

  for (const event of group) {
    if (event.direction === 'in') incoming += 1;
    if (event.direction === 'out') outgoing += 1;
    if (event.counterparty) counterparties.add(event.counterparty);
    const amount = units(event.amount);
    if (amount === 0n) continue;
    const key = event.token ? (event.token.address ?? event.token.symbol) : 'native';
    const flow = flows.get(key) ?? {
      key,
      symbol: event.token?.symbol ?? nativeSymbol(),
      decimals: event.token?.decimals ?? nativeDecimals(),
      incoming: 0n,
      outgoing: 0n,
      moves: 0,
    };
    flow.moves += 1;
    if (event.direction === 'in') flow.incoming += amount;
    if (event.direction === 'out') flow.outgoing += amount;
    flows.set(key, flow);
  }

  const from = Math.max(firstBlock - pad, 0);
  const to = Math.max(Math.min(lastBlock + pad, ceiling), from);
  return {
    id: `${firstBlock}-${lastBlock}`,
    from,
    to,
    firstBlock,
    lastBlock,
    start: Math.min(...group.map((event) => event.timestamp)),
    end: Math.max(...group.map((event) => event.timestamp)),
    count: group.length,
    incoming,
    outgoing,
    estimated,
    counterparties: counterparties.size,
    assets: [...flows.values()].sort((a, b) => b.moves - a.moves),
  };
}

export function activityWindows(events: ActivityEvent[], gapBlocks: number, padBlocks: number, perBlock: number, head: number | null): ActivityWindow[] {
  const sorted = [...events].sort((a, b) => a.block - b.block || a.timestamp - b.timestamp);
  const slackBlocks = events.some((event) => !event.exact) ? toBlocks(ESTIMATE_SLACK_SECONDS, perBlock) : 0;
  const reach = Math.max(gapBlocks, 2 * (padBlocks + slackBlocks) + 1);
  const groups: ActivityEvent[][] = [];
  for (const event of sorted) {
    const group = groups[groups.length - 1];
    if (group && event.block - group[group.length - 1].block <= reach) group.push(event);
    else groups.push([event]);
  }
  return groups.map((group) => summarize(group, padBlocks, slackBlocks, head));
}

export function windowSpans(windows: ActivityWindow[]): BlockSpan[] {
  return windows.map((window) => ({ from: window.from, to: window.to, source: 'auto' }));
}

export type LoadOrder = 'all' | 'contacts-first' | 'contacts-only';

export interface ImportPlan {
  addresses: string[];
  spans: BlockSpan[];
  points: BlockSpan[];
  order: LoadOrder;
  keepRanges: boolean;
}

const BLOCK_RANGE_RE = /^#?(\d+)(?:\s*(?:-|–|—|\.\.|:|\s)\s*#?(\d+))?$/;

export function parseBlockRanges(raw: string): { spans: BlockSpan[]; invalid: string[] } {
  const spans: BlockSpan[] = [];
  const invalid: string[] = [];
  for (const piece of raw.split(/[\n,;]+/)) {
    const token = piece.trim().replace(/_/g, '');
    if (!token) continue;
    const match = BLOCK_RANGE_RE.exec(token);
    const from = match ? Number(match[1]) : NaN;
    const to = match ? Number(match[2] ?? match[1]) : NaN;
    if (!Number.isSafeInteger(from) || !Number.isSafeInteger(to)) {
      invalid.push(piece.trim());
      continue;
    }
    spans.push({ from: Math.min(from, to), to: Math.max(from, to), source: 'auto' });
  }
  return { spans, invalid };
}

export function joinSpans(spans: BlockSpan[]): BlockSpan[] {
  if (spans.length === 0) return [];
  return [{ from: Math.min(...spans.map((span) => span.from)), to: Math.max(...spans.map((span) => span.to)), source: 'auto' }];
}

export function contactBlocks(events: ActivityEvent[], within: BlockSpan[], perBlock: number, head: number | null): BlockSpan[] {
  const slack = toBlocks(ESTIMATE_SLACK_SECONDS, perBlock);
  const ceiling = head ?? Number.POSITIVE_INFINITY;
  const inside = (block: number) => within.some((span) => block >= span.from && block <= span.to);
  const points: BlockSpan[] = [];
  for (const event of events) {
    if (!event.counterparty || !inside(event.block)) continue;
    const pad = event.exact ? 0 : slack;
    const from = Math.max(event.block - pad, 0);
    points.push({ from, to: Math.max(Math.min(event.block + pad, ceiling), from), source: 'auto' });
  }
  return points;
}
