import { useCallback, useEffect, useState } from 'react';

import type { ChainInfo } from '../../api/types';
import { HEURISTICS, humanize, registryApi, type Cluster, type Heuristic, type Member, type Operation } from '../../api/registry';
import { displayAddress, parseAddressInput } from '../../lib/chain';
import { formatRelative, shortAddress } from '../../lib/format';
import { FormError, Modal, errorText } from '../Modal';
import { Button, Input, cx, focusRing } from '../ui';
import { Select } from './common';

interface Props {
  id: string;
  chains: ChainInfo[];
  onFocusAddress: (chainId: number, address: string) => void;
  onOpen: (id: string) => void;
  onChanged: () => void;
  onClose: () => void;
}

const OP_TITLE: Record<string, string> = {
  cluster_create: 'Created',
  cluster_add: 'Addresses added',
  cluster_merge: 'Merged',
  cluster_split: 'Split',
  attribution_create: 'Attributed',
  attribution_retire: 'Attribution retired',
  revert: 'Reverted',
};

export function ClusterDialog({ id, chains, onFocusAddress, onOpen, onChanged, onClose }: Props) {
  const [cluster, setCluster] = useState<Cluster | null>(null);
  const [members, setMembers] = useState<Member[]>([]);
  const [membersCursor, setMembersCursor] = useState<string | null>(null);
  const [history, setHistory] = useState<Operation[]>([]);
  const [historyCursor, setHistoryCursor] = useState<string | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [reason, setReason] = useState('');
  const [addresses, setAddresses] = useState('');
  const [heuristic, setHeuristic] = useState<Heuristic>('manual');
  const [mergeWith, setMergeWith] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    const [next, page, ops] = await Promise.all([registryApi.cluster(id), registryApi.members(id), registryApi.history(id)]);
    setCluster(next);
    setMembers(page.items);
    setMembersCursor(page.next_cursor);
    setHistory(ops.items);
    setHistoryCursor(ops.next_cursor);
    setPicked(new Set());
  }, [id]);

  useEffect(() => {
    reload().catch((cause) => setError(errorText(cause)));
  }, [reload]);

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      await reload();
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const needReason = () => {
    if (!reason.trim()) throw new Error('Say why in the reason field first, it goes to the history.');
    return reason.trim();
  };

  const add = () => void attempt(async () => {
    const parsed = addresses.split(/[\s,]+/).map((raw) => raw.trim()).filter(Boolean);
    const bad = parsed.filter((raw) => parseAddressInput(raw) === null);
    if (bad.length > 0) throw new Error(`Not addresses: ${bad.slice(0, 3).join(', ')}`);
    await registryApi.addMembers(id, parsed.map((raw) => parseAddressInput(raw)!), heuristic, needReason());
    setAddresses('');
  });

  const split = () => void attempt(async () => {
    const made = await registryApi.split(id, [...picked], needReason());
    onOpen(made.cluster.id);
  });

  const merge = () => void attempt(async () => {
    await registryApi.merge([id, mergeWith.trim()], needReason());
    setMergeWith('');
  });

  const revert = (op: Operation) => void attempt(async () => {
    await registryApi.revert(op.id, needReason());
  });

  const chainName = (chainId: number) => chains.find((chain) => chain.chain_id === chainId)?.name ?? `Chain ${chainId}`;
  const toggle = (address: string) => setPicked((current) => {
    const next = new Set(current);
    if (next.has(address)) next.delete(address);
    else next.add(address);
    return next;
  });

  const retired = cluster?.retired_at !== null && cluster?.retired_at !== undefined;

  return (
    <Modal
      title="Cluster"
      subtitle={cluster ? `${cluster.size} addresses on ${chainName(cluster.chain_id)} · ${cluster.scope.kind} · ${cluster.id}` : undefined}
      onClose={onClose}
      width="lg"
    >
      <div className="grid grid-cols-[minmax(0,1fr)] gap-4">
        {retired && (
          <p className="m-0 rounded-ui-sm border border-hairline px-2 py-1.5 text-xs text-text-secondary">
            This cluster is retired.
            {cluster?.merged_into && (
              <button type="button" className={cx('ml-1 cursor-pointer text-accent hover:underline', focusRing)} onClick={() => onOpen(cluster.merged_into!)}>
                It was merged into another one.
              </button>
            )}
          </p>
        )}
        {!retired && (
          <Input
            className="h-8 text-xs"
            placeholder="Reason for the next change: merge, split, add or revert"
            maxLength={500}
            value={reason}
            onChange={(event) => setReason(event.target.value)}
          />
        )}

        <section className="grid grid-cols-[minmax(0,1fr)] gap-1.5">
          <div className="flex items-center gap-2">
            <h4 className="m-0 flex-1 text-[11px] uppercase tracking-[0.07em] text-text-muted">Addresses</h4>
            {!retired && picked.size > 0 && (
              <Button className="h-7 text-xs" disabled={busy} onClick={split}>Split {picked.size} into a new cluster</Button>
            )}
          </div>
          <div className="grid max-h-64 gap-px overflow-y-auto">
            {members.map((member) => (
              <label key={member.address} className="flex items-center gap-2 rounded-ui-sm px-1.5 py-0.5 text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
                {!retired && (
                  <input type="checkbox" className="accent-accent" checked={picked.has(member.address)} onChange={() => toggle(member.address)} />
                )}
                <button
                  type="button"
                  className={cx('cursor-pointer font-mono-ui text-[11px] hover:text-accent', focusRing)}
                  onClick={() => onFocusAddress(member.chain_id, member.address)}
                >
                  {shortAddress(displayAddress(member.address), 10, 8)}
                </button>
                <span className="flex-1" />
                <span className="text-[11px] text-text-muted">{humanize(member.heuristic)} · {formatRelative(Date.parse(member.added_at) / 1000)}</span>
              </label>
            ))}
          </div>
          {membersCursor && (
            <Button
              variant="ghost"
              className="h-7 text-xs"
              onClick={() => void registryApi.members(id, membersCursor).then((page) => {
                setMembers((current) => [...current, ...page.items]);
                setMembersCursor(page.next_cursor);
              }).catch((cause) => setError(errorText(cause)))}
            >
              More addresses
            </Button>
          )}
          {!retired && (
            <div className="grid grid-cols-[minmax(0,1fr)] gap-1.5 pt-1">
              <textarea
                className={cx('min-h-14 rounded-ui-sm border border-hairline bg-plane px-2.5 py-1.5 font-mono-ui text-[11px] hover:border-hairline-strong focus:border-accent focus:outline-none', focusRing)}
                placeholder="Addresses to add, one per line or comma separated"
                value={addresses}
                onChange={(event) => setAddresses(event.target.value)}
              />
              <div className="flex gap-1.5">
                <Select aria-label="Why they belong together" value={heuristic} onChange={(event) => setHeuristic(event.target.value as Heuristic)}>
                  {HEURISTICS.map((item) => <option key={item} value={item}>{humanize(item)}</option>)}
                </Select>
                <Button className="h-8" disabled={busy || !addresses.trim()} onClick={add}>Add addresses</Button>
              </div>
              <div className="flex gap-1.5">
                <Input className="h-8 min-w-0 flex-1 font-mono-ui text-[11px]" placeholder="Id of a cluster to merge into this one" value={mergeWith} onChange={(event) => setMergeWith(event.target.value)} />
                <Button className="h-8" disabled={busy || !mergeWith.trim()} onClick={merge}>Merge</Button>
              </div>
            </div>
          )}
        </section>

        <section className="grid grid-cols-[minmax(0,1fr)] gap-1">
          <h4 className="m-0 text-[11px] uppercase tracking-[0.07em] text-text-muted">History</h4>
          {history.map((op) => (
            <div key={op.id} className={cx('flex items-start gap-2 rounded-ui-sm px-1.5 py-1 text-xs', op.reverted_by && 'opacity-55')}>
              <div className="min-w-0 flex-1">
                <div>
                  <span className="font-medium">{OP_TITLE[op.kind] ?? humanize(op.kind)}</span>
                  <span className="text-text-muted"> · {op.actor_name} via {op.source_kind} · {formatRelative(Date.parse(op.created_at) / 1000)}</span>
                </div>
                <div className="text-[11px] text-text-secondary">{op.reason}</div>
                {op.reverted_by && <div className="text-[11px] text-text-muted">reverted</div>}
              </div>
              {!op.reverted_by && op.kind !== 'revert' && !retired && (
                <Button variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={busy} onClick={() => revert(op)}>Revert</Button>
              )}
            </div>
          ))}
          {historyCursor && (
            <Button
              variant="ghost"
              className="h-7 text-xs"
              onClick={() => void registryApi.history(id, historyCursor).then((page) => {
                setHistory((current) => [...current, ...page.items]);
                setHistoryCursor(page.next_cursor);
              }).catch((cause) => setError(errorText(cause)))}
            >
              Older
            </Button>
          )}
        </section>
        <FormError message={error} />
      </div>
    </Modal>
  );
}
