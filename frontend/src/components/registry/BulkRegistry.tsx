import { useState, type FormEvent } from 'react';

import { ApiError } from '../../api/client';
import type { Me } from '../../api/account';
import {
  KIND_TITLE,
  ROLES,
  humanize,
  registryApi,
  scopeRequest,
  type AddressInfo,
  type AddressRole,
  type EntityKind,
  type ProvenanceRequest,
} from '../../api/registry';
import { chunked, outcomeText, runBulk } from '../../lib/bulk';
import { errorText } from '../Modal';
import { Button, PanelSection, PanelTitle } from '../ui';
import { DEFAULT_PROVENANCE, EntityPicker, ProvenanceFields, ScopePicker, Select } from './common';

interface Props {
  me: Me | null;
  chainId: number | null;
  addresses: string[];
  readOnly: boolean;
  preset?: { id: string; name: string } | null;
  startOpen?: boolean;
  onDone?: () => void;
  onOpenCluster: (id: string) => void;
  onChanged: (address: string, info: AddressInfo) => void;
}

export function BulkRegistry({ me, chainId, addresses, readOnly, preset = null, startOpen = false, onDone, onOpenCluster, onChanged }: Props) {
  const [adding, setAdding] = useState(startOpen);
  const [picked, setPicked] = useState<{ id: string; name: string } | null>(preset);
  const [newName, setNewName] = useState<string | null>(null);
  const [newKind, setNewKind] = useState<EntityKind>('organization');
  const [role, setRole] = useState<AddressRole>('unknown');
  const [scope, setScope] = useState('user');
  const [provenance, setProvenance] = useState<ProvenanceRequest>(DEFAULT_PROVENANCE);
  const [conflicts, setConflicts] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  if (readOnly || !me || chainId === null) return null;

  const reset = () => {
    setAdding(false);
    setPicked(null);
    setNewName(null);
    setRole('unknown');
    setProvenance(DEFAULT_PROVENANCE);
    setConflicts([]);
    onDone?.();
  };

  const refresh = async (chain: number) => {
    for (const part of chunked(addresses)) {
      const infos = await registryApi.lookup(part.map((address) => ({ chain, address })));
      infos.forEach((info, index) => onChanged(part[index], info));
    }
  };

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      await work();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const attribute = (targets: string[], acceptConflict: boolean) => void attempt(async () => {
    let entityId = picked?.id;
    if (!entityId && newName) {
      const created = await registryApi.createEntity({ scope: scopeRequest(scope), kind: newKind, name: newName });
      setPicked(created);
      setNewName(null);
      entityId = created.id;
    }
    if (!entityId) return;
    const id = entityId;
    const rivals: string[] = [];
    const outcome = await runBulk(targets, async (address) => {
      try {
        await registryApi.attribute({
          scope: scopeRequest(scope),
          target: { type: 'address', chain: chainId, address },
          entity_id: id,
          role,
          ...provenance,
          accept_conflict: acceptConflict,
        });
      } catch (cause) {
        if (cause instanceof ApiError && cause.status === 409 && cause.message.includes('accept_conflict')) {
          rivals.push(address);
          return;
        }
        throw cause;
      }
    });
    await refresh(chainId);
    setConflicts(rivals);
    const saved = outcome.done - rivals.length;
    if (outcome.failed.length > 0) setError(outcomeText({ ...outcome, done: saved }, 'attributed'));
    else if (rivals.length === 0) {
      setStatus(`Attributed ${saved} addresses`);
      reset();
    }
  });

  const startCluster = () => void attempt(async () => {
    const made = await registryApi.createCluster({
      scope: scopeRequest(scope),
      chain: chainId,
      addresses,
      heuristic: 'manual',
      reason: 'started from a graph selection',
    });
    await refresh(chainId);
    onOpenCluster(made.cluster.id);
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    attribute(addresses, false);
  };

  return (
    <PanelSection>
      <PanelTitle>Attribute selected wallets</PanelTitle>
      <div className="grid grid-cols-[minmax(0,1fr)] gap-2">
        {!adding ? (
          <>
            <Button className="h-8" onClick={() => setAdding(true)}>Attribute {addresses.length} to an entity</Button>
            <Button variant="ghost" className="h-7 justify-start px-1.5 text-xs" disabled={busy} onClick={startCluster}>
              Start a cluster from {addresses.length} addresses
            </Button>
          </>
        ) : (
          <form className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline p-2" onSubmit={submit}>
            {picked ? (
              <div className="flex items-center gap-2 text-xs">
                <span className="min-w-0 flex-1 truncate font-medium">{picked.name}</span>
                <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setPicked(null)}>Change</Button>
              </div>
            ) : newName ? (
              <div className="flex items-center gap-1.5 text-xs">
                <span className="min-w-0 flex-1 truncate">New: <b>{newName}</b></span>
                <Select aria-label="Kind" value={newKind} onChange={(event) => setNewKind(event.target.value as EntityKind)}>
                  {Object.entries(KIND_TITLE).map(([kind, title]) => <option key={kind} value={kind}>{title}</option>)}
                </Select>
                <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => setNewName(null)}>×</Button>
              </div>
            ) : (
              <EntityPicker onPick={setPicked} onCreate={setNewName} />
            )}
            <div className="flex gap-1.5">
              <Select className="min-w-0 flex-1" aria-label="Role" value={role} onChange={(event) => setRole(event.target.value as AddressRole)}>
                {ROLES.map((item) => <option key={item} value={item}>{item === 'unknown' ? 'Role: unknown' : humanize(item)}</option>)}
              </Select>
              <ScopePicker me={me} value={scope} onChange={setScope} />
            </div>
            <ProvenanceFields value={provenance} onChange={setProvenance} />
            {conflicts.length > 0 && (
              <div className="grid grid-cols-[minmax(0,1fr)] gap-1 rounded-ui-sm border border-critical p-1.5 text-[11px] text-critical">
                <span>{conflicts.length} addresses already belong to another entity.</span>
                <Button className="h-7 text-xs" disabled={busy} onClick={() => attribute(conflicts, true)}>Keep both and flag the conflict</Button>
              </div>
            )}
            <div className="flex gap-1.5">
              <Button type="submit" variant="primary" className="h-8 flex-1" disabled={busy || (!picked && !newName)}>
                {busy ? 'Attributing…' : `Attribute ${addresses.length}`}
              </Button>
              <Button className="h-8" onClick={reset}>Cancel</Button>
            </div>
          </form>
        )}
        {status && <p className="m-0 text-[11px] text-text-secondary" role="status">{status}</p>}
        {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      </div>
    </PanelSection>
  );
}
