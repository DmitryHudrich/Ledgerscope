import { useState, type FormEvent } from 'react';

import { canEditTeam, labelApi, type Me, type UserLabel } from '../../api/account';
import { chunked, outcomeText, runBulk } from '../../lib/bulk';
import { Button, Input, PanelSection, PanelTitle, cx, focusRing } from '../ui';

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

  const teams = me.teams.filter((team) => canEditTeam(team.role));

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
      const ownerRequest = owner === 'user' ? { kind: 'user' as const } : { kind: 'team' as const, team_id: owner };
      const outcome = await runBulk(addresses, (address) => labelApi.create(chainId, address, value, note, ownerRequest));
      if (outcome.done > 0) {
        setValue('');
        setNote('');
        await refresh(chainId);
      }
      if (outcome.failed.length > 0) setError(outcomeText(outcome, 'labeled'));
      else setStatus(`Labeled ${outcome.done} addresses`);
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
            {teams.length > 0 && (
              <select
                className={cx('h-8 cursor-pointer rounded-ui-sm border border-hairline bg-plane px-2 text-xs hover:border-hairline-strong', focusRing)}
                value={owner}
                aria-label="Who sees this label"
                onChange={(event) => setOwner(event.target.value)}
              >
                <option value="user">Only me</option>
                {teams.map((team) => <option key={team.id} value={team.id}>Team · {team.name}</option>)}
              </select>
            )}
          </>
        )}
        {status && <p className="m-0 text-[11px] text-text-secondary" role="status">{status}</p>}
        {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      </form>
    </PanelSection>
  );
}
