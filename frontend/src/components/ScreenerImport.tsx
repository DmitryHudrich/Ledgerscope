import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';

import { fetchActivity } from '../api/client';
import type { ActivityEvent, ChainInfo } from '../api/types';
import { mergeSpans, spanBlocks, type BlockSpan } from '../lib/blockRange';
import { addressHint, displayAddress, parseAddressInput } from '../lib/chain';
import { formatCount, formatTimestamp, formatUnits, shortAddress } from '../lib/format';
import {
  GAP_PRESETS,
  PAD_PRESETS,
  activityWindows,
  blockSeconds,
  mergeEvents,
  toBlocks,
  windowSpans,
  type ActivityWindow,
} from '../lib/screener';
import { FormError, Modal, errorText } from './Modal';
import { Button, Checkbox, FieldLabel, Input, cx } from './ui';

interface Props {
  chain: ChainInfo;
  initialAddress: string | null;
  head: number | null;
  maxBlocks: number;
  currentRanges: BlockSpan[];
  hasRoots: boolean;
  busy: boolean;
  onImport: (address: string, spans: BlockSpan[], keepRanges: boolean) => void;
  onClose: () => void;
}

interface Loaded {
  address: string;
  source: string;
  blockTimeMs: number;
  cutoffMs: number | null;
  events: ActivityEvent[];
}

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

export function ScreenerImport({ chain, initialAddress, head, maxBlocks, currentRanges, hasRoots, busy, onImport, onClose }: Props) {
  const [draft, setDraft] = useState(initialAddress ? displayAddress(initialAddress) : '');
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [gap, setGap] = useState(GAP_PRESETS[1].seconds);
  const [pad, setPad] = useState(PAD_PRESETS[0].seconds);
  const [anchors, setAnchors] = useState<number[]>([]);
  const [keepRanges, setKeepRanges] = useState(hasRoots);
  const inFlight = useRef<AbortController | null>(null);

  useEffect(() => () => inFlight.current?.abort(), []);

  const parsed = parseAddressInput(draft);
  const source = chain.screener ?? 'screener';

  const load = async (address: string, untilMs?: number) => {
    inFlight.current?.abort();
    const controller = new AbortController();
    inFlight.current = controller;
    setLoading(true);
    setError(null);
    try {
      const payload = await fetchActivity({ chain: chain.chain_id, address, untilMs }, controller.signal);
      setLoaded((current) => {
        const fresh = untilMs === undefined || !current || current.address !== address;
        return {
          address,
          source: payload.source,
          blockTimeMs: payload.block_time_ms,
          cutoffMs: payload.cutoff_ms,
          events: fresh ? mergeEvents([], payload.events) : mergeEvents(current.events, payload.events),
        };
      });
      if (untilMs === undefined) setAnchors([]);
    } catch (cause) {
      if (!controller.signal.aborted) setError(errorText(cause));
    } finally {
      if (inFlight.current === controller) {
        inFlight.current = null;
        setLoading(false);
      }
    }
  };

  const scan = (event: FormEvent) => {
    event.preventDefault();
    if (parsed && !loading) void load(parsed);
  };

  const perBlock = useMemo(() => (loaded ? blockSeconds(loaded.events, loaded.blockTimeMs) : 1), [loaded]);
  const windows = useMemo(
    () => (loaded ? activityWindows(loaded.events, toBlocks(gap, perBlock), toBlocks(pad, perBlock), perBlock, head) : []),
    [loaded, gap, pad, perBlock, head],
  );
  const newestFirst = useMemo(() => [...windows].reverse(), [windows]);

  const isSelected = (window: ActivityWindow) => anchors.some((block) => block >= window.firstBlock && block <= window.lastBlock);
  const toggle = (window: ActivityWindow) => {
    setAnchors((current) => (isSelected(window)
      ? current.filter((block) => block < window.firstBlock || block > window.lastBlock)
      : [...current, window.firstBlock]));
  };

  const picked = windows.filter(isSelected);
  const pickedSpans = windowSpans(picked);
  const resulting = mergeSpans([...(keepRanges ? currentRanges : []), ...pickedSpans]);
  const total = spanBlocks(resulting);
  const finiteLimit = Number.isFinite(maxBlocks);
  const over = finiteLimit && total > maxBlocks;
  const estimated = picked.some((window) => window.estimated);

  const selectThatFit = () => {
    const base = keepRanges ? currentRanges : [];
    const chosen: ActivityWindow[] = [];
    for (const window of [...windows].sort((a, b) => b.count - a.count)) {
      const trial = spanBlocks(mergeSpans([...base, ...windowSpans([...chosen, window])]));
      if (!finiteLimit || trial <= maxBlocks) chosen.push(window);
    }
    setAnchors(chosen.map((window) => window.firstBlock));
  };

  const submit = () => {
    if (!loaded || picked.length === 0 || over || busy) return;
    onImport(loaded.address, pickedSpans, keepRanges);
  };

  return (
    <Modal
      width="lg"
      title="Import from screener"
      subtitle={`Find when a ${chain.name} wallet was active via ${source}, pick the block windows and add it to the canvas over just those blocks.`}
      onClose={onClose}
      footer={(
        <>
          <span className={cx('mr-auto self-center text-[11px] tabular-nums', over ? 'text-critical' : 'text-text-muted')}>
            {picked.length > 0
              ? `${picked.length} window${picked.length === 1 ? '' : 's'} · ${formatCount(total)} blocks${finiteLimit ? ` of ${formatCount(maxBlocks)}` : ''}${keepRanges && currentRanges.length > 0 ? ' with current ranges' : ''}`
              : 'Pick at least one window'}
          </span>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!loaded || picked.length === 0 || over || busy} onClick={submit}>
            {busy ? 'Adding…' : 'Add to canvas'}
          </Button>
        </>
      )}
    >
      <div className="grid gap-4">
        <form className="flex gap-2" onSubmit={scan}>
          <label className="sr-only" htmlFor="screener-address">Wallet address</label>
          <Input
            id="screener-address"
            className="flex-1 font-mono-ui"
            value={draft}
            invalid={draft.trim().length > 0 && !parsed}
            spellCheck={false}
            autoComplete="off"
            placeholder={`Paste ${chain.name} ${addressHint()}`}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button variant="primary" type="submit" disabled={!parsed || loading}>
            {loading && !loaded ? 'Scanning…' : 'Scan'}
          </Button>
        </form>

        <FormError message={error} />

        {loaded && (
          <>
            <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-xs text-text-secondary">
              <span className="font-mono-ui text-text-primary">{shortAddress(displayAddress(loaded.address), 10, 8)}</span>
              <span>{formatCount(loaded.events.length)} transfers in {formatCount(windows.length)} windows</span>
              <span className="text-text-muted">via {loaded.source}</span>
              {loaded.cutoffMs !== null && (
                <span className="flex items-center gap-2 text-text-muted">
                  read back to {formatTimestamp(Math.floor(loaded.cutoffMs / 1000))}
                  <Button disabled={loading} onClick={() => void load(loaded.address, loaded.cutoffMs ?? undefined)}>
                    {loading ? 'Loading…' : 'Load older'}
                  </Button>
                </span>
              )}
            </div>

            {loaded.events.length === 0 ? (
              <p className="m-0 text-xs text-text-muted">No transfers found for this address.</p>
            ) : (
              <>
                <div className="grid grid-cols-2 gap-3">
                  <Presets label="Merge activity closer than" value={gap} perBlock={perBlock} options={GAP_PRESETS} onChange={setGap} />
                  <Presets label="Margin around each window" value={pad} perBlock={perBlock} options={PAD_PRESETS} onChange={setPad} />
                </div>

                <ActivityStrip windows={windows} isSelected={isSelected} onToggle={toggle} />

                <div className="flex items-center gap-2">
                  <Button onClick={selectThatFit}>Select busiest that fit</Button>
                  <Button onClick={() => setAnchors(windows.map((window) => window.firstBlock))}>All</Button>
                  <Button variant="ghost" disabled={anchors.length === 0} onClick={() => setAnchors([])}>None</Button>
                  <span className="ml-auto">
                    <Checkbox checked={keepRanges} onChange={(event) => setKeepRanges(event.target.checked)}>
                      Keep the canvas's current block ranges
                    </Checkbox>
                  </span>
                </div>

                <ul className="m-0 grid max-h-[320px] list-none gap-px overflow-y-auto rounded-ui-sm border border-hairline p-0">
                  {newestFirst.map((window) => {
                    const on = isSelected(window);
                    return (
                      <li key={window.id}>
                        <label
                          className={cx(
                            'grid cursor-pointer grid-cols-[auto_1fr_auto] items-start gap-x-3 gap-y-0.5 px-3 py-2 text-xs',
                            on ? 'bg-[color-mix(in_srgb,var(--accent)_10%,transparent)]' : 'hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]',
                          )}
                        >
                          <input type="checkbox" className="m-0 mt-0.5 size-[15px] accent-accent" checked={on} onChange={() => toggle(window)} />
                          <span className="grid gap-0.5">
                            <span className="font-mono-ui tabular-nums text-text-primary">
                              #{formatCount(window.from)} – #{formatCount(window.to)}
                              {window.estimated && (
                                <span className="ml-2 font-sans text-[10px] text-text-muted" title="Some token transfers come without a block number; their block is estimated from time, so the window has extra margin.">≈ estimated</span>
                              )}
                            </span>
                            <span className="text-text-muted">
                              {formatTimestamp(window.start)}
                              {window.end - window.start >= 60 && ` – ${formatTimestamp(window.end)}`}
                            </span>
                            <Flows window={window} />
                          </span>
                          <span className="grid justify-items-end gap-0.5 tabular-nums text-text-muted">
                            <span className="text-text-secondary">{window.count} tx</span>
                            <span>{window.incoming} in · {window.outgoing} out</span>
                            <span>{formatCount(window.to - window.from + 1)} blocks</span>
                          </span>
                        </label>
                      </li>
                    );
                  })}
                </ul>

                {over && (
                  <FormError message={`The canvas takes at most ${formatCount(maxBlocks)} blocks; this selection needs ${formatCount(total)}. Pick fewer windows, a smaller margin${keepRanges ? ', or drop the current ranges' : ''}.`} />
                )}
                {estimated && !over && (
                  <p className="m-0 text-[11px] text-text-muted">Windows marked ≈ hold transfers placed by time; they carry an extra margin of about 5 minutes.</p>
                )}
              </>
            )}
          </>
        )}
      </div>
    </Modal>
  );
}
