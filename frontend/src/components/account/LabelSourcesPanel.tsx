import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { ChainInfo } from '../../api/types';
import { labelSourceApi, type LabelSources } from '../../api/account';
import type { LabelFetch } from '../../lib/useLabelFetch';
import { displayAddress } from '../../lib/chain';
import { formatRelative } from '../../lib/format';
import { CopyAddress } from '../CopyAddress';
import { IconSearch } from '../Icons';
import { FormError, errorText } from '../Modal';
import { Button, Checkbox, PanelSection, PanelTitle, cx, focusRing } from '../ui';
import { addressName, isLabelHidden } from '../../lib/labelDisplay';

interface Props {
  chains: ChainInfo[];
  chainId: number | null;
  canvasAddresses: string[];
  selectedAddresses: string[];
  labelFetch: LabelFetch;
}

const PAGE = 200;

type Confirming = 'all' | 'provider' | null;

const selectClass = cx(
  'h-[30px] w-full cursor-pointer rounded-ui-sm border border-hairline bg-plane px-2 text-xs text-inherit hover:border-hairline-strong',
  focusRing,
);

export function LabelSourcesPanel({ chains, chainId, canvasAddresses, selectedAddresses, labelFetch }: Props) {
  const [data, setData] = useState<LabelSources | null>(null);
  const [provider, setProvider] = useState('');
  const [query, setQuery] = useState('');
  const [limit, setLimit] = useState(PAGE);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [pick, setPick] = useState('');
  const [confirming, setConfirming] = useState<Confirming>(null);
  const [error, setError] = useState<string | null>(null);
  const wasRunning = useRef(false);

  const chainName = chains.find((chain) => chain.chain_id === chainId)?.name ?? '';

  const reload = useCallback(async () => {
    if (chainId === null) return;
    try {
      const next = await labelSourceApi.list(chainId, { provider: provider || undefined, q: query.trim() || undefined, limit });
      setData(next);
      setError(null);
    } catch (cause) {
      setError(errorText(cause));
      setData((current) => current ?? { chain_id: chainId, total: 0, providers: [], labels: [], progress: labelFetch.progress });
    }
  }, [chainId, provider, query, limit]);

  useEffect(() => {
    setData(null);
    setSelected(new Set());
    setProvider('');
    setPick('');
    setLimit(PAGE);
    setConfirming(null);
  }, [chainId]);

  useEffect(() => {
    const timer = window.setTimeout(() => void reload(), query ? 250 : 0);
    return () => window.clearTimeout(timer);
  }, [reload, query]);

  const progress = labelFetch.progress;
  const running = progress.running;

  useEffect(() => {
    if (wasRunning.current && !running) void reload();
    wasRunning.current = running;
  }, [running, reload]);

  const refetchable = useMemo(() => (data?.providers ?? []).filter((item) => item.refetchable), [data]);
  const effectivePick = pick || refetchable[0]?.name || '';

  const groups = useMemo(() => {
    const byAddress = new Map<string, LabelSources['labels']>();
    for (const label of data?.labels ?? []) {
      if (isLabelHidden(label.address, label.value)) continue;
      const list = byAddress.get(label.address);
      if (list) list.push(label);
      else byAddress.set(label.address, [label]);
    }
    return [...byAddress.entries()];
  }, [data]);

  const chosen = [...new Set([...selectedAddresses, ...selected])];

  if (chainId === null) {
    return (
      <PanelSection>
        <p className="m-0 text-[13px] text-text-muted">Pick a blockchain first.</p>
      </PanelSection>
    );
  }

  const toggle = (address: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(address)) next.delete(address);
      else next.add(address);
      return next;
    });
  };

  const allShown = groups.length > 0 && groups.every(([address]) => selected.has(address));
  const toggleShown = () => {
    setSelected((current) => {
      const next = new Set(current);
      for (const [address] of groups) {
        if (allShown) next.delete(address);
        else next.add(address);
      }
      return next;
    });
  };

  const start = async (addresses: string[], provider?: string) => {
    setConfirming(null);
    await labelFetch.fetchLabels(addresses, { force: true, provider });
  };

  const total = data?.providers.reduce((sum, item) => sum + item.labels, 0) ?? 0;
  const percent = progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0;

  return (
    <>
      <PanelSection>
        <PanelTitle>Labels of {chainName || 'the chain'}</PanelTitle>
        <p className="m-0 mb-2 text-xs text-text-muted">
          Every label shows where it came from. New canvas addresses are asked automatically in the background (see View settings). Asking again covers every address on the canvas, empty answers included.
        </p>
        <label className="mb-2 flex h-[30px] items-center gap-2 rounded-ui-sm border border-hairline bg-plane px-2 text-text-muted focus-within:border-accent">
          <IconSearch size={14} />
          <input
            className="h-full min-w-0 flex-1 bg-transparent text-xs text-text-primary outline-none placeholder:text-text-muted"
            placeholder="Search label or address"
            value={query}
            onChange={(event) => { setQuery(event.target.value); setLimit(PAGE); }}
          />
        </label>
        <select
          className={selectClass}
          aria-label="Provider"
          value={provider}
          onChange={(event) => { setProvider(event.target.value); setLimit(PAGE); }}
        >
          <option value="">All providers ({total})</option>
          {(data?.providers ?? []).map((item) => (
            <option key={item.name} value={item.name}>{item.name} ({item.labels})</option>
          ))}
        </select>
      </PanelSection>

      <PanelSection>
        <PanelTitle>Ask again</PanelTitle>
        <div className="grid gap-2">
          <Button className="h-7 px-2 text-xs" disabled={running || chosen.length === 0} title="Addresses selected on the canvas and ticked in the list below" onClick={() => void start(chosen)}>
            Refetch selected ({chosen.length})
          </Button>
          {confirming === 'all' ? (
            <div className="grid gap-1.5 rounded-ui-sm border border-hairline p-2">
              <span className="text-xs text-text-secondary">Ask again every address on this canvas, even the ones asked before?</span>
              <div className="flex gap-2">
                <Button variant="primary" className="h-7 flex-1 px-2 text-xs" onClick={() => void start(canvasAddresses)}>Refetch canvas</Button>
                <Button className="h-7 px-2 text-xs" onClick={() => setConfirming(null)}>Cancel</Button>
              </div>
            </div>
          ) : (
            <Button className="h-7 px-2 text-xs" disabled={running || refetchable.length === 0 || canvasAddresses.length === 0} onClick={() => setConfirming('all')}>Refetch all canvas addresses ({canvasAddresses.length})</Button>
          )}
          {refetchable.length > 0 && (
            <div className="grid gap-1.5">
              <select
                className={selectClass}
                aria-label="Provider to ask again"
                value={effectivePick}
                onChange={(event) => { setPick(event.target.value); setConfirming(null); }}
              >
                {refetchable.map((item) => <option key={item.name} value={item.name}>{item.name}</option>)}
              </select>
              {confirming === 'provider' ? (
                <div className="flex gap-2">
                  <Button variant="primary" className="h-7 flex-1 px-2 text-xs" onClick={() => void start(canvasAddresses, effectivePick)}>
                    Ask {effectivePick} again
                  </Button>
                  <Button className="h-7 px-2 text-xs" onClick={() => setConfirming(null)}>Cancel</Button>
                </div>
              ) : (
                <Button className="h-7 px-2 text-xs" disabled={running || !effectivePick || canvasAddresses.length === 0} onClick={() => setConfirming('provider')}>Refetch canvas from provider</Button>
              )}
            </div>
          )}
        </div>
        {(progress.running || progress.total > 0) && (
          <div className="mt-2 grid gap-1" role="status">
            <div className="flex items-center justify-between text-xs text-text-secondary">
              <span>
                {progress.running ? 'Asking' : 'Asked'} {progress.provider ?? 'the provider'}: {progress.done} of {progress.total}
                {progress.failed > 0 ? ` · ${progress.failed} could not be asked` : ''}
              </span>
              <span>{percent}%</span>
            </div>
            <div className="h-1.5 overflow-hidden rounded-full bg-[color-mix(in_srgb,var(--text-primary)_10%,transparent)]">
              <div className="h-full bg-accent [transition:width_200ms_ease]" style={{ width: `${percent}%` }} />
            </div>
            {progress.note && <div className="text-xs text-text-muted">{progress.note}</div>}
          </div>
        )}
        <FormError message={error ?? labelFetch.error} />
      </PanelSection>

      <PanelSection>
        <PanelTitle>{data ? `Labels (${data.total})` : 'Labels'}</PanelTitle>
        {data === null && <p className="m-0 text-[13px] text-text-muted">Loading…</p>}
        {data !== null && groups.length === 0 && (
          <p className="m-0 py-3 text-center text-[13px] text-text-muted">
            {query || provider ? 'Nothing matches.' : 'No provider labels stored for this chain yet.'}
          </p>
        )}
        {groups.length > 0 && (
          <Checkbox checked={allShown} onChange={toggleShown}>Select all shown ({groups.length} addresses)</Checkbox>
        )}
        <div className="grid gap-1">
          {groups.map(([address, labels]) => (
            <div key={address} className="grid gap-1 rounded-ui-sm px-1.5 py-1.5 hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
              <div className="flex items-center gap-1.5">
                <input
                  type="checkbox"
                  className={cx('m-0 size-[15px] accent-accent', focusRing)}
                  aria-label={`Select ${displayAddress(address)}`}
                  checked={selected.has(address)}
                  onChange={() => toggle(address)}
                />
                <span className="font-mono-ui text-[11px] text-text-muted" title={displayAddress(address)}>
                  {addressName(address, 8, 6)}
                </span>
                <CopyAddress address={address} className="ml-0.5" />
              </div>
              <div className="grid gap-1 pl-[21px]">
                {labels.map((label) => (
                  <div key={`${label.source}:${label.value}`}>
                    <div className="truncate text-[13px] font-medium">{label.value}</div>
                    <div className="text-[11px] text-text-muted">
                      from {label.source}{label.fetched_at ? ` · asked ${formatRelative(label.fetched_at)}` : ' · local file'}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ))}
        </div>
        {data !== null && data.total > data.labels.length && (
          <Button className="mt-2 h-7 w-full text-xs" onClick={() => setLimit((current) => current + PAGE)}>
            Show more ({data.labels.length} of {data.total})
          </Button>
        )}
      </PanelSection>
    </>
  );
}
