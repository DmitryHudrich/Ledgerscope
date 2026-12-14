import { useState, type FormEvent } from 'react';

import { labelApi, type Me, type UserLabel } from '../../api/account';
import { scopeRequest } from '../../api/registry';
import { chunked } from '../../lib/bulk';
import { ScopePicker, ShareTeams } from '../registry/common';
import { Button, Input, PanelSection, PanelTitle, cx, focusRing } from '../ui';

const BATCH = 5000;

interface Props {
  me: Me | null;
  chainId: number | null;
  addresses: string[];
  readOnly: boolean;
  onSignIn: () => void;
  onChanged: (labels: Map<string, UserLabel[]>) => void;
}

export function BulkLabels({ me, chainId, addresses, readOnly, onSignIn, onChanged }: Props) {
  const [value, setValue] = useState('');
  const [note, setNote] = useState('');
  const [owner, setOwner] = useState('user');
  const [shared, setShared] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  if (readOnly) return null;

  if (!me) {
    return (
      <PanelSection>
        <PanelTitle>Your labels</PanelTitle>
        <p className="m-0 text-xs text-text-secondary">
          <button type="button" className={cx('cursor-pointer text-accent underline-offset-2 hover:underline', focusRing)} onClick={onSignIn}>Sign in</button>{' '}
          to label the selected addresses.
        </p>
      </PanelSection>
    );
  }

  const refresh = async (chain: number) => {
    const fresh = new Map<string, UserLabel[]>(addresses.map((address) => [address.toLowerCase(), []]));
    for (const part of chunked(addresses)) {
      for (const label of await labelApi.list(chain, part)) {
        const key = label.address.toLowerCase();
        fresh.set(key, [...(fresh.get(key) ?? []), label]);
      }
    }
    onChanged(fresh);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (chainId === null || !value.trim()) return;
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      const scope = scopeRequest(owner);
      let done = 0;
      const failed: string[] = [];
      for (let start = 0; start < addresses.length; start += BATCH) {
        const batch = await labelApi.createMany(chainId, addresses.slice(start, start + BATCH), value, note, scope, shared);
        done += batch.created.length;
        failed.push(...batch.failed.map((item) => item.error));
      }
      if (done > 0) {
        setValue('');
        setNote('');
        await refresh(chainId);
      }
      if (failed.length > 0) setError(`Labeled ${done}, ${failed.length} not labeled: ${[...new Set(failed)].slice(0, 3).join('; ')}`);
      else setStatus(`Labeled ${done} addresses`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <PanelSection>
      <PanelTitle>Label all selected</PanelTitle>
      <form className="grid gap-1.5" onSubmit={(event) => void submit(event)}>
        <div className="flex gap-1.5">
          <Input className="h-8 min-w-0 flex-1 text-xs" placeholder={`Add a label to ${addresses.length} addresses`} maxLength={64} value={value} onChange={(event) => setValue(event.target.value)} />
          <Button type="submit" className="h-8" disabled={busy || !value.trim() || chainId === null}>{busy ? 'Adding…' : 'Add'}</Button>
        </div>
        {value.trim() && (
          <>
            <Input className="h-8 text-xs" placeholder="Note, optional" maxLength={500} value={note} onChange={(event) => setNote(event.target.value)} />
            <ScopePicker me={me} value={owner} onChange={setOwner} label="Who sees this label" />
            <ShareTeams scope={owner} value={shared} onChange={setShared} />
          </>
        )}
        {status && <p className="m-0 text-[11px] text-text-secondary" role="status">{status}</p>}
        {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      </form>
    </PanelSection>
  );
}
