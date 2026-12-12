import { useCallback, useEffect, useState } from 'react';

import { ApiError } from '../../api/client';
import type { Me } from '../../api/account';
import { humanize, registryApi, type Claim, type ClaimStatus } from '../../api/registry';
import { formatRelative } from '../../lib/format';
import { FormError, Modal, errorText } from '../Modal';
import { Button, Input, cx, focusRing } from '../ui';
import { ScopeTag, percent } from './common';

interface Props {
  me: Me;
  onOpenEntity: (id: string) => void;
  onClose: () => void;
}

function describe(claim: Claim): string {
  const payload = claim.claim.payload as Record<string, unknown>;
  const provenance = (payload.provenance ?? {}) as Record<string, unknown>;
  const method = typeof provenance.method === 'string' ? humanize(provenance.method) : '';
  if (claim.claim.kind === 'fact') {
    return `${String(payload.field)} = ${String(payload.value)}${method ? ` · ${method}` : ''}`;
  }
  if (claim.claim.kind === 'relation') {
    return `${humanize(String(payload.kind))} another entity${method ? ` · ${method}` : ''}`;
  }
  const target = (payload.target ?? {}) as Record<string, unknown>;
  const where = target.type === 'cluster' ? `cluster ${String(target.cluster_id)}` : `${String(target.address)} on chain ${String(target.chain_id)}`;
  return `${where}${method ? ` · ${method}` : ''}`;
}

function entityOf(claim: Claim): string | null {
  const payload = claim.claim.payload as Record<string, unknown>;
  const id = payload.entity_id ?? payload.from_entity;
  return typeof id === 'string' ? id : null;
}

export function ClaimsDialog({ me, onOpenEntity, onClose }: Props) {
  const [status, setStatus] = useState<ClaimStatus>('pending');
  const [claims, setClaims] = useState<Claim[] | null>(null);
  const [cursor, setCursor] = useState<string | null>(null);
  const [note, setNote] = useState('');
  const [conflict, setConflict] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    const page = await registryApi.claims(status);
    setClaims(page.items);
    setCursor(page.next_cursor);
  }, [status]);

  useEffect(() => {
    setClaims(null);
    reload().catch((cause) => setError(errorText(cause)));
  }, [reload]);

  const decide = async (claim: Claim, accept: boolean, acceptConflict = false) => {
    setBusy(true);
    setError(null);
    try {
      if (accept) await registryApi.acceptClaim(claim.id, note, acceptConflict);
      else await registryApi.rejectClaim(claim.id, note);
      setConflict(null);
      await reload();
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 409 && cause.message.includes('accept_conflict')) {
        setConflict(claim.id);
      }
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal title="Review queue" subtitle="Claims from collectors, providers and agents wait here until someone with write access decides." onClose={onClose} width="lg">
      <div className="grid grid-cols-[minmax(0,1fr)] gap-3">
        <div className="flex items-center gap-1">
          {(['pending', 'accepted', 'rejected'] as ClaimStatus[]).map((item) => (
            <Button key={item} variant="ghost" aria-pressed={status === item} className="h-7 text-xs" onClick={() => setStatus(item)}>
              {humanize(item)}
            </Button>
          ))}
          <span className="flex-1" />
          {status === 'pending' && (
            <Input className="h-7 w-64 text-xs" placeholder="Decision note, optional" value={note} onChange={(event) => setNote(event.target.value)} />
          )}
        </div>
        <FormError message={error} />
        {claims === null && <p className="m-0 text-[13px] text-text-muted">Loading…</p>}
        {claims?.length === 0 && <p className="m-0 py-6 text-center text-[13px] text-text-muted">Nothing here.</p>}
        <div className="grid grid-cols-[minmax(0,1fr)] gap-1">
          {claims?.map((claim) => {
            const entity = entityOf(claim);
            return (
              <div key={claim.id} className="grid grid-cols-[minmax(0,1fr)] gap-1 rounded-ui-sm border border-hairline px-2.5 py-2 text-xs">
                <div className="flex items-center gap-2">
                  <span className="font-medium">{humanize(claim.claim.kind)}</span>
                  <span className="min-w-0 flex-1 truncate text-text-secondary">{describe(claim)}</span>
                  <span className="tabular-nums text-text-muted">{percent(claim.confidence)}</span>
                </div>
                <div className="flex flex-wrap items-center gap-x-2 text-[11px] text-text-muted">
                  <span>{claim.source_kind} · {claim.source_name}</span>
                  <span>· {formatRelative(Date.parse(claim.created_at) / 1000)}</span>
                  <ScopeTag scope={claim.scope} me={me} />
                  {entity && (
                    <button type="button" className={cx('cursor-pointer text-accent hover:underline', focusRing)} onClick={() => onOpenEntity(entity)}>
                      open entity
                    </button>
                  )}
                  {claim.decision_note && <span>· “{claim.decision_note}”</span>}
                </div>
                {claim.status === 'pending' && (
                  <div className="flex gap-1.5">
                    <Button variant="primary" className="h-7 text-xs" disabled={busy} onClick={() => void decide(claim, true)}>Accept</Button>
                    {conflict === claim.id && (
                      <Button className="h-7 text-xs text-critical" disabled={busy} onClick={() => void decide(claim, true, true)}>Accept and flag the conflict</Button>
                    )}
                    <Button className="h-7 text-xs" disabled={busy} onClick={() => void decide(claim, false)}>Reject</Button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
        {cursor && (
          <Button
            className="h-8"
            onClick={() => void registryApi.claims(status, cursor).then((page) => {
              setClaims((current) => [...(current ?? []), ...page.items]);
              setCursor(page.next_cursor);
            }).catch((cause) => setError(errorText(cause)))}
          >
            Older
          </Button>
        )}
      </div>
    </Modal>
  );
}
