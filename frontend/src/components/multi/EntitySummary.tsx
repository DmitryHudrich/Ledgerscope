import { useCallback, useEffect, useMemo, useState } from 'react';

import type { Me } from '../../api/account';
import { KIND_TITLE, registryApi, type AddressInfo, type EntityRef } from '../../api/registry';
import { chunked, outcomeText, runBulk } from '../../lib/bulk';
import { formatCount } from '../../lib/format';
import { errorText } from '../Modal';
import { BulkRegistry } from '../registry/BulkRegistry';
import { RiskBadge } from '../registry/common';
import { Button, PanelSection, PanelTitle, cx, focusRing } from '../ui';

interface Props {
  me: Me | null;
  chainId: number | null;
  addresses: string[];
  readOnly: boolean;
  onOpenEntity: (id: string) => void;
  onOpenCluster: (id: string) => void;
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

export function EntitySummary({ me, chainId, addresses, readOnly, onOpenEntity, onOpenCluster, onChanged }: Props) {
  const [infos, setInfos] = useState<Map<string, AddressInfo>>(new Map());
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [form, setForm] = useState<FormState | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [showAll, setShowAll] = useState(false);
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

  const { groups, unattributed, conflicts } = useMemo(() => {
    const byEntity = new Map<string, Group>();
    const loose: string[] = [];
    let conflictCount = 0;
    for (const address of addresses) {
      const info = infos.get(address);
      if (!info) continue;
      if (info.conflict) conflictCount += 1;
      const entity = info.entity;
      if (!entity) {
        loose.push(address);
        continue;
      }
      let group = byEntity.get(entity.id);
      if (!group) {
        group = { entity, risk: info.risk, members: [], direct: [] };
        byEntity.set(entity.id, group);
      }
      group.members.push(address);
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
      conflicts: conflictCount,
    };
  }, [addresses, infos]);

  if (readOnly || !me || chainId === null) return null;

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
          {conflicts > 0 && (
            <p className="m-0 rounded-ui-sm border border-critical px-2 py-1 text-[11px] text-critical" role="status">
              {conflicts} {conflicts === 1 ? 'wallet has' : 'wallets have'} disagreeing attributions.
            </p>
          )}
          {shown.map((group) => {
            const gap = missing(group);
            return (
              <div key={group.entity.id} className="grid grid-cols-[minmax(0,1fr)] gap-1.5 rounded-ui-sm border border-hairline px-2 py-1.5">
                <div className="flex items-center gap-2">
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
                  {group.members.length > group.direct.length && <span>{group.members.length - group.direct.length} via cluster</span>}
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
        onOpenCluster={onOpenCluster}
        onChanged={merge}
      />
    </>
  );
}
