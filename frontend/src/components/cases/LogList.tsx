import { useCallback, useEffect, useState } from 'react';

import { LOG_PAGE, type LogEntry } from '../../api/cases';
import { actionTitle, logDetails, type LogValue } from '../../lib/caseLog';
import { formatRelative } from '../../lib/format';
import { FormError, errorText } from '../Modal';
import { Badge, Button } from '../ui';

function Value({ value }: { value: LogValue | null }) {
  if (!value) return <span className="text-text-muted">—</span>;
  return value.word ? <span>{value.text}</span> : <span className="break-words" data-no-i18n>{value.text}</span>;
}

export function LogList({ load, revision = 0 }: { load: (before?: number) => Promise<LogEntry[]>; revision?: number }) {
  const [entries, setEntries] = useState<LogEntry[] | null>(null);
  const [more, setMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    load()
      .then((fresh) => {
        if (!alive) return;
        setEntries(fresh);
        setMore(fresh.length === LOG_PAGE);
        setError(null);
      })
      .catch((cause) => alive && setError(errorText(cause)));
    return () => {
      alive = false;
    };
  }, [load, revision]);

  const older = useCallback(async () => {
    const last = entries?.[entries.length - 1];
    if (!last) return;
    try {
      const fresh = await load(last.id);
      setEntries((current) => [...(current ?? []), ...fresh.filter((entry) => !current?.some((known) => known.id === entry.id))]);
      setMore(fresh.length === LOG_PAGE);
    } catch (cause) {
      setError(errorText(cause));
    }
  }, [entries, load]);

  return (
    <div className="grid gap-1">
      <FormError message={error} />
      {entries === null && !error && <p className="m-0 text-xs text-text-muted">Loading…</p>}
      {entries?.length === 0 && <p className="m-0 text-xs text-text-muted">Nothing here yet.</p>}
      <ol className="m-0 grid list-none gap-0 p-0">
        {entries?.map((entry) => (
          <li key={entry.id} className="grid gap-0.5 border-b border-hairline py-1.5 text-xs last:border-b-0">
            <div className="flex flex-wrap items-baseline gap-x-1.5">
              <b className="font-semibold" data-no-i18n>{entry.actor_name}</b>
              {entry.via !== 'session' && (
                <Badge title={entry.via_name ?? undefined}>{entry.via === 'agent' ? 'AI agent' : 'API key'}</Badge>
              )}
              <span className="text-text-secondary">{actionTitle(entry.action)}</span>
              {entry.title && <span className="min-w-0 break-words" data-no-i18n>{entry.title}</span>}
              {entry.details.within && <span className="text-text-muted" data-no-i18n>· {entry.details.within}</span>}
              <time className="ml-auto flex-none text-[11px] text-text-muted" dateTime={entry.at} title={new Date(entry.at).toLocaleString()} data-no-i18n>
                {formatRelative(Date.parse(entry.at) / 1000)}
              </time>
            </div>
            {logDetails(entry).map((detail) => (
              <div key={detail.field} className="flex flex-wrap gap-x-1 pl-2 text-[11px] text-text-secondary">
                <span className="text-text-muted">{detail.field}</span>
                {entry.details.changes && <><Value value={detail.before} /><span aria-hidden="true">→</span></>}
                <Value value={detail.after} />
              </div>
            ))}
          </li>
        ))}
      </ol>
      {more && <Button variant="ghost" className="h-7 justify-self-start px-2 text-xs" onClick={() => void older()}>Show older</Button>}
    </div>
  );
}
