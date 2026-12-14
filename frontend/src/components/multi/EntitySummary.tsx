import { useCallback, useEffect, useMemo, useState } from 'react';

import type { Me } from '../../api/account';
import {
  KIND_TITLE,
  RELATION_KINDS,
  RELATION_TITLE,
  registryApi,
  scopeRequest,
  type AddressInfo,
  type EntityRef,
  type ProvenanceRequest,
  type RelationKind,
} from '../../api/registry';
import { chunked, outcomeText, runBulk } from '../../lib/bulk';
import { formatCount } from '../../lib/format';
import { errorText } from '../Modal';
import { BulkRegistry } from '../registry/BulkRegistry';
import { BasisFactsPicker, DEFAULT_PROVENANCE, ProvenanceFields, RiskBadge, ScopePicker, Select, useBasisFacts } from '../registry/common';
import { Button, PanelSection, PanelTitle, cx, focusRing } from '../ui';

interface Props {
  me: Me | null;
  chainId: number | null;
  addresses: string[];
  readOnly: boolean;
  onOpenEntity: (id: string) => void;
  onChanged: (address: string, info: AddressInfo) => void;
}

interface Group {
  entity: EntityRef;
  risk: AddressInfo['risk'];
  members: string[];
  direct: Array<{ address: string; attribution: string }>;
}

interface FormState {
  key: string;
  preset: { id: string; name: string } | null;
  targets: string[] | null;
  startOpen: boolean;
}

const PREVIEW = 6;

export function EntitySummary({ me, chainId, addresses, readOnly, onOpenEntity, onChanged }: Props) {
  const [infos, setInfos] = useState<Map<string, AddressInfo>>(new Map());
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [form, setForm] = useState<FormState | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const [picked, setPicked] = useState<string[]>([]);
  const addressKey = useMemo(() => addresses.join('|'), [addresses]);

  const load = useCallback(async (): Promise<Map<string, AddressInfo>> => {
    const next = new Map<string, AddressInfo>();
    if (chainId === null) return next;
    for (const part of chunked(addresses)) {
      const found = await registryApi.lookup(part.map((address) => ({ chain: chainId, address })));
      found.forEach((info, index) => next.set(part[index], info));
    }
    return next;
  }, [addresses, chainId]);

  useEffect(() => {
    if (!me || chainId === null) {
      setInfos(new Map());
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    load()
      .then((next) => { if (!cancelled) setInfos(next); })
      .catch((cause) => { if (!cancelled) setError(errorText(cause)); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [addressKey, chainId, load, me]);

  const { groups, unattributed } = useMemo(() => {
    const byEntity = new Map<string, Group>();
    const loose: string[] = [];
    for (const address of addresses) {
      const info = infos.get(address);
      if (!info) continue;
      const entities = new Map<string, EntityRef>();
      for (const item of info.attributions) {
        if (item.current && item.entity) entities.set(item.entity.id, item.entity);
      }
      if (entities.size === 0 && info.entity) entities.set(info.entity.id, info.entity);
      if (entities.size === 0) {
        loose.push(address);
        continue;
      }
      for (const entity of entities.values()) {
        let group = byEntity.get(entity.id);
        if (!group) {
          group = { entity, risk: info.entity?.id === entity.id ? info.risk : null, members: [], direct: [] };
          byEntity.set(entity.id, group);
        }
        group.members.push(address);
      }
    }
    for (const address of addresses) {
      const info = infos.get(address);
      if (!info) continue;
      for (const item of info.attributions) {
        if (item.path !== 'direct' || !item.current || !item.entity) continue;
        byEntity.get(item.entity.id)?.direct.push({ address, attribution: item.id });
      }
    }
    return {
      groups: [...byEntity.values()].sort((a, b) => b.members.length - a.members.length),
      unattributed: loose,
    };
  }, [addresses, infos]);

  if (readOnly || !me || chainId === null) return null;

  const pickedRefs = picked
    .map((id) => groups.find((group) => group.entity.id === id)?.entity)
    .filter((entity): entity is EntityRef => entity !== undefined);
  const togglePick = (id: string) => setPicked((current) => (current.includes(id) ? current.filter((item) => item !== id) : [...current, id]));

  const merge = (address: string, info: AddressInfo) => {
    setInfos((current) => new Map(current).set(address, info));
    onChanged(address, info);
  };

  const missing = (group: Group) => {
    const direct = new Set(group.direct.map((item) => item.address));
    return addresses.filter((address) => !direct.has(address));
  };

  const subtract = async (group: Group) => {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      const byId = new Map(group.direct.map((item) => [item.attribution, item.address]));
      const outcome = await runBulk([...byId.keys()], (id) => registryApi.retireAttribution(id, 'removed from the entity via a graph selection'));
      const next = await load();
      setInfos(next);
      for (const [address, info] of next) onChanged(address, info);
      if (outcome.failed.length > 0) setError(outcomeText(outcome, 'removed'));
      else setStatus(`Removed ${outcome.done} from ${group.entity.name}`);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setConfirm(null);
      setBusy(false);
    }
  };

  const shown = showAll ? groups : groups.slice(0, PREVIEW);
  const active: FormState = form ?? { key: 'default', preset: null, targets: null, startOpen: false };

  return (
    <>
      <PanelSection>
        <PanelTitle>Entities · {formatCount(groups.length)}</PanelTitle>
        <div className="grid grid-cols-[minmax(0,1fr)] gap-2">
          {loading && infos.size === 0 && <p className="m-0 text-xs text-text-muted">Looking them up…</p>}
          {shown.map((group) => {
            const gap = missing(group);
            return (
              <div key={group.entity.id} className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline px-2 py-1.5">
                <div className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    className={cx('m-0 size-[14px] shrink-0 cursor-pointer accent-accent', focusRing)}
                    aria-label={`Pick ${group.entity.name} for a relation`}
                    checked={picked.includes(group.entity.id)}
                    onChange={() => togglePick(group.entity.id)}
                  />
                  <button
                    type="button"
                    className={cx('min-w-0 flex-1 cursor-pointer truncate text-left text-[13px] font-semibold hover:text-accent', focusRing)}
                    onClick={() => onOpenEntity(group.entity.id)}
                  >
                    {group.entity.name}
                  </button>
                  <RiskBadge risk={group.risk} />
                </div>
                <div className="flex flex-wrap gap-x-2 text-[11px] text-text-muted">
                  <span>{KIND_TITLE[group.entity.kind]}</span>
                  <span>{group.members.length} of {addresses.length} selected</span>
                  {group.members.length > group.direct.length && <span>{group.members.length - group.direct.length} inherited</span>}
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {gap.length > 0 && (
                    <Button
                      variant="ghost"
                      className="h-7 px-2 text-xs"
                      disabled={busy}
                      onClick={() => setForm({ key: `add-${group.entity.id}`, preset: group.entity, targets: gap, startOpen: true })}
                    >
                      + Add {gap.length} {gap.length === 1 ? 'wallet' : 'wallets'}
                    </Button>
                  )}
                  {group.direct.length > 0 && (confirm === group.entity.id ? (
                    <>
                      <Button className="h-7 px-2 text-xs text-critical" disabled={busy} onClick={() => void subtract(group)}>
                        {busy ? 'Removing…' : `Confirm remove ${new Set(group.direct.map((item) => item.address)).size}`}
                      </Button>
                      <Button variant="ghost" className="h-7 px-2 text-xs" disabled={busy} onClick={() => setConfirm(null)}>Cancel</Button>
                    </>
                  ) : (
                    <Button variant="ghost" className="h-7 px-2 text-xs" disabled={busy} onClick={() => setConfirm(group.entity.id)}>
                      − Remove {new Set(group.direct.map((item) => item.address)).size}
                    </Button>
                  ))}
                </div>
              </div>
            );
          })}
          {groups.length > PREVIEW && (
            <Button variant="ghost" className="h-6 justify-start px-1.5 text-[11px]" onClick={() => setShowAll(!showAll)}>
              {showAll ? 'Show fewer' : `Show all ${formatCount(groups.length)}`}
            </Button>
          )}
          {unattributed.length > 0 && (
            <div className="flex items-center gap-2 rounded-ui-sm border border-dashed border-hairline px-2 py-1.5 text-xs text-text-secondary">
              <span className="min-w-0 flex-1">{formatCount(unattributed.length)} without an entity</span>
              <Button
                variant="ghost"
                className="h-7 px-2 text-xs"
                disabled={busy}
                onClick={() => setForm({ key: 'loose', preset: null, targets: unattributed, startOpen: true })}
              >
                Attribute…
              </Button>
            </div>
          )}
          {pickedRefs.length === 1 && (
            <p className="m-0 text-[11px] text-text-muted">Pick one more entity to relate them.</p>
          )}
          {pickedRefs.length >= 2 && (
            <RelateEntities
              me={me}
              entities={pickedRefs}
              onDone={(text) => { setStatus(text); setPicked([]); }}
              onCancel={() => setPicked([])}
            />
          )}
          {status && <p className="m-0 text-[11px] text-text-secondary" role="status">{status}</p>}
          {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
        </div>
      </PanelSection>
      <BulkRegistry
        key={active.key}
        me={me}
        chainId={chainId}
        addresses={active.targets ?? addresses}
        readOnly={readOnly}
        preset={active.preset}
        startOpen={active.startOpen}
        onDone={() => setForm(null)}
        onChanged={merge}
      />
    </>
  );
}

export function RelateEntities({ me, entities, onDone, onCancel, startOpen = false }: {
  me: Me;
  entities: EntityRef[];
  onDone: (status: string) => void;
  onCancel: () => void;
  startOpen?: boolean;
}) {
  const [open, setOpen] = useState(startOpen);
  const [kind, setKind] = useState<RelationKind>('associated_with');
  const [target, setTarget] = useState<string | null>(null);
  const [scope, setScope] = useState('user');
  const [provenance, setProvenance] = useState<ProvenanceRequest>(DEFAULT_PROVENANCE);
  const [basis, setBasis] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { facts: known } = useBasisFacts(entities);

  const to = entities.find((entity) => entity.id === target) ?? entities[entities.length - 1];
  const sources = entities.filter((entity) => entity.id !== to.id);
  const names = sources.map((entity) => entity.name).join(', ');

  if (!open) {
    return (
      <Button variant="primary" className="h-7 justify-self-start px-2 text-xs" onClick={() => setOpen(true)}>
        Create relation · {entities.length} entities
      </Button>
    );
  }

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const request = scopeRequest(scope);
      const outcome = await runBulk(sources.map((entity) => entity.id), (from) =>
        registryApi.addRelation(from, {
          scope: request,
          to_entity_id: to.id,
          kind,
          fact_ids: basis.filter((id) => known.some((fact) => fact.id === id && (fact.entityId === from || fact.entityId === to.id))),
          ...provenance,
        }));
      if (outcome.failed.length > 0) setError(outcomeText(outcome, 'related'));
      else onDone(`${names} ${RELATION_TITLE[kind]} ${to.name}`);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-accent px-2 py-1.5">
      <div className="flex flex-wrap items-center gap-1.5 text-xs">
        <span className="min-w-0 max-w-full truncate text-text-secondary" title={names}>{names}</span>
        <Select className="h-7 text-xs" aria-label="Relation" value={kind} onChange={(event) => setKind(event.target.value as RelationKind)}>
          {RELATION_KINDS.map((item) => <option key={item} value={item}>{RELATION_TITLE[item]}</option>)}
        </Select>
        <Select className="h-7 max-w-[12rem] text-xs" aria-label="Related to" value={to.id} onChange={(event) => setTarget(event.target.value)}>
          {entities.map((entity) => <option key={entity.id} value={entity.id}>{entity.name}</option>)}
        </Select>
      </div>
      <BasisFactsPicker entities={entities} value={basis} onChange={setBasis} />
      <ProvenanceFields value={provenance} onChange={setProvenance} />
      <div className="flex flex-wrap items-center gap-1.5">
        <ScopePicker me={me} value={scope} onChange={setScope} label="Who sees the relation" />
        <Button variant="primary" className="h-7 px-2 text-xs" disabled={busy} onClick={() => void submit()}>
          {busy ? 'Relating…' : sources.length === 1 ? 'Create relation' : `Create ${sources.length} relations`}
        </Button>
        <Button variant="ghost" className="h-7 px-2 text-xs" disabled={busy} onClick={onCancel}>Cancel</Button>
      </div>
      {error && <p className="m-0 text-[11px] text-critical" role="alert">{error}</p>}
    </div>
  );
}
