import { useCallback, useEffect, useState, type FormEvent } from 'react';

import type { Share, ShareAccess } from '../../api/account';
import { caseApi } from '../../api/cases';
import { FormError, errorText } from '../Modal';
import { Select } from '../registry/common';
import { Button, Input } from '../ui';

export function Guests({ caseId, personal, closed }: { caseId: string; personal: boolean; closed: boolean }) {
  const [guests, setGuests] = useState<Share[] | null>(null);
  const [email, setEmail] = useState('');
  const [access, setAccess] = useState<ShareAccess>('view');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => setGuests(await caseApi.guests(caseId)), [caseId]);
  useEffect(() => {
    reload().catch((cause) => setError(errorText(cause)));
  }, [reload]);

  const attempt = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      await reload();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };
  const invite = (event: FormEvent) => {
    event.preventDefault();
    void attempt(async () => {
      await caseApi.invite(caseId, email, access);
      setEmail('');
    });
  };

  return (
    <div className="grid gap-2">
      <p className="m-0 text-[11px] text-text-muted">
        {personal
          ? 'A guest sees this case, its canvases, comments and case labels. Your personal labels and other cases stay hidden.'
          : 'A guest sees this case, its canvases, comments and case labels. Team labels, other cases and the team members stay hidden.'}
      </p>
      <p className="m-0 text-[11px] text-text-muted">Notes, drawings and group names on the canvases are visible to guests.</p>
      {closed && <p className="m-0 text-[11px] text-text-muted">The case is closed: guests can only look.</p>}
      <form className="grid gap-1.5" onSubmit={invite}>
        <Input type="email" placeholder="Their account email" aria-label="Their account email" value={email} onChange={(event) => setEmail(event.target.value)} />
        <div className="flex gap-1.5">
          <Select className="min-w-0 flex-1" aria-label="Access" value={access} onChange={(event) => setAccess(event.target.value as ShareAccess)}>
            <option value="view">Views and comments</option>
            <option value="edit">Also edits canvases</option>
          </Select>
          <Button type="submit" variant="primary" className="h-8" disabled={busy || !email.trim()}>Invite</Button>
        </div>
      </form>
      <FormError message={error} />
      {guests?.length === 0 && <p className="m-0 text-xs text-text-muted">No guests in this case.</p>}
      {guests?.map((guest) => (
        <div key={guest.user.id} className="grid gap-1 rounded-ui-sm border border-hairline px-2 py-1.5 text-xs">
          <span className="min-w-0" data-no-i18n>
            <span className="block truncate font-medium">{guest.user.name}</span>
            <span className="block truncate text-[11px] text-text-muted">{guest.user.email}</span>
          </span>
          <span className="flex gap-1.5">
            <Select
              className="h-7 min-w-0 flex-1"
              aria-label={`Access of ${guest.user.name}`}
              value={guest.access}
              disabled={busy}
              onChange={(event) => void attempt(() => caseApi.invite(caseId, guest.user.email, event.target.value as ShareAccess))}
            >
              <option value="view">Views and comments</option>
              <option value="edit">Also edits canvases</option>
            </Select>
            <Button variant="ghost" className="h-7 px-2 text-xs" disabled={busy} onClick={() => void attempt(() => caseApi.dismiss(caseId, guest.user.id))}>Remove</Button>
          </span>
        </div>
      ))}
    </div>
  );
}
