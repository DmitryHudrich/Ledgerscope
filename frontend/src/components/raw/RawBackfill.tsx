import { useCallback, useEffect, useState } from 'react';

import { cancelBackfill, fetchBackfill, startBackfill, type Backfill } from '../../api/raw';
import { FormError, errorText } from '../Modal';
import { Button, PanelTitle } from '../ui';
import { BackfillProgress } from './BackfillProgress';
import { flag, useStored } from '../../lib/stored';

interface Props {
  chains: Array<{ chain_id: number; name: string }>;
  chainId: number | null;
}

const INPUT = 'h-8 w-full min-w-0 rounded-ui-sm border border-hairline bg-surface-1 px-2 text-xs';

export function RawBackfill({ chains, chainId }: Props) {
  const [chain, setChain] = useState<number | null>(chainId ?? chains[0]?.chain_id ?? null);
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [traces, setTraces] = useStored('backfill.traces', false, flag);
  const [dataset, setDataset] = useStored('backfill.dataset', false, flag);
  const [status, setStatus] = useState<Backfill | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (chain === null) return;
    try {
      setStatus(await fetchBackfill(chain));
    } catch (cause) {
      setError(errorText(cause));
    }
  }, [chain]);

  useEffect(() => {
    setStatus(null);
    setError(null);
    void load();
  }, [load]);

  const running = status?.running ?? false;
  const current = status && status.chain_id === chain ? status : null;
  const datasetAvailable = current?.dataset_available ?? false;
  const tracesAvailable = (dataset && datasetAvailable ? current?.dataset_traces_available : current?.traces_available) ?? false;

  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => void load(), 1500);
    return () => window.clearInterval(timer);
  }, [running, load]);

  const first = Number(from);
  const last = Number(to);
  const valid = from !== '' && to !== '' && Number.isSafeInteger(first) && Number.isSafeInteger(last) && first >= 0 && last >= first;

  const start = async () => {
    if (chain === null || !valid) return;
    setError(null);
    try {
      setStatus(await startBackfill(chain, first, last, traces && tracesAvailable, dataset && datasetAvailable));
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  return (
    <section className="grid gap-2 border-t border-hairline pt-4">
      <PanelTitle className="mb-0">Raw data</PanelTitle>
      <p className="m-0 text-[11px] text-text-muted">New blocks are stored with everything the node sends. Load the data for blocks indexed earlier here; blocks that already have it are skipped.</p>
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
        <label className="grid gap-1 text-[11px] text-text-muted">
          Chain
          <select className={INPUT} value={chain ?? ''} onChange={(event) => setChain(Number(event.target.value))}>
            {chains.map((item) => <option key={item.chain_id} value={item.chain_id}>{item.name}</option>)}
          </select>
        </label>
        <label className="grid gap-1 text-[11px] text-text-muted">
          From block
          <input className={INPUT} inputMode="numeric" value={from} onChange={(event) => setFrom(event.target.value.replace(/\D/g, ''))} />
        </label>
        <label className="grid gap-1 text-[11px] text-text-muted">
          To block
          <input className={INPUT} inputMode="numeric" value={to} onChange={(event) => setTo(event.target.value.replace(/\D/g, ''))} />
        </label>
      </div>
      {tracesAvailable && (
        <label className="flex items-center gap-2 text-xs">
          <input type="checkbox" className="accent-accent" checked={traces} onChange={(event) => setTraces(event.target.checked)} />
          Internal transfers (from nodes this needs debug tracing)
        </label>
      )}
      {datasetAvailable && (
        <label className="flex items-center gap-2 text-xs">
          <input type="checkbox" className="accent-accent" checked={dataset} onChange={(event) => setDataset(event.target.checked)} />
          Take from the AWS dataset (Ethereum, no archive node needed)
        </label>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" disabled={!valid || running} onClick={() => void start()}>Load data</Button>
        {running && chain !== null && (
          <Button onClick={() => void cancelBackfill(chain).then(load).catch((cause) => setError(errorText(cause)))}>Stop</Button>
        )}
        {status && status.total > 0 && <BackfillProgress status={status} />}
      </div>
      <FormError message={error} />
    </section>
  );
}
