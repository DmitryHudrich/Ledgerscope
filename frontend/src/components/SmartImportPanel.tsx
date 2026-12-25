import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';

import { ApiError, fetchActivity } from '../api/client';
import type { ActivityEvent, ChainInfo } from '../api/types';
import { mergeSpans, spanBlocks, type BlockSpan } from '../lib/blockRange';
import { addressHint, displayAddress, parseAddressList } from '../lib/chain';
import { formatCount, formatTimestamp, formatUnits } from '../lib/format';
import {
  GAP_PRESETS,
  PAD_PRESETS,
  activityWindows,
  blockSeconds,
  contactBlocks,
  joinSpans,
  mergeEvents,
  parseBlockRanges,
  toBlocks,
  type ActivityWindow,
  type ImportPlan,
  type LoadOrder,
} from '../lib/screener';
import { FormError, errorText } from './Modal';
import { Button, Checkbox, FieldLabel, Input, PanelSection, PanelTitle, cx } from './ui';
import { addressName } from '../lib/labelDisplay';
import { flag, oneOf, useStored } from '../lib/stored';

interface Props {
  chain: ChainInfo;
  initialAddress: string | null;
  head: number | null;
  maxBlocks: number;
  currentRanges: BlockSpan[];
  hasRoots: boolean;
  busy: boolean;
  onImport: (plan: ImportPlan) => void;
}

interface Loaded {
  address: string;
  source: string;
  blockTimeMs: number;
  cutoffMs: number | null;
  events: ActivityEvent[];
}

interface Wallet {
  address: string;
  loaded: Loaded | null;
  loading: boolean;
  error: string | null;
  note: string | null;
}

const MAX_WALLETS = 50;
const PAUSE_MS = 1500;
const RETRY_WAITS_S = [20, 40, 60];

function sleep(ms: number, signal?: AbortSignal) {
  return new Promise<void>((resolve) => {
    const timer = window.setTimeout(resolve, ms);
    signal?.addEventListener('abort', () => {
      window.clearTimeout(timer);
      resolve();
    }, { once: true });
  });
}

function walletsIn(window: ActivityWindow, blocks: Map<string, number[]>): string[] {
  return walletsWithin([{ from: window.firstBlock, to: window.lastBlock }], blocks);
}

function walletsWithin(spans: BlockSpan[], blocks: Map<string, number[]>): string[] {
  const active: string[] = [];
  for (const [address, list] of blocks) {
    if (list.some((block) => spans.some((span) => block >= span.from && block <= span.to))) active.push(address);
  }
  return active;
}

const ORDERS: Array<{ id: LoadOrder; label: string; hint: string }> = [
  { id: 'all', label: 'Whole ranges', hint: 'Load every block of the chosen ranges at once.' },
  { id: 'contacts-first', label: 'Contact blocks first', hint: 'First load only the blocks where the wallets moved funds with someone, then the rest of the ranges.' },
  { id: 'contacts-only', label: 'Only contact blocks', hint: 'Load just the blocks where the wallets moved funds with someone, nothing in between.' },
];

function Presets({ label, value, perBlock, options, onChange }: { label: string; value: number; perBlock: number; options: Array<{ label: string; seconds: number }>; onChange: (seconds: number) => void }) {
  return (
    <div className="grid gap-1">
      <FieldLabel>{label}</FieldLabel>
      <div className="flex flex-wrap gap-1" role="radiogroup" aria-label={label}>
        {options.map((option) => (
          <Button
            key={option.seconds}
            role="radio"
            aria-checked={value === option.seconds}
            aria-pressed={value === option.seconds}
            title={`≈ ${formatCount(toBlocks(option.seconds, perBlock))} blocks`}
            onClick={() => onChange(option.seconds)}
          >
            {option.label}
          </Button>
        ))}
      </div>
    </div>
  );
}

function ActivityStrip({ windows, isSelected, onToggle }: { windows: ActivityWindow[]; isSelected: (window: ActivityWindow) => boolean; onToggle: (window: ActivityWindow) => void }) {
  if (windows.length === 0) return null;
  const low = windows[0].from;
  const high = Math.max(windows[windows.length - 1].to, low + 1);
  const span = high - low;
  const peak = Math.log(Math.max(...windows.map((window) => window.count)) + 1);
  const width = 1000;
  const height = 64;

  return (
    <div className="grid gap-1">
      <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" className="h-16 w-full rounded-ui-sm border border-hairline bg-plane" role="img" aria-label="Activity by block">
        {windows.map((window) => {
          const x = ((window.from - low) / span) * width;
          const w = Math.max(((window.to - window.from) / span) * width, 3);
          const h = Math.max((Math.log(window.count + 1) / peak) * (height - 6), 4);
          const on = isSelected(window);
          return (
            <rect
              key={window.id}
              x={Math.min(x, width - w)}
              y={height - h}
              width={w}
              height={h}
              className={cx('cursor-pointer', on ? 'fill-accent' : 'fill-text-muted opacity-45 hover:opacity-80')}
              onClick={() => onToggle(window)}
            >
              <title>{`#${formatCount(window.from)} – #${formatCount(window.to)} · ${window.count} tx · ${formatTimestamp(window.start)}`}</title>
            </rect>
          );
        })}
      </svg>
      <div className="flex justify-between text-[10px] tabular-nums text-text-muted">
        <span>#{formatCount(low)} · {formatTimestamp(windows[0].start)}</span>
        <span>#{formatCount(high)} · {formatTimestamp(windows[windows.length - 1].end)}</span>
      </div>
    </div>
  );
}

function Flows({ window }: { window: ActivityWindow }) {
  const shown = window.assets.slice(0, 3);
  if (shown.length === 0) return null;
  return (
    <span className="flex flex-wrap gap-x-2 text-[11px] tabular-nums">
      {shown.map((flow) => (
        <span key={flow.key} className="whitespace-nowrap">
          {flow.incoming > 0n && <span className="text-good">+{formatUnits(flow.incoming, flow.decimals)}</span>}
          {flow.incoming > 0n && flow.outgoing > 0n && ' '}
          {flow.outgoing > 0n && <span className="text-critical">−{formatUnits(flow.outgoing, flow.decimals)}</span>}
          {' '}
          <span className="text-text-muted">{flow.symbol}</span>
        </span>
      ))}
      {window.assets.length > shown.length && <span className="text-text-muted">+{window.assets.length - shown.length} more</span>}
    </span>
  );
}

export function SmartImportPanel({ chain, initialAddress, head, maxBlocks, currentRanges, hasRoots, busy, onImport }: Props) {
  const [draft, setDraft] = useState(initialAddress ? displayAddress(initialAddress) : '');
  const [wallets, setWallets] = useState<Wallet[]>([]);
  const [excluded, setExcluded] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [gap, setGap] = useStored('import.gap', GAP_PRESETS[1].seconds, oneOf(GAP_PRESETS.map((preset) => preset.seconds)));
  const [pad, setPad] = useStored('import.pad', PAD_PRESETS[0].seconds, oneOf(PAD_PRESETS.map((preset) => preset.seconds)));
  const [anchors, setAnchors] = useState<number[]>([]);
  const [keepRanges, setKeepRanges] = useState(hasRoots);
  const [extraDraft, setExtraDraft] = useState('');
  const [join, setJoin] = useStored('import.join', false, flag);
  const [order, setOrder] = useStored<LoadOrder>('import.order', 'all', oneOf<LoadOrder>(['all', 'contacts-first', 'contacts-only']));
  const [edits, setEdits] = useState<Map<string, { from: string; to: string }>>(new Map());
  const [editing, setEditing] = useState<string | null>(null);
  const controllers = useRef(new Map<string, AbortController>());
  const batch = useRef(0);

  useEffect(() => () => {
    batch.current += 1;
    for (const controller of controllers.current.values()) controller.abort();
  }, []);

  const list = useMemo(() => parseAddressList(draft), [draft]);
  const tooMany = list.addresses.length > MAX_WALLETS;
  const source = chain.screener ?? 'screener';
  const scanning = wallets.some((wallet) => wallet.loading);

  const update = (address: string, change: (wallet: Wallet) => Wallet) =>
    setWallets((current) => current.map((wallet) => (wallet.address === address ? change(wallet) : wallet)));

  const load = async (address: string, untilMs?: number) => {
    controllers.current.get(address)?.abort();
    const controller = new AbortController();
    controllers.current.set(address, controller);
    update(address, (wallet) => ({ ...wallet, loading: true, error: null, note: null }));
    try {
      let payload: Awaited<ReturnType<typeof fetchActivity>> | null = null;
      for (let attempt = 0; payload === null; attempt += 1) {
        try {
          payload = await fetchActivity({ chain: chain.chain_id, address, untilMs }, controller.signal);
        } catch (cause) {
          const wait = RETRY_WAITS_S[attempt];
          if (!(cause instanceof ApiError) || cause.status !== 429 || wait === undefined || controller.signal.aborted) throw cause;
          for (let left = wait; left > 0 && !controller.signal.aborted; left -= 1) {
            update(address, (wallet) => ({ ...wallet, note: `Rate limited, retrying in ${left}s…` }));
            await sleep(1000, controller.signal);
          }
          if (controller.signal.aborted) return;
          update(address, (wallet) => ({ ...wallet, note: null }));
        }
      }
      const fetched = payload;
      update(address, (wallet) => {
        const fresh = untilMs === undefined || !wallet.loaded;
        return {
          ...wallet,
          loaded: {
            address,
            source: fetched.source,
            blockTimeMs: fetched.block_time_ms,
            cutoffMs: fetched.cutoff_ms,
            events: fresh || !wallet.loaded ? mergeEvents([], fetched.events) : mergeEvents(wallet.loaded.events, fetched.events),
          },
        };
      });
    } catch (cause) {
      if (!controller.signal.aborted) update(address, (wallet) => ({ ...wallet, error: errorText(cause) }));
    } finally {
      if (controllers.current.get(address) === controller) {
        controllers.current.delete(address);
        update(address, (wallet) => ({ ...wallet, loading: false, note: null }));
      }
    }
  };

  const loadAll = async (targets: Array<{ address: string; untilMs?: number }>) => {
    const id = (batch.current += 1);
    for (const [index, target] of targets.entries()) {
      if (batch.current !== id) return;
      if (index > 0) await sleep(PAUSE_MS);
      if (batch.current !== id) return;
      await load(target.address, target.untilMs);
    }
  };

  const scan = (event: FormEvent) => {
    event.preventDefault();
    if (scanning) return;
    if (list.invalid.length > 0) {
      setError(`Not an address: ${list.invalid[0]}`);
      return;
    }
    if (list.addresses.length === 0 || tooMany) return;
    setError(null);
    for (const controller of controllers.current.values()) controller.abort();
    controllers.current.clear();
    setWallets(list.addresses.map((address, index) => ({ address, loaded: null, loading: true, error: null, note: index === 0 ? null : 'Queued' })));
    setExcluded(new Set());
    setAnchors([]);
    setEdits(new Map());
    setEditing(null);
    void loadAll(list.addresses.map((address) => ({ address })));
  };

  const included = useMemo(
    () => wallets.filter((wallet) => wallet.loaded && !excluded.has(wallet.address)),
    [wallets, excluded],
  );
  const events = useMemo(() => {
    let merged: ActivityEvent[] = [];
    for (const wallet of included) merged = mergeEvents(merged, wallet.loaded?.events ?? []);
    return merged;
  }, [included]);
  const blocksBy = useMemo(
    () => new Map(included.map((wallet) => [wallet.address, (wallet.loaded?.events ?? []).map((event) => event.block)])),
    [included],
  );
  const blockTimeMs = included[0]?.loaded?.blockTimeMs ?? wallets.find((wallet) => wallet.loaded)?.loaded?.blockTimeMs ?? 1000;
  const sources = [...new Set(wallets.flatMap((wallet) => (wallet.loaded ? [wallet.loaded.source] : [])))];
  const anyLoaded = wallets.some((wallet) => wallet.loaded);
  const older = wallets.filter((wallet) => wallet.loaded?.cutoffMs != null);
  const multi = wallets.length > 1;

  const perBlock = useMemo(() => blockSeconds(events, blockTimeMs), [events, blockTimeMs]);
  const windows = useMemo(
    () => activityWindows(events, toBlocks(gap, perBlock), toBlocks(pad, perBlock), perBlock, head),
    [events, gap, pad, perBlock, head],
  );
  const newestFirst = useMemo(() => [...windows].reverse(), [windows]);

  const isSelected = (window: ActivityWindow) => anchors.some((block) => block >= window.firstBlock && block <= window.lastBlock);
  const toggle = (window: ActivityWindow) => {
    setAnchors((current) => (isSelected(window)
      ? current.filter((block) => block < window.firstBlock || block > window.lastBlock)
      : [...current, window.firstBlock]));
  };

  const editOf = (window: ActivityWindow) => {
    const edit = edits.get(window.id);
    if (!edit) return { from: window.from, to: window.to, valid: true, edited: false };
    const from = Number(edit.from);
    const to = Number(edit.to);
    const valid = edit.from.trim() !== '' && edit.to.trim() !== '' && Number.isSafeInteger(from) && Number.isSafeInteger(to) && from >= 0 && from <= to;
    return { from, to, valid, edited: true };
  };
  const spansOf = (list: ActivityWindow[]): BlockSpan[] => list.map((window) => {
    const edit = editOf(window);
    return edit.valid ? { from: edit.from, to: edit.to, source: 'auto' as const } : { from: window.from, to: window.to, source: 'auto' as const };
  });
  const setEdit = (window: ActivityWindow, edge: 'from' | 'to', value: string) =>
    setEdits((current) => {
      const next = new Map(current);
      const known = next.get(window.id) ?? { from: String(window.from), to: String(window.to) };
      next.set(window.id, { ...known, [edge]: value.replace(/[^\d]/g, '') });
      return next;
    });
  const resetEdit = (window: ActivityWindow) =>
    setEdits((current) => {
      const next = new Map(current);
      next.delete(window.id);
      return next;
    });

  const picked = windows.filter(isSelected);
  const pickedSpans = spansOf(picked);
  const badEdit = picked.some((window) => !editOf(window).valid);
  const extra = useMemo(() => parseBlockRanges(extraDraft), [extraDraft]);
  const chosen = [...pickedSpans, ...extra.spans];
  const newSpans = join ? joinSpans(chosen) : mergeSpans(chosen);
  const base = keepRanges ? currentRanges : [];
  const points = order === 'all' ? [] : mergeSpans(contactBlocks(events, newSpans, perBlock, head));
  const resulting = mergeSpans([...base, ...(order === 'contacts-only' ? points : newSpans)]);
  const total = spanBlocks(resulting);
  const finiteLimit = Number.isFinite(maxBlocks);
  const over = finiteLimit && total > maxBlocks;
  const estimated = picked.some((window) => window.estimated);
  const active = walletsWithin(newSpans, blocksBy);
  const importing = active.length > 0 ? active : included.map((wallet) => wallet.address);
  const gapsFilled = join && chosen.length > 1 ? spanBlocks(newSpans) - spanBlocks(mergeSpans(chosen)) : 0;
  const noPoints = order !== 'all' && newSpans.length > 0 && points.length === 0;
  const ready = newSpans.length > 0 && importing.length > 0 && extra.invalid.length === 0 && !badEdit && !noPoints && !over && !busy;

  const selectThatFit = () => {
    const taken: ActivityWindow[] = [];
    for (const window of [...windows].sort((a, b) => b.count - a.count)) {
      const spans = [...spansOf([...taken, window]), ...extra.spans];
      const trial = order === 'contacts-only'
        ? spanBlocks(mergeSpans([...base, ...contactBlocks(events, join ? joinSpans(spans) : spans, perBlock, head)]))
        : spanBlocks(mergeSpans([...base, ...(join ? joinSpans(spans) : spans)]));
      if (!finiteLimit || trial <= maxBlocks) taken.push(window);
    }
    setAnchors(taken.map((window) => window.firstBlock));
  };

  const toggleWallet = (address: string) =>
    setExcluded((current) => {
      const next = new Set(current);
      if (!next.delete(address)) next.add(address);
      return next;
    });

  const submit = () => {
    if (!ready) return;
    onImport({ addresses: importing, spans: newSpans, points, order, keepRanges });
  };

  const summary = () => {
    if (newSpans.length === 0) return 'Pick at least one window or type a range';
    const parts = [
      picked.length > 0 ? `${picked.length} window${picked.length === 1 ? '' : 's'}` : null,
      extra.spans.length > 0 ? `${extra.spans.length} typed range${extra.spans.length === 1 ? '' : 's'}` : null,
      multi ? `${importing.length} wallet${importing.length === 1 ? '' : 's'}` : null,
      order !== 'all' ? `${formatCount(points.length)} contact block${points.length === 1 ? '' : 's'}` : null,
      `${formatCount(total)} blocks${finiteLimit ? ` of ${formatCount(maxBlocks)}` : ''}${keepRanges && currentRanges.length > 0 ? ' with current ranges' : ''}`,
    ];
    return parts.filter(Boolean).join(' · ');
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="quiet-scroll min-h-0 flex-1 overflow-y-auto overscroll-contain">
        <PanelSection>
          <PanelTitle>Wallets</PanelTitle>
          <p className="mb-2 mt-0 text-[11px] leading-relaxed text-text-muted">
            Find when {chain.name} wallets were active via {source}, pick the block windows or type your own ranges and add them to the canvas over just those blocks.
          </p>
          <form className="grid gap-2" onSubmit={scan}>
            <label className="sr-only" htmlFor="screener-address">Wallet addresses</label>
            <textarea
              id="screener-address"
              rows={Math.min(Math.max(draft.split('\n').length, 2), 8)}
              spellCheck={false}
              autoComplete="off"
              className={cx(
                'min-h-[48px] resize-y rounded-ui-sm border border-hairline bg-plane px-2 py-1.5 font-mono-ui text-xs text-inherit focus:border-accent focus:outline-none',
                (list.invalid.length > 0 || tooMany) && 'border-critical',
              )}
              placeholder={`One or more ${addressHint()}es, one per line or separated by commas`}
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) scan(event);
              }}
            />
            {list.invalid.length > 0 && <span className="text-[11px] text-critical">Not an address: {list.invalid[0]}</span>}
            {tooMany && <span className="text-[11px] text-critical">At most {MAX_WALLETS} wallets at once.</span>}
            <Button variant="primary" type="submit" disabled={list.addresses.length === 0 || list.invalid.length > 0 || tooMany || scanning}>
              {scanning ? 'Scanning…' : list.addresses.length > 1 ? `Scan ${list.addresses.length}` : 'Scan'}
            </Button>
          </form>
          <FormError message={error} />
          {!multi && wallets[0]?.error && <FormError message={wallets[0].error} />}

          {multi && (
            <ul className="m-0 mt-2 grid max-h-[200px] list-none gap-px overflow-y-auto rounded-ui-sm border border-hairline p-0">
              {wallets.map((wallet) => (
                <li key={wallet.address} className="flex items-center gap-2 px-2 py-1.5 text-xs">
                  <input
                    type="checkbox"
                    className="m-0 size-[15px] flex-none accent-accent"
                    aria-label={`Use ${displayAddress(wallet.address)}`}
                    disabled={!wallet.loaded}
                    checked={!!wallet.loaded && !excluded.has(wallet.address)}
                    onChange={() => toggleWallet(wallet.address)}
                  />
                  <span className="grid min-w-0 flex-1">
                    <span className="truncate font-mono-ui text-text-primary" title={displayAddress(wallet.address)}>{addressName(wallet.address, 8, 6)}</span>
                    <span className={cx('truncate text-[11px]', wallet.error ? 'text-critical' : 'text-text-muted')}>
                      {wallet.error ?? wallet.note ?? (wallet.loaded ? `${formatCount(wallet.loaded.events.length)} transfers` : wallet.loading ? 'Scanning…' : '')}
                      {wallet.loaded?.cutoffMs != null && !wallet.error && ` · back to ${formatTimestamp(Math.floor(wallet.loaded.cutoffMs / 1000))}`}
                    </span>
                  </span>
                  {wallet.loaded?.cutoffMs != null && (
                    <Button className="h-6 flex-none px-2 text-[11px]" disabled={wallet.loading} onClick={() => void load(wallet.address, wallet.loaded?.cutoffMs ?? undefined)}>
                      {wallet.loading ? 'Loading…' : 'Older'}
                    </Button>
                  )}
                  {wallet.error && !wallet.loaded && (
                    <Button className="h-6 flex-none px-2 text-[11px]" disabled={wallet.loading} onClick={() => void load(wallet.address)}>Retry</Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </PanelSection>

        {anyLoaded && (
          <PanelSection>
            <PanelTitle>Activity</PanelTitle>
            <div className="mb-2 flex flex-wrap items-baseline gap-x-3 gap-y-1 text-xs text-text-secondary">
              {multi
                ? <span className="text-text-primary">{included.length} of {wallets.length} wallets</span>
                : <span className="font-mono-ui text-text-primary">{addressName(wallets[0].address, 8, 6)}</span>}
              <span>{formatCount(events.length)} transfers in {formatCount(windows.length)} windows</span>
              {sources.length > 0 && <span className="text-text-muted">via {sources.join(', ')}</span>}
            </div>
            {older.length > 0 && (
              <div className="mb-2 flex items-center gap-2 text-[11px] text-text-muted">
                {!multi && wallets[0].loaded?.cutoffMs != null && <span>read back to {formatTimestamp(Math.floor(wallets[0].loaded.cutoffMs / 1000))}</span>}
                <Button className="h-6 px-2 text-[11px]" disabled={scanning} onClick={() => void loadAll(older.map((wallet) => ({ address: wallet.address, untilMs: wallet.loaded?.cutoffMs ?? undefined })))}>
                  {scanning ? 'Loading…' : multi ? `Load older (${older.length})` : 'Load older'}
                </Button>
              </div>
            )}

            {events.length === 0 ? (
              <p className="m-0 text-xs text-text-muted">{multi ? 'No transfers found for the chosen wallets.' : 'No transfers found for this address.'}</p>
            ) : (
              <div className="grid gap-3">
                <Presets label="Merge activity closer than" value={gap} perBlock={perBlock} options={GAP_PRESETS} onChange={setGap} />
                <Presets label="Margin around each window" value={pad} perBlock={perBlock} options={PAD_PRESETS} onChange={setPad} />

                <ActivityStrip windows={windows} isSelected={isSelected} onToggle={toggle} />

                <div className="flex flex-wrap items-center gap-1.5">
                  <Button onClick={selectThatFit}>Select busiest that fit</Button>
                  <Button onClick={() => setAnchors(windows.map((window) => window.firstBlock))}>All</Button>
                  <Button variant="ghost" disabled={anchors.length === 0} onClick={() => setAnchors([])}>None</Button>
                </div>

                <ul className="m-0 grid max-h-[420px] list-none gap-px overflow-y-auto rounded-ui-sm border border-hairline p-0">
                  {newestFirst.map((window) => {
                    const on = isSelected(window);
                    const inWindow = multi ? walletsIn(window, blocksBy) : [];
                    const edit = editOf(window);
                    const draftEdit = edits.get(window.id);
                    const open = editing === window.id;
                    const checkId = `screener-window-${window.id}`;
                    return (
                      <li
                        key={window.id}
                        className={cx(
                          'grid grid-cols-[auto_1fr_auto] items-start gap-x-2 gap-y-1 px-2 py-2 text-xs',
                          on ? 'bg-[color-mix(in_srgb,var(--accent)_10%,transparent)]' : 'hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]',
                        )}
                      >
                        <input id={checkId} type="checkbox" className="m-0 mt-0.5 size-[15px] accent-accent" checked={on} onChange={() => toggle(window)} />
                        <label htmlFor={checkId} className="grid min-w-0 cursor-pointer gap-0.5">
                          <span className={cx('font-mono-ui tabular-nums', edit.valid ? 'text-text-primary' : 'text-critical')}>
                            #{formatCount(edit.valid ? edit.from : window.from)} – #{formatCount(edit.valid ? edit.to : window.to)}
                            {edit.edited && <span className="ml-2 font-sans text-[10px] text-accent">edited</span>}
                            {window.estimated && (
                              <span className="ml-2 font-sans text-[10px] text-text-muted" title="Some token transfers come without a block number; their block is estimated from time, so the window has extra margin.">≈ estimated</span>
                            )}
                          </span>
                          <span className="text-text-muted">
                            {formatTimestamp(window.start)}
                            {window.end - window.start >= 60 && ` – ${formatTimestamp(window.end)}`}
                          </span>
                          {multi && (
                            <span className="truncate font-mono-ui text-[11px] text-text-secondary" title={inWindow.map((address) => displayAddress(address)).join('\n')}>
                              {inWindow.slice(0, 2).map((address) => addressName(address, 6, 4)).join(', ')}
                              {inWindow.length > 2 && <span className="font-sans text-text-muted"> +{inWindow.length - 2} more</span>}
                            </span>
                          )}
                          <Flows window={window} />
                          <span className="tabular-nums text-text-muted">
                            {window.count} tx · {window.incoming} in · {window.outgoing} out · {formatCount((edit.valid ? edit.to - edit.from : window.to - window.from) + 1)} blocks
                          </span>
                        </label>
                        <Button variant="ghost" className="h-6 px-1.5 text-[11px]" aria-expanded={open} onClick={() => setEditing(open ? null : window.id)}>
                          {open ? 'Done' : 'Edit'}
                        </Button>
                        {open && (
                          <div className="col-span-3 grid grid-cols-[1fr_auto_1fr_auto] items-center gap-1.5 pl-[23px]">
                            <Input
                              className="h-7 font-mono-ui tabular-nums"
                              inputMode="numeric"
                              aria-label="From block"
                              invalid={!edit.valid}
                              value={draftEdit?.from ?? String(window.from)}
                              onChange={(event) => setEdit(window, 'from', event.target.value)}
                            />
                            <span className="text-text-muted">–</span>
                            <Input
                              className="h-7 font-mono-ui tabular-nums"
                              inputMode="numeric"
                              aria-label="To block"
                              invalid={!edit.valid}
                              value={draftEdit?.to ?? String(window.to)}
                              onChange={(event) => setEdit(window, 'to', event.target.value)}
                            />
                            <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={!edit.edited} onClick={() => resetEdit(window)}>Reset</Button>
                            {!edit.valid && <span className="col-span-4 text-[11px] text-critical">From must be a block number not above To.</span>}
                            {edit.valid && (edit.from > window.firstBlock || edit.to < window.lastBlock) && (
                              <span className="col-span-4 text-[11px] text-text-muted">The range cuts off part of this window's transfers (#{formatCount(window.firstBlock)} – #{formatCount(window.lastBlock)}).</span>
                            )}
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ul>

                {estimated && !over && (
                  <p className="m-0 text-[11px] text-text-muted">Windows marked ≈ hold transfers placed by time; they carry an extra margin of about 5 minutes.</p>
                )}
              </div>
            )}
          </PanelSection>
        )}

        {anyLoaded && (
          <PanelSection>
            <PanelTitle>Ranges and loading</PanelTitle>
            <div className="grid gap-3">
              <div className="grid gap-1">
                <FieldLabel htmlFor="screener-ranges">Extra block ranges</FieldLabel>
                <textarea
                  id="screener-ranges"
                  rows={2}
                  spellCheck={false}
                  autoComplete="off"
                  className={cx(
                    'min-h-[40px] resize-y rounded-ui-sm border border-hairline bg-plane px-2 py-1.5 font-mono-ui text-xs text-inherit focus:border-accent focus:outline-none',
                    extra.invalid.length > 0 && 'border-critical',
                  )}
                  placeholder="18000000-18000500, 18200000 — one per line or separated by commas; a single number is one block"
                  value={extraDraft}
                  onChange={(event) => setExtraDraft(event.target.value)}
                />
                {extra.invalid.length > 0 && <span className="text-[11px] text-critical">Not a block range: {extra.invalid[0]}</span>}
              </div>

              <Checkbox checked={join} onChange={(event) => setJoin(event.target.checked)}>
                Join the chosen windows and ranges into one range, filling the gaps between them
                {gapsFilled > 0 && <span className="text-text-muted"> (+{formatCount(gapsFilled)} blocks)</span>}
              </Checkbox>

              <Checkbox checked={keepRanges} onChange={(event) => setKeepRanges(event.target.checked)}>
                Keep the canvas's current block ranges
              </Checkbox>

              <div className="grid gap-1">
                <FieldLabel>Load order</FieldLabel>
                <div className="flex flex-wrap gap-1" role="radiogroup" aria-label="Load order">
                  {ORDERS.map((option) => (
                    <Button
                      key={option.id}
                      role="radio"
                      aria-checked={order === option.id}
                      aria-pressed={order === option.id}
                      title={option.hint}
                      onClick={() => setOrder(option.id)}
                    >
                      {option.label}
                    </Button>
                  ))}
                </div>
                <p className="m-0 text-[11px] text-text-muted">
                  {ORDERS.find((option) => option.id === order)?.hint}
                  {order !== 'all' && ' Blocks of transfers placed by time get about 5 minutes of margin.'}
                </p>
                {noPoints && <span className="text-[11px] text-critical">The chosen ranges hold no transfers of these wallets.</span>}
              </div>
            </div>
          </PanelSection>
        )}
      </div>

      {anyLoaded && (
        <div className="grid flex-none gap-2 border-t border-hairline bg-plane px-3 py-2.5">
          <span className={cx('text-[11px] tabular-nums', over || badEdit ? 'text-critical' : 'text-text-muted')}>
            {badEdit ? 'Fix the edited windows marked in red.' : summary()}
          </span>
          {over && (
            <FormError message={`The canvas takes at most ${formatCount(maxBlocks)} blocks; this selection needs ${formatCount(total)}. Pick fewer windows, a smaller margin${join ? ', do not join the ranges' : ''}${keepRanges ? ', or drop the current ranges' : ''}.`} />
          )}
          <Button variant="primary" disabled={!ready} onClick={submit}>
            {busy ? 'Adding…' : 'Add to canvas'}
          </Button>
        </div>
      )}
    </div>
  );
}
