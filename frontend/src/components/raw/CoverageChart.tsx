import { useCallback, useEffect, useState, type PointerEvent } from 'react';

import { fetchNodeData, fetchStoredCoverage, surveyNodes, type BlockSpan, type NodeData, type NodeSurvey, type StoredCoverage } from '../../api/raw';
import { formatCount, formatRelative } from '../../lib/format';
import { FormError, errorText } from '../Modal';
import { Button, PanelTitle, cx } from '../ui';
import { oneOf, useStored } from '../../lib/stored';

interface Props {
  chains: Array<{ chain_id: number; name: string }>;
  chainId: number | null;
  curator: boolean;
}

const KINDS: Array<[string, string]> = [
  ['blocks', 'Blocks'],
  ['receipts', 'Receipts'],
  ['logs', 'Logs'],
  ['state', 'Archive state'],
  ['debug_trace', 'debug_trace'],
  ['trace', 'trace'],
];

const ROW = 'grid grid-cols-[minmax(90px,150px)_minmax(0,1fr)_86px] items-center gap-2';

type Scale = 'chain' | 'stored';

interface Window {
  from: number;
  to: number;
}

function has(spans: BlockSpan[], block: number): boolean {
  return spans.some((span) => block >= span.from && block <= span.to);
}

function counted(spans: BlockSpan[]): number {
  return spans.reduce((sum, span) => sum + span.to - span.from + 1, 0);
}

function Track({ spans, window: shown, cursor, unknown }: { spans: BlockSpan[]; window: Window; cursor: number | null; unknown?: boolean }) {
  const width = Math.max(1, shown.to - shown.from);
  const place = (block: number) => ((block - shown.from) / width) * 100;
  return (
    <div
      className={cx('relative h-3 overflow-hidden rounded-[3px] bg-[color-mix(in_srgb,var(--text-primary)_7%,transparent)]', unknown && 'bg-[repeating-linear-gradient(135deg,transparent_0_4px,color-mix(in_srgb,var(--text-primary)_14%,transparent)_4px_6px)]')}
    >
      {spans.filter((span) => span.to >= shown.from && span.from <= shown.to).map((span) => {
        const left = Math.max(0, place(span.from));
        const right = Math.min(100, place(span.to));
        return (
          <span
            key={`${span.from}:${span.to}`}
            className="absolute inset-y-0 min-w-[2px] rounded-[2px] bg-accent"
            style={{ left: `min(${left}%, calc(100% - 2px))`, width: `${Math.max(0, right - left)}%` }}
            title={`${formatCount(span.from)} – ${formatCount(span.to)}`}
          />
        );
      })}
      {cursor !== null && <span className="pointer-events-none absolute inset-y-0 w-px bg-text-primary" style={{ left: `${place(cursor)}%` }} />}
    </div>
  );
}

function Row({ name, spans, value, shown, cursor, unknown, hint }: { name: string; spans: BlockSpan[]; value: string; shown: Window; cursor: number | null; unknown?: boolean; hint?: string }) {
  return (
    <div className={ROW}>
      <span className="truncate text-[11.5px]" title={hint ?? name}>{name}</span>
      <Track spans={spans} window={shown} cursor={cursor} unknown={unknown} />
      <span className={cx('truncate text-right text-[11px] tabular-nums', cursor !== null && has(spans, cursor) ? 'text-accent' : 'text-text-muted')} data-no-i18n>
        {cursor === null ? value : unknown ? '?' : has(spans, cursor) ? '✓' : '—'}
      </span>
    </div>
  );
}

function nodeRow(node: NodeData, kind: string, head: number) {
  const capability = node.capabilities.find((item) => item.name === kind);
  if (!capability?.checked) return { spans: [], value: '?', unknown: true };
  if (!capability.served || capability.from_block === null) return { spans: [], value: '—', unknown: false };
  const from = capability.from_block;
  return {
    spans: [{ from, to: Math.max(from, head) }],
    value: from === 0 ? 'all' : `−${formatCount(Math.max(0, head - from))}`,
    unknown: false,
  };
}

export function CoverageChart({ chains, chainId, curator }: Props) {
  const [chain, setChain] = useState<number | null>(chainId ?? chains[0]?.chain_id ?? null);
  const [survey, setSurvey] = useState<NodeSurvey | null>(null);
  const [stored, setStored] = useState<StoredCoverage | null>(null);
  const [kind, setKind] = useStored('coverage.kind', 'blocks', oneOf(KINDS.map(([name]) => name)));
  const [scale, setScale] = useStored<Scale>('coverage.scale', 'chain', oneOf<Scale>(['chain', 'stored']));
  const [cursor, setCursor] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (signal?: AbortSignal) => {
    if (chain === null) return;
    try {
      const [nodes, ours] = await Promise.all([fetchNodeData(chain, signal), fetchStoredCoverage(chain, signal)]);
      if (signal?.aborted) return;
      setSurvey(nodes);
      setStored(ours);
    } catch (cause) {
      if (!signal?.aborted) setError(errorText(cause));
    }
  }, [chain]);

  useEffect(() => {
    const controller = new AbortController();
    setSurvey(null);
    setStored(null);
    setError(null);
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  const running = survey?.running ?? false;

  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => void load(), 3000);
    return () => window.clearInterval(timer);
  }, [running, load]);

  const check = async () => {
    if (chain === null) return;
    setError(null);
    try {
      setSurvey(await surveyNodes(chain));
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const nodes = survey?.nodes ?? [];
  const ours = stored ? [...stored.indexed, ...stored.raw, ...stored.traces] : [];
  const head = Math.max(stored?.head ?? 0, ...nodes.map((node) => node.head), ...ours.map((span) => span.to), 1);
  const shown: Window = scale === 'stored' && ours.length > 0
    ? { from: Math.min(...ours.map((span) => span.from)), to: Math.max(...ours.map((span) => span.to)) }
    : { from: 0, to: head };

  const point = (event: PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.querySelector('[data-axis]')?.getBoundingClientRect();
    if (!box || event.clientX < box.left || event.clientX > box.right) {
      setCursor(null);
      return;
    }
    setCursor(Math.round(shown.from + ((event.clientX - box.left) / box.width) * (shown.to - shown.from)));
  };

  const serving = (name: string) => nodes.filter((node) => node.capabilities.some((item) => item.name === name && item.served)).length;
  const layers: Array<[string, BlockSpan[]]> = stored ? [['Graph index', stored.indexed], ['Raw data', stored.raw], ['Traces', stored.traces]] : [];

  return (
    <section className="grid gap-2 border-t border-hairline pt-4">
      <PanelTitle className="mb-0">Data by block</PanelTitle>
      <div className="flex flex-wrap items-center gap-2">
        <select className="h-7 rounded-ui-sm border border-hairline bg-surface-1 px-2 text-xs" aria-label="Chain" value={chain ?? ''} onChange={(event) => setChain(Number(event.target.value))}>
          {chains.map((item) => <option key={item.chain_id} value={item.chain_id}>{item.name}</option>)}
        </select>
        <Button variant="ghost" className="h-7 px-2 text-xs" aria-pressed={scale === 'chain'} onClick={() => setScale('chain')}>Whole chain</Button>
        <Button variant="ghost" className="h-7 px-2 text-xs" aria-pressed={scale === 'stored'} disabled={ours.length === 0} onClick={() => setScale('stored')}>Stored range</Button>
        {curator && <Button className="ml-auto h-7 px-2 text-xs" disabled={running} onClick={() => void check()}>Check nodes</Button>}
        {running && survey && <span className="text-xs text-text-secondary" data-no-i18n>{survey.done} / {survey.total}</span>}
      </div>

      <div className="grid gap-1" onPointerMove={point} onPointerLeave={() => setCursor(null)}>
        <div className={ROW}>
          <span className="text-[10px] font-semibold uppercase tracking-[0.07em] text-text-muted">Ledgerscope</span>
          <div data-axis className="flex justify-between text-[10px] tabular-nums text-text-muted" data-no-i18n>
            <span>{formatCount(shown.from)}</span>
            {cursor !== null && <span className="font-semibold text-text-primary">{formatCount(cursor)}</span>}
            <span>{formatCount(shown.to)}</span>
          </div>
          <span />
        </div>
        {layers.map(([name, spans]) => (
          <Row key={name} name={name} spans={spans} value={formatCount(counted(spans))} shown={shown} cursor={cursor} />
        ))}

        <div className="mt-2 flex flex-wrap items-center gap-1">
          <span className="mr-1 text-[10px] font-semibold uppercase tracking-[0.07em] text-text-muted">Nodes</span>
          {KINDS.map(([name, title]) => (
            <Button key={name} variant="ghost" className="h-6 gap-1 px-1.5 text-[11px]" aria-pressed={kind === name} onClick={() => setKind(name)}>
              {title}
              {nodes.length > 0 && <span className="text-[10px] tabular-nums text-text-muted" data-no-i18n>{serving(name)}/{nodes.length}</span>}
            </Button>
          ))}
        </div>
        {survey && nodes.length === 0 && <p className="m-0 text-xs text-text-secondary">The nodes have not been checked yet.</p>}
        {nodes.map((node) => {
          const row = nodeRow(node, kind, node.head);
          return (
            <Row key={node.node} name={node.node} hint={`${node.node} · ${formatRelative(node.checked_at)}`} spans={row.spans} value={row.value} unknown={row.unknown} shown={shown} cursor={cursor} />
          );
        })}
      </div>
      <p className="m-0 text-[11px] text-text-muted">The filled part is where the data exists; hatched means it could not be checked. On the right: stored blocks, or for a node how deep it goes.</p>
      <FormError message={error} />
    </section>
  );
}
