import { useCallback, useEffect, useState, type FormEvent } from 'react';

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
  type Entity,
  type EntityKind,
  type NewAttribution,
  type ProvenanceRequest,
} from '../../api/registry';
import { errorText } from '../Modal';
import { Button, PanelSection, PanelTitle, cx, focusRing } from '../ui';
import {
  DEFAULT_PROVENANCE,
  EntityPicker,
  ProvenanceFields,
  RiskBadge,
  ScopePicker,
  ScopeTag,
  Select,
  percent,
} from './common';

interface Props {
  me: Me | null;
  chainId: number | null;
  address: string;
  readOnly: boolean;
  onOpenEntity: (id: string) => void;
  onOpenCluster: (id: string) => void;
  onChanged: (address: string, info: AddressInfo) => void;
}

const PATH_TITLE = {
  direct: 'on this address',
  cluster: 'on its cluster',
  propagation: 'spread from the cluster',
};

export function NodeRegistry({ me, chainId, address, readOnly, onOpenEntity, onOpenCluster, onChanged }: Props) {
  const [info, setInfo] = useState<AddressInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [adding, setAdding] = useState(false);
  const [picked, setPicked] = useState<Entity | null>(null);
  const [newName, setNewName] = useState<string | null>(null);
  const [newKind, setNewKind] = useState<EntityKind>('organization');
  const [role, setRole] = useState<AddressRole>('unknown');
  const [scope, setScope] = useState('user');
  const [provenance, setProvenance] = useState<ProvenanceRequest>(DEFAULT_PROVENANCE);
  const [rival, setRival] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);

  const reload = useCallback(async () => {
    if (!me || chainId === null) {
      setInfo(null);
      return null;
    }
    const next = await registryApi.address(chainId, address);
    setInfo(next);
    return next;
  }, [address, chainId, me]);

  useEffect(() => {
    setError(null);
    setAdding(false);
    setRival(null);
    setShowAll(false);
    reload().catch((cause) => setError(errorText(cause)));
  }, [reload]);

  if (readOnly || !me || chainId === null) return null;

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      const next = await reload();
      if (next) onChanged(address, next);
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 409 && cause.message.includes('accept_conflict')) {
        setRival(cause.message);
      } else {
        setError(errorText(cause));
      }
    } finally {
      setBusy(false);
    }
  };

  const resetForm = () => {
    setAdding(false);
    setPicked(null);
    setNewName(null);
    setRole('unknown');
    setProvenance(DEFAULT_PROVENANCE);
    setRival(null);
  };

  const attribute = (acceptConflict: boolean) => void attempt(async () => {
    let entityId = picked?.id;
    if (!entityId && newName) {
      const created = await registryApi.createEntity({ scope: scopeRequest(scope), kind: newKind, name: newName });
      setPicked(created);
      setNewName(null);
      entityId = created.id;
    }
    if (!entityId) return;
    const request: NewAttribution = {
      scope: scopeRequest(scope),
      target: { type: 'address', chain: chainId, address },
      entity_id: entityId,
      role,
      ...provenance,
      accept_conflict: acceptConflict,
    };
    await registryApi.attribute(request);
    resetForm();
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    attribute(false);
  };

  const startCluster = () => void attempt(async () => {
    const made = await registryApi.createCluster({
      scope: scopeRequest(scope),
      chain: chainId,
      addresses: [address],
      heuristic: 'manual',
      reason: 'started from the graph',
    });
    onOpenCluster(made.cluster.id);
  });

  const retire = (id: string) => void attempt(async () => {
    await registryApi.retireAttribution(id, 'retired from the graph');
  });

  const entity = info?.entity ?? null;
  const shown = showAll ? info?.attributions ?? [] : (info?.attributions ?? []).slice(0, 3);

  return (
    <PanelSection>
      <PanelTitle>Entity</PanelTitle>
      <div className="grid grid-cols-[minmax(0,1fr)] gap-2">
        {info === null && !error && <p className="m-0 text-xs text-text-muted">Looking it up…</p>}
        {info && !entity && <p className="m-0 text-xs text-text-secondary">Not attributed to anyone yet.</p>}
        {entity && (
          <div className="grid grid-cols-[minmax(0,1fr)] gap-1 rounded-ui-sm border border-hairline px-2 py-1.5">
            <div className="flex items-center gap-2">
              <button
                type="button"
                className={cx('min-w-0 flex-1 cursor-pointer truncate text-left text-[13px] font-semibold hover:text-accent', focusRing)}
                onClick={() => onOpenEntity(entity.id)}
              >
                {entity.name}
              </button>
              <RiskBadge risk={info?.risk ?? null} />
            </div>
            <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-text-muted">
              <span>{KIND_TITLE[entity.kind]}</span>
              {entity.parent && (
                <button type="button" className={cx('cursor-pointer hover:text-accent', focusRing)} onClick={() => onOpenEntity(entity.parent!.id)}>
                  part of {entity.parent.name}
                </button>
              )}
              {info && info.role !== 'unknown' && <span>{humanize(info.role)}</span>}
              {info?.categories.map((category) => <span key={category.id}>#{category.slug}</span>)}
            </div>
          </div>
        )}
        {info?.conflict && (
          <p className="m-0 rounded-ui-sm border border-critical px-2 py-1 text-[11px] text-critical" role="status">
            Attributions disagree, see all of them below.
          </p>
        )}
        {info?.cluster ? (
          <button
            type="button"
            className={cx('cursor-pointer text-left text-xs text-text-secondary hover:text-accent', focusRing)}
            onClick={() => onOpenCluster(info.cluster!.id)}
          >
            Cluster of {info.cluster.size} {info.cluster.size === 1 ? 'address' : 'addresses'} →
          </button>
        ) : info && (
          <Button variant="ghost" className="h-7 justify-start px-1.5 text-xs" disabled={busy} onClick={startCluster}>
            Start a cluster from this address
          </Button>
        )}

        {(info?.attributions.length ?? 0) > 0 && (
          <div className="grid grid-cols-[minmax(0,1fr)] gap-1">
            {shown.map((item) => (
              <div key={`${item.id}-${item.path}`} className={cx('group grid gap-0.5 rounded-ui-sm px-1.5 py-1 text-[11px]', !item.current && 'opacity-60')}>
                <div className="flex items-center gap-1.5">
                  <span className="min-w-0 flex-1 truncate text-xs font-medium">{item.entity?.name ?? 'Unknown entity'}</span>
                  <span className="tabular-nums text-text-muted">{percent(item.confidence)}</span>
                  {item.path === 'direct' && (
                    <Button
                      variant="ghost"
                      className="h-5 px-1 text-[10px] text-critical opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
                      disabled={busy}
                      onClick={() => retire(item.id)}
                    >
                      Retire
                    </Button>
                  )}
                </div>
                <div className="flex flex-wrap gap-x-1.5 text-text-muted">
                  <span>{humanize(item.method)}</span>
                  <span>· {PATH_TITLE[item.path]}{item.support > 1 ? ` (${item.support} addresses)` : ''}</span>
                  <span>· {item.source_name}</span>
                  <ScopeTag scope={item.scope} me={me} />
                  {!item.current && <span>· not valid now</span>}
                </div>
                {item.evidence && <span className="truncate text-text-secondary" title={item.evidence}>{item.evidence}</span>}
              </div>
            ))}
            {(info?.attributions.length ?? 0) > 3 && (
              <Button variant="ghost" className="h-6 justify-start px-1.5 text-[11px]" onClick={() => setShowAll(!showAll)}>
                {showAll ? 'Show fewer' : `Show all ${info?.attributions.length}`}
              </Button>
            )}
          </div>
        )}

        {!adding ? (
          <Button className="h-8" onClick={() => setAdding(true)}>Attribute to an entity</Button>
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
            {rival && (
              <div className="grid grid-cols-[minmax(0,1fr)] gap-1 rounded-ui-sm border border-critical p-1.5 text-[11px] text-critical">
                <span>{rival}</span>
                <Button className="h-7 text-xs" disabled={busy} onClick={() => attribute(true)}>Keep both and flag the conflict</Button>
              </div>
            )}
            <div className="flex gap-1.5">
              <Button type="submit" variant="primary" className="h-8 flex-1" disabled={busy || (!picked && !newName)}>Attribute</Button>
              <Button className="h-8" onClick={resetForm}>Cancel</Button>
            </div>
          </form>
        )}
        {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
      </div>
    </PanelSection>
  );
}
