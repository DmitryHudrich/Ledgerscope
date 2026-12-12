import { useEffect, useMemo, useState, type ChangeEvent } from 'react';

import type { GraphEdge } from '../api/types';
import type { BlockWindow } from '../graph/model';
import { formatCount, formatTimestamp } from '../lib/format';
import { Button, cx } from './ui';

export interface BlockBounds {
  from: number;
  to: number;
}

const BUCKETS = 72;

const thumb = cx(
  'pointer-events-none absolute inset-x-0 top-0 m-0 h-2.5 w-full appearance-none bg-transparent outline-none',
  '[&::-webkit-slider-thumb]:pointer-events-auto [&::-webkit-slider-thumb]:size-2.5 [&::-webkit-slider-thumb]:cursor-ew-resize [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:border [&::-webkit-slider-thumb]:border-surface-1 [&::-webkit-slider-thumb]:bg-accent',
  '[&::-moz-range-thumb]:pointer-events-auto [&::-moz-range-thumb]:size-2.5 [&::-moz-range-thumb]:cursor-ew-resize [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border [&::-moz-range-thumb]:border-surface-1 [&::-moz-range-thumb]:bg-accent',
  'focus-visible:[&::-webkit-slider-thumb]:ring-2 focus-visible:[&::-webkit-slider-thumb]:ring-accent',
);

interface Props {
  edges: GraphEdge[];
  window: BlockWindow | null;
  onWindowChange: (next: BlockWindow | null) => void;
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(Math.max(value, low), high);
}

function firstAbove(sorted: Float64Array, value: number): number {
  let low = 0;
  let high = sorted.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (sorted[middle] <= value) low = middle + 1;
    else high = middle;
  }
  return low;
}

function BlockInput({ id, value, low, high, onCommit }: {
  id: string;
  value: number;
  low: number;
  high: number;
  onCommit: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);

  const commit = () => {
    const parsed = Number.parseInt(draft, 10);
    if (Number.isFinite(parsed)) onCommit(clamp(parsed, low, high));
    else setDraft(String(value));
  };

  return (
    <input
      id={id}
      className="h-6 min-w-0 flex-1 rounded-ui-sm border border-hairline bg-surface-2 px-1.5 font-mono-ui text-[11px] tabular-nums text-text-primary outline-none focus-visible:border-accent"
      inputMode="numeric"
      value={draft}
      onChange={(event) => setDraft(event.target.value.replace(/\D/g, ''))}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === 'Enter') commit();
        if (event.key === 'Escape') setDraft(String(value));
      }}
    />
  );
}

export function Timeline({ edges, window, onWindowChange }: Props) {
  const domain = useMemo(() => {
    if (edges.length === 0) return null;
    let from = Number.POSITIVE_INFINITY;
    let to = 0;
    for (const edge of edges) {
      if (edge.block_number < from) from = edge.block_number;
      if (edge.block_number > to) to = edge.block_number;
    }
    return { from, to };
  }, [edges]);

  const stamps = useMemo(() => {
    const byBlock = new Map<number, number>();
    for (const edge of edges) if (edge.timestamp) byBlock.set(edge.block_number, edge.timestamp);
    return [...byBlock.entries()].sort((a, b) => a[0] - b[0]);
  }, [edges]);

  const bars = useMemo(() => {
    if (!domain) return [];
    const span = domain.to - domain.from + 1;
    const count = Math.min(BUCKETS, span);
    const size = span / count;
    const out = Array.from({ length: count }, (_, index) => ({
      from: domain.from + Math.floor(index * size),
      to: domain.from + Math.floor((index + 1) * size) - 1,
      txs: 0,
    }));
    for (const edge of edges) {
      const index = Math.min(Math.floor((edge.block_number - domain.from) / size), count - 1);
      out[index].txs += 1;
    }
    return out;
  }, [domain, edges]);

  const peak = useMemo(() => bars.reduce((top, bar) => Math.max(top, bar.txs), 0), [bars]);
  const from = domain ? clamp(window?.from ?? domain.from, domain.from, domain.to) : 0;
  const to = domain ? clamp(window?.to ?? domain.to, domain.from, domain.to) : 0;
  const blocks = useMemo(() => Float64Array.from(edges, (edge) => edge.block_number).sort(), [edges]);
  const shown = firstAbove(blocks, to) - firstAbove(blocks, from - 1);

  if (!domain) return null;
  const span = Math.max(domain.to - domain.from, 1);

  const stampOf = (block: number): number | null => {
    let low = 0;
    let high = stamps.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (stamps[middle][0] <= block) low = middle + 1;
      else high = middle;
    }
    return stamps[Math.max(low - 1, 0)]?.[1] ?? null;
  };

  const apply = (next: BlockWindow) => {
    const ordered = { from: Math.min(next.from, next.to), to: Math.max(next.from, next.to) };
    onWindowChange(ordered.from <= domain.from && ordered.to >= domain.to ? null : ordered);
  };

  const fromStamp = stampOf(from);
  const toStamp = stampOf(to);

  return (
    <div className="grid gap-3 p-3 text-[11px] text-text-secondary" role="group" aria-label="Display timeline">
      <div className="grid gap-1.5">
        <div className="text-[10px] font-semibold uppercase tracking-[0.08em] text-text-muted">Show blocks</div>
        <div className="flex items-center gap-1.5">
          <label className="sr-only" htmlFor="tl-from">First block shown</label>
          <BlockInput id="tl-from" value={from} low={domain.from} high={to} onCommit={(value) => apply({ from: value, to })} />
          <span aria-hidden="true" className="flex-none">–</span>
          <label className="sr-only" htmlFor="tl-to">Last block shown</label>
          <BlockInput id="tl-to" value={to} low={from} high={domain.to} onCommit={(value) => apply({ from, to: value })} />
        </div>
        {fromStamp && toStamp && (
          <div className="tabular-nums text-text-muted">{formatTimestamp(fromStamp)} → {formatTimestamp(toStamp)}</div>
        )}
      </div>

      <div className="relative h-12">
        <div className="absolute inset-x-0 top-0 flex h-9 items-end gap-px" aria-hidden="true">
          {bars.map((bar) => {
            const inside = bar.to >= from && bar.from <= to;
            return (
              <button
                type="button"
                tabIndex={-1}
                key={bar.from}
                className={cx('min-w-0 flex-1 cursor-pointer rounded-t-[1px] border-0 p-0', inside ? 'bg-accent' : 'bg-hairline-strong opacity-60')}
                style={{ height: `${peak > 0 ? Math.max((bar.txs / peak) * 100, bar.txs > 0 ? 8 : 3) : 3}%` }}
                title={`${formatCount(bar.from)}–${formatCount(bar.to)}: ${formatCount(bar.txs)} txs`}
                onClick={() => apply({ from: bar.from, to: bar.to })}
              />
            );
          })}
        </div>
        <div className="absolute inset-x-0 bottom-0 h-2.5">
          <div className="absolute inset-x-0 top-[4px] h-px bg-hairline-strong" aria-hidden="true" />
          <div
            className="absolute top-[4px] h-px bg-accent"
            style={{ left: `${((from - domain.from) / span) * 100}%`, right: `${100 - ((to - domain.from) / span) * 100}%` }}
            aria-hidden="true"
          />
          <input
            type="range"
            className={thumb}
            aria-label="First block shown"
            min={domain.from}
            max={domain.to}
            value={from}
            onChange={(event: ChangeEvent<HTMLInputElement>) => apply({ from: Math.min(Number(event.target.value), to), to })}
          />
          <input
            type="range"
            className={thumb}
            aria-label="Last block shown"
            min={domain.from}
            max={domain.to}
            value={to}
            onChange={(event: ChangeEvent<HTMLInputElement>) => apply({ from, to: Math.max(Number(event.target.value), from) })}
          />
        </div>
      </div>

      <div className="flex items-center justify-between gap-2">
        <span className="tabular-nums">
          <strong className="font-semibold text-text-primary">{formatCount(shown)}</strong> of {formatCount(edges.length)} txs
        </span>
        <Button variant="ghost" disabled={!window} onClick={() => onWindowChange(null)}>All</Button>
      </div>
    </div>
  );
}
