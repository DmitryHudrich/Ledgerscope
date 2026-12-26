import { useCallback, useEffect, useMemo, useState } from 'react';

import { riskApi, type Watch, type WatchEvent, type WatchKind } from '../api/risk';
import { displayAddress, parseAddressInput } from '../lib/chain';
import { formatUnits, parseWei, shortAddress } from '../lib/format';
import { categoryTitle } from '../lib/risk';
import { FormError, errorText } from './Modal';
import { Button, Input } from './ui';

const KIND_TITLE: Record<WatchKind, string> = {
  moved_out: 'Funds left',
  moved_in: 'Funds arrived',
  reached_service: 'Funds went to a service',
  listed: 'The address got listed',
};
const SHOWN = 30;

interface Props {
  caseId: string | null;
  chainId: number | null;
  selected: string[];
  editable: boolean;
}

export function Watches({ caseId, chainId, selected, editable }: Props) {
  const [watches, setWatches] = useState<Watch[] | null>(null);
  const [events, setEvents] = useState<WatchEvent[]>([]);
  const [address, setAddress] = useState('');
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    const [found, seen] = await Promise.all([riskApi.watches(caseId), riskApi.watchEvents(caseId)]);
    setWatches(found);
    setEvents(seen);
  }, [caseId]);

  useEffect(() => {
    let alive = true;
    const refresh = () => load().catch((cause) => alive && setError(errorText(cause)));
    void refresh();
    const timer = window.setInterval(() => void refresh(), 60_000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [load]);

  const act = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      await load();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };
  const typed = parseAddressInput(address);
  const byId = useMemo(() => new Map((watches ?? []).map((watch) => [watch.id, watch])), [watches]);
  const add = (addresses: string[]) => act(async () => {
    if (chainId === null) return;
    await riskApi.watch(caseId, chainId, addresses, note);
    setAddress('');
    setNote('');
  });

  return (
    <div className="grid gap-2">
      {editable && chainId !== null && (
        <form
          className="grid gap-1.5"
          onSubmit={(event) => {
            event.preventDefault();
            if (typed && !busy) void add([typed]);
          }}
        >
          <Input placeholder="Address to watch" className="font-mono-ui" value={address} onChange={(event) => setAddress(event.target.value)} />
          <Input placeholder="Why it is watched" maxLength={500} value={note} onChange={(event) => setNote(event.target.value)} />
          <div className="flex flex-wrap gap-1.5">
            <Button type="submit" variant="primary" className="h-7 px-2 text-xs" disabled={busy || !typed}>Watch</Button>
            {selected.length > 0 && <Button className="h-7 px-2 text-xs" disabled={busy} onClick={() => void add(selected)}>{`Watch ${selected.length} selected`}</Button>}
          </div>
        </form>
      )}
      <FormError message={error} />
      {watches?.length === 0 && <p className="m-0 text-xs text-text-muted">Nothing is watched. A watched address reports when its funds move, reach a service, or it gets frozen or sanctioned.</p>}
      {events.length > 0 && (
        <ul className="m-0 grid list-none gap-1.5 p-0">
          {events.slice(0, SHOWN).map((event) => {
            const watch = byId.get(event.watch_id);
            return (
              <li key={event.id} className="grid gap-0.5 border-l-2 border-accent pl-2 text-[11px]" title={`${event.source.kind}:${event.source.name}`}>
                <span className="flex justify-between gap-2">
                  <span className={event.kind === 'listed' || event.kind === 'reached_service' ? 'font-medium text-critical' : 'font-medium'}>{KIND_TITLE[event.kind]}</span>
                  <span className="text-text-muted" data-no-i18n>{new Date(event.at).toLocaleString()}</span>
                </span>
                <span className="font-mono-ui text-text-secondary" data-no-i18n>
                  {watch ? shortAddress(watch.address) : ''}
                  {event.counterparty && ` ${event.kind === 'moved_in' ? '←' : '→'} ${shortAddress(event.counterparty)}`}
                  {event.amount && ` · ${formatUnits(parseWei(event.amount), event.decimals)} ${event.symbol}`}
                </span>
                {event.category && <span className="text-text-muted"><span>{categoryTitle(event.category)}</span>{event.note && <span data-no-i18n> · {event.note}</span>}</span>}
              </li>
            );
          })}
        </ul>
      )}
      {(watches ?? []).map((watch) => (
        <div key={watch.id} className="flex items-start gap-1.5 border-t border-hairline pt-1.5 text-[11px]">
          <span className="min-w-0 flex-1">
            <span className="block truncate font-mono-ui" title={displayAddress(watch.address)} data-no-i18n>{shortAddress(watch.address)}{watch.note && ` · ${watch.note}`}</span>
            <span className="block text-text-muted">{watch.checked_at ? <><span>Checked</span> <span data-no-i18n>{new Date(watch.checked_at).toLocaleString()}</span></> : 'Not checked yet'}</span>
            {watch.error && <span className="block text-series-focus">{watch.error}</span>}
          </span>
          {editable && <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={busy} onClick={() => void act(() => riskApi.unwatch(caseId, watch.id))}>Stop</Button>}
        </div>
      ))}
    </div>
  );
}
