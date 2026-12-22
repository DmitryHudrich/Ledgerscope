import { useCallback, useEffect, useMemo, useState } from 'react';

import { labelApi, labelOwnerName, type Me, type UserLabel } from '../../api/account';
import { chunked } from '../../lib/bulk';
import { formatCount } from '../../lib/format';
import { BulkLabels } from '../account/BulkLabels';
import { CopyAddress } from '../CopyAddress';
import { errorText } from '../Modal';
import { Button, Input, PanelSection, PanelTitle } from '../ui';
import { addressName, isLabelHidden } from '../../lib/labelDisplay';

interface Props {
  me: Me | null;
  chainId: number | null;
  addresses: string[];
  readOnly: boolean;
  onSignIn: () => void;
  onChanged: (labels: Map<string, UserLabel[]>) => void;
}

const PREVIEW = 8;

export function MultiLabels({ me, chainId, addresses, readOnly, onSignIn, onChanged }: Props) {
  const [labels, setLabels] = useState<Map<string, UserLabel[]>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [editValue, setEditValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const addressKey = useMemo(() => addresses.join('|'), [addresses]);

  const load = useCallback(async () => {
    const next = new Map<string, UserLabel[]>();
    if (!me || chainId === null) return next;
    for (const part of chunked(addresses)) {
      for (const label of await labelApi.list(chainId, part)) {
        const key = label.address.toLowerCase();
        next.set(key, [...(next.get(key) ?? []), label]);
      }
    }
    return next;
  }, [addresses, chainId, me]);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    setEditing(null);
    load()
      .then((next) => { if (!cancelled) setLabels(next); })
      .catch((cause) => { if (!cancelled) setError(errorText(cause)); });
    return () => { cancelled = true; };
  }, [addressKey, load]);

  const labeled = useMemo(
    () => addresses.filter((address) => (labels.get(address.toLowerCase())?.length ?? 0) > 0),
    [addresses, labels],
  );

  if (readOnly) return null;

  const absorb = (fresh: Map<string, UserLabel[]>) => {
    setLabels((current) => {
      const next = new Map(current);
      for (const [key, value] of fresh) next.set(key, value);
      return next;
    });
    onChanged(fresh);
  };

  const attempt = async (address: string, work: () => Promise<void>) => {
    if (chainId === null) return;
    setBusy(true);
    setError(null);
    try {
      await work();
      absorb(new Map([[address.toLowerCase(), await labelApi.list(chainId, [address])]]));
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const shown = showAll ? labeled : labeled.slice(0, PREVIEW);

  return (
    <>
      <BulkLabels me={me} chainId={chainId} addresses={addresses} readOnly={readOnly} onSignIn={onSignIn} onChanged={absorb} />
      {me && labeled.length > 0 && (
        <PanelSection>
          <PanelTitle>Your labels · {formatCount(labeled.length)} of {formatCount(addresses.length)} wallets</PanelTitle>
          <div className="grid gap-1.5">
            {shown.map((address) => (
              <div key={address} className="grid gap-1 rounded-ui-sm border border-hairline px-2 py-1.5">
                <div className="flex items-center gap-1 font-mono-ui text-[11px] text-text-secondary">
                  <span className="min-w-0 flex-1 truncate" title={address}>{addressName(address, 10, 6)}</span>
                  <CopyAddress address={address} />
                </div>
                {(labels.get(address.toLowerCase()) ?? []).filter((label) => !isLabelHidden(address, label.value, chainId)).map((label) => (
                  <div key={label.id} className="group grid gap-0.5">
                    {editing === label.id ? (
                      <form
                        className="flex gap-1.5"
                        onSubmit={(event) => {
                          event.preventDefault();
                          void attempt(address, async () => {
                            await labelApi.update(label.id, editValue, label.note);
                            setEditing(null);
                          });
                        }}
                      >
                        <Input className="h-7 min-w-0 flex-1 text-xs" maxLength={64} value={editValue} autoFocus onChange={(event) => setEditValue(event.target.value)} />
                        <Button type="submit" className="h-7 px-2 text-xs" disabled={busy}>Save</Button>
                      </form>
                    ) : (
                      <div className="flex items-center gap-2">
                        <span className="min-w-0 flex-1 truncate text-[13px] font-medium">{label.value}</span>
                        <span className="text-[10px] uppercase tracking-[0.06em] text-text-muted">{labelOwnerName(label)}</span>
                        {label.writable && (
                          <span className="flex gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100">
                            <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => { setEditing(label.id); setEditValue(label.value); }}>Edit</Button>
                            <Button variant="ghost" className="h-6 px-1.5 text-[11px] text-critical" disabled={busy} onClick={() => void attempt(address, () => labelApi.delete(label.id))}>Delete</Button>
                          </span>
                        )}
                      </div>
                    )}
                    {label.note && editing !== label.id && <span className="text-[11px] text-text-secondary">{label.note}</span>}
                  </div>
                ))}
              </div>
            ))}
            {labeled.length > PREVIEW && (
              <Button variant="ghost" className="h-6 justify-start px-1.5 text-[11px]" onClick={() => setShowAll(!showAll)}>
                {showAll ? 'Show fewer' : `Show all ${formatCount(labeled.length)}`}
              </Button>
            )}
          </div>
          {error && <p className="mb-0 mt-2 text-[11px] text-critical" role="alert">{error}</p>}
        </PanelSection>
      )}
    </>
  );
}
