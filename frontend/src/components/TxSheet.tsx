import { useMemo, useState, type ReactNode } from 'react';
import { CopyAddress } from './CopyAddress';

import { edgeEndpoints, edgeLabel, edgeSwap, edgeTransfer, swapAmounts, type EdgeTransfer } from '../api/edges';
import type { GraphEdge } from '../api/types';
import type { GraphModel } from '../graph/model';
import {
  formatCount,
  formatRelative,
  formatTimestamp,
  formatUnits,
  shortAddress,
  shortHash,
  unitsToNumber,
} from '../lib/format';
import type { GraphGroup } from '../lib/groups';
import { GroupPicker } from './GroupPicker';
import { IconEyeOff } from './Icons';
import { Badge, Button, Dot, Tag, cx, focusRing } from './ui';
import { nativeSymbol } from '../lib/chain';

const ROW_LIMIT = 500;

type SortKey = 'block' | 'value' | 'asset';

interface Props {
  model: GraphModel;

  scope: string | null;
  linkScope: string | null;
  onScopeClear: () => void;
  onSelect: (id: string) => void;
  groups: GraphGroup[];
  onHideTxs: (hashes: string[]) => void;
  onGroupTxs: (target: string | { name: string }, hashes: string[]) => void;
}

export function TxSheet({ model, scope, linkScope, onScopeClear, onSelect, groups, onHideTxs, onGroupTxs }: Props) {
  const [picked, setPicked] = useState<Set<string>>(() => new Set());
  const [sort, setSort] = useState<SortKey>('block');
  const [descending, setDescending] = useState(true);
  const rows = useMemo(() => {
    const links = linkScope ? model.links.filter((link) => link.id === linkScope) : scope ? (model.linksByNode.get(scope) ?? []) : model.links;

    const all: Array<{ tx: GraphEdge; transfer: EdgeTransfer | null; magnitude: number }> = [];
    for (const link of links) {
      for (const tx of link.txs) {
        const transfer = edgeTransfer(tx);
        all.push({
          tx,
          transfer,
          magnitude: transfer ? unitsToNumber(transfer.amount, transfer.decimals) : -1,
        });
      }
    }
    all.sort((a, b) => {
      let delta: number;
      if (sort === 'block') delta = a.tx.block_number - b.tx.block_number;
      else if (sort === 'asset') {
        const left = a.transfer?.symbol ?? '';
        const right = b.transfer?.symbol ?? '';
        delta = left.localeCompare(right);
      } else delta = a.magnitude - b.magnitude;
      return descending ? -delta : delta;
    });
    return all;
  }, [linkScope, model, scope, sort, descending]);

  const shownHashes = useMemo(
    () => [...new Set(rows.slice(0, ROW_LIMIT).map(({ tx }) => tx.tx_hash.toLowerCase()))],
    [rows],
  );
  const pickedShown = shownHashes.filter((hash) => picked.has(hash));
  const allPicked = shownHashes.length > 0 && pickedShown.length === shownHashes.length;
  const togglePick = (hash: string) => setPicked((current) => {
    const next = new Set(current);
    if (next.has(hash)) next.delete(hash);
    else next.add(hash);
    return next;
  });

  const toggleSort = (key: SortKey) => {
    if (key === sort) setDescending((value) => !value);
    else {
      setSort(key);
      setDescending(true);
    }
  };

  const arrow = (key: SortKey) => (key === sort ? (descending ? ' ↓' : ' ↑') : '');

  return (
    <div className="flex min-h-0 flex-1 flex-col" aria-label="Transaction table">
      <div className="flex h-9 flex-none items-center gap-2 border-b border-hairline px-2.5">
        <Badge>{formatCount(rows.length)} tx</Badge>
        {pickedShown.length > 0 && (
          <div className="flex min-w-0 items-center gap-1.5 border-l border-hairline pl-2">
            <span className="whitespace-nowrap text-xs text-text-secondary">{formatCount(pickedShown.length)} selected</span>
            <Button
              className="h-7 px-2 text-xs"
              onClick={() => {
                onHideTxs(pickedShown);
                setPicked(new Set());
              }}
            >
              <IconEyeOff size={13} /> Hide
            </Button>
            <div className="w-[230px]">
              <GroupPicker
                compact
                groups={groups}
                onPick={(target) => {
                  onGroupTxs(target, pickedShown);
                  setPicked(new Set());
                }}
              />
            </div>
            <Button variant="ghost" className="h-7 px-2 text-xs" onClick={() => setPicked(new Set())}>Clear</Button>
          </div>
        )}
        {(scope || linkScope) && (
          <>
            <Tag>{linkScope ? 'scoped to selected transfer' : `scoped to ${shortAddress(scope!, 8, 6)}`}</Tag>
            <Button variant="ghost" onClick={onScopeClear}>
              Show all
            </Button>
          </>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-auto overscroll-contain">
          <table className="w-full border-collapse text-[12.5px] [&_td]:whitespace-nowrap [&_td]:border-b [&_td]:border-hairline [&_td]:px-3 [&_td]:py-[7px] [&_th]:sticky [&_th]:top-0 [&_th]:z-1 [&_th]:whitespace-nowrap [&_th]:border-b [&_th]:border-hairline [&_th]:bg-surface-1 [&_th]:px-3 [&_th]:py-2 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-semibold [&_th]:uppercase [&_th]:tracking-[0.07em] [&_th]:text-text-muted [&_tbody_tr:hover_td]:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]">
            <thead>
              <tr>
                <th className="w-8">
                  <input
                    type="checkbox"
                    className="accent-accent"
                    aria-label="Select every shown transaction"
                    checked={allPicked}
                    onChange={() => setPicked(allPicked ? new Set() : new Set(shownHashes))}
                  />
                </th>
                <th className="num">
                  <SortButton onClick={() => toggleSort('block')}>
                    Block{arrow('block')}
                  </SortButton>
                </th>
                <th>Age</th>
                <th>From</th>
                <th>To</th>
                <th className="num">
                  <SortButton onClick={() => toggleSort('value')}>
                    Amount{arrow('value')}
                  </SortButton>
                </th>
                <th>
                  <SortButton onClick={() => toggleSort('asset')}>
                    Asset{arrow('asset')}
                  </SortButton>
                </th>
                <th>Type</th>
                <th>Tx hash</th>
              </tr>
            </thead>
            <tbody>
              {rows.slice(0, ROW_LIMIT).map(({ tx, transfer }, index) => {
                const endpoints = edgeEndpoints(tx);
                const swap = edgeSwap(tx);
                return (
                  <tr
                    key={`${tx.tx_hash}:${index}`}
                    className={tx.succeeded ? undefined : 'text-text-muted'}
                  >
                    <td>
                      <input
                        type="checkbox"
                        className="accent-accent"
                        aria-label={`Select ${tx.tx_hash}`}
                        checked={picked.has(tx.tx_hash.toLowerCase())}
                        onChange={() => togglePick(tx.tx_hash.toLowerCase())}
                      />
                    </td>
                    <td className="text-right tabular-nums">{formatCount(tx.block_number)}</td>
                    <td title={formatTimestamp(tx.timestamp)}>{formatRelative(tx.timestamp)}</td>
                    <td className="font-mono-ui text-[11.5px]">
                      {endpoints ? (
                        <span className="inline-flex items-center gap-0.5">
                          <CellLink
                            failed={!tx.succeeded}
                            onClick={() => onSelect(endpoints.from.toLowerCase())}
                          >
                            {shortAddress(endpoints.from, 8, 6)}
                          </CellLink>
                          <CopyAddress address={endpoints.from} />
                        </span>
                      ) : (
                        '—'
                      )}
                    </td>
                    <td className="font-mono-ui text-[11.5px]">
                      {endpoints ? (
                        <span className="inline-flex items-center gap-0.5">
                          <CellLink
                            failed={!tx.succeeded}
                            onClick={() => onSelect(endpoints.to.toLowerCase())}
                          >
                            {shortAddress(endpoints.to, 8, 6)}
                          </CellLink>
                          <CopyAddress address={endpoints.to} />
                        </span>
                      ) : (
                        '—'
                      )}
                    </td>
                    <td className="text-right tabular-nums">
                      {transfer ? formatUnits(transfer.amount, transfer.decimals) : swap ? swapAmounts(swap) : '—'}
                    </td>
                    <td>
                      {swap ? (
                        <Tag title={swap.pool}>
                          <Dot tone="swap" />
                          <code className="font-mono-ui">{swap.fee ? `${swap.protocol} ${swap.fee}` : swap.protocol}</code>
                        </Tag>
                      ) : transfer ? (
                        <Tag title={transfer.native ? nativeSymbol() : transfer.key}>
                          <Dot tone={transfer.native ? 'focus' : 'token'} />
                          <code className="font-mono-ui">{transfer.symbol}</code>
                        </Tag>
                      ) : (
                        '—'
                      )}
                    </td>
                    <td>
                      <Tag>
                        {edgeLabel(tx)}
                        {!tx.succeeded && (
                          <span className="text-[10px] uppercase tracking-[0.04em] text-critical">
                            reverted
                          </span>
                        )}
                      </Tag>
                    </td>
                    <td className="font-mono-ui text-[11.5px]">{shortHash(tx.tx_hash)}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {rows.length > ROW_LIMIT && (
            <p className="m-0 px-3 py-[10px] text-[11px] text-text-muted">
              Showing the first {formatCount(ROW_LIMIT)} of {formatCount(rows.length)} rows — narrow
              the range or raise the minimum-flow filter to see the rest.
            </p>
          )}
          {rows.length === 0 && (
            <p className="m-0 px-3 py-[14px] text-[11px] text-text-muted">
              No transactions match the current filters.
            </p>
          )}
      </div>
    </div>
  );
}

function SortButton({ children, onClick }: { children: ReactNode; onClick: () => void }) {
  return (
    <button
      type="button"
      className={cx(
        'cursor-pointer border-0 bg-transparent p-0 font-inherit uppercase tracking-inherit text-inherit',
        focusRing,
      )}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

function CellLink({
  children,
  onClick,
  failed,
}: {
  children: ReactNode;
  onClick: () => void;
  failed: boolean;
}) {
  return (
    <button
      type="button"
      className={cx(
        'cursor-pointer border-0 bg-transparent p-0 font-inherit text-accent hover:underline',
        focusRing,
        failed && 'line-through',
      )}
      onClick={onClick}
    >
      {children}
    </button>
  );
}
