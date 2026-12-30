import { useEffect, useMemo, useState } from 'react';

import { fetchBackfill, fetchMissingRaw, fetchRawPage, startBlockBackfill, type Backfill, type RawPage } from '../../api/raw';
import type { GraphGroup } from '../../lib/groups';
import { GroupPicker } from '../GroupPicker';
import { IconEyeOff } from '../Icons';
import { chainFamily, nativeDecimals, nativeSymbol, parseAddressInput } from '../../lib/chain';
import { formatCount, formatRelative, formatTimestamp, formatUnits, shortHash } from '../../lib/format';
import { addressName, useLabelDisplay } from '../../lib/labelDisplay';
import { CopyAddress } from '../CopyAddress';
import { FormError, errorText } from '../Modal';
import { Badge, Button, cx, focusRing } from '../ui';
import { BackfillProgress } from './BackfillProgress';
import { summarize } from './fields';
import type { GraphEdge } from '../../api/types';
import { requestValues, useFiat } from '../../lib/fiat';
import { Fiat } from '../Fiat';
import { flag, useStored } from '../../lib/stored';

export interface RawFocus {
  tx_hash: string;
  block_number: number;
  chain_id?: number;
  chain_block?: number;
}

interface Props {
  chainId: number | null;
  curator: boolean;
  focus: RawFocus | null;
  onFocus: (focus: RawFocus | null) => void;
  scope: { label: string; hashes: string[] } | null;
  onScopeClear: () => void;
  graphHashes: string[];
  graphBlocks: ReadonlyMap<string, number>;
  groups: GraphGroup[];
  onHideTxs: (hashes: string[]) => void;
  onGroupTxs: (target: string | { name: string }, hashes: string[]) => void;
}

const PAGE = 100;
const MAX_HASHES = 5000;
const TYPING_MS = 400;
const POLL_MS = 1500;
const MAX_BLOCKS = 200_000;
const INPUT = 'h-7 min-w-0 rounded-ui-sm border border-hairline bg-surface-1 px-2 text-xs';

function Party({ address, onPick }: { address: string | null; onPick: (address: string) => void }) {
  if (!address) return <>—</>;
  return (
    <span className="inline-flex items-center gap-0.5">
      <button
        type="button"
        className={cx('cursor-pointer border-0 bg-transparent p-0 font-inherit text-accent hover:underline', focusRing)}
        title={address}
        onClick={(event) => {
          event.stopPropagation();
          onPick(address);
        }}
      >
        {addressName(address, 6, 4)}
      </button>
      <CopyAddress address={address} />
    </span>
  );
}

export function RawPanel({ chainId, curator, focus, onFocus, scope, onScopeClear, graphHashes, graphBlocks, groups, onHideTxs, onGroupTxs }: Props) {
  const [onGraph, setOnGraph] = useStored('raw.on-graph', false, flag);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set());
  const [address, setAddress] = useState('');
  const [fromBlock, setFromBlock] = useState('');
  const [toBlock, setToBlock] = useState('');
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<RawPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [missing, setMissing] = useState<string[]>([]);
  const [backfill, setBackfill] = useState<Backfill | null>(null);
  useLabelDisplay();

  const wanted = scope?.hashes ?? (onGraph ? graphHashes : null);
  const asked = wanted === null ? null : wanted.slice(0, MAX_HASHES);
  const askedKey = asked?.join() ?? '';

  useEffect(() => {
    setOffset(0);
    setTicked(new Set());
  }, [chainId, askedKey]);

  useEffect(() => {
    if (chainId === null) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setLoading(true);
      setError(null);
      const party = address.trim();
      fetchRawPage(chainId, { address: party && (parseAddressInput(party) ?? party), fromBlock, toBlock, hashes: asked, limit: PAGE, offset }, controller.signal)
        .then(setPage)
        .catch((cause) => {
          if (controller.signal.aborted) return;
          setPage(null);
          setError(errorText(cause));
        })
        .finally(() => {
          if (!controller.signal.aborted) setLoading(false);
        });
    }, TYPING_MS);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [chainId, address, fromBlock, toBlock, offset, revision, askedKey]);

  const expected = scope?.hashes ?? graphHashes;
  const expectedKey = expected.join();

  useEffect(() => {
    setMissing([]);
    setBackfill(null);
  }, [chainId, expectedKey]);

  useEffect(() => {
    if (chainId === null || expected.length === 0) return;
    const controller = new AbortController();
    const timer = window.setTimeout(async () => {
      try {
        const found: string[] = [];
        for (let start = 0; start < expected.length; start += MAX_HASHES) {
          found.push(...await fetchMissingRaw(chainId, expected.slice(start, start + MAX_HASHES), controller.signal));
        }
        setMissing(found);
        if (curator && found.length > 0) {
          const status = await fetchBackfill(chainId, controller.signal);
          if (status.running) setBackfill(status);
        }
      } catch (cause) {
        if (!controller.signal.aborted) setError(errorText(cause));
      }
    }, TYPING_MS);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [chainId, curator, expectedKey, revision]);

  const running = backfill?.running ?? false;

  useEffect(() => {
    if (chainId === null || !running) return;
    const controller = new AbortController();
    const timer = window.setInterval(() => {
      fetchBackfill(chainId, controller.signal)
        .then((status) => {
          setBackfill(status);
          if (!status.running) setRevision((value) => value + 1);
        })
        .catch((cause) => {
          if (!controller.signal.aborted) setError(errorText(cause));
        });
    }, POLL_MS);
    return () => {
      window.clearInterval(timer);
      controller.abort();
    };
  }, [chainId, running]);

  const loadMissing = async () => {
    if (chainId === null) return;
    const blocks = [...new Set(missing.flatMap((hash) => graphBlocks.get(hash) ?? []))].slice(0, MAX_BLOCKS);
    if (blocks.length === 0) return;
    setError(null);
    try {
      setBackfill(await startBlockBackfill(chainId, blocks));
    } catch (cause) {
      setError(errorText(cause));
    }
  };

  const filter = (set: (value: string) => void) => (value: string) => {
    set(value);
    setOffset(0);
  };
  const pickAddress = filter(setAddress);
  const tron = chainFamily() === 'tron';
  const total = page?.total ?? 0;
  const rows = page?.rows ?? [];
  const valued = useMemo(() => new Map((page?.rows ?? []).flatMap((row): Array<[string, GraphEdge]> => {
    const { from, to, value, ok } = summarize(row.tx, row.receipt);
    if (!from || !to || value === null || value <= 0n || ok === false) return [];
    return [[row.tx_hash, { kind: 'native_transfer', tx_hash: row.tx_hash, block_number: row.block_number, timestamp: row.timestamp, succeeded: true, from, to, amount: value.toString() }]];
  })), [page]);
  const { book } = useFiat();
  useEffect(() => {
    if (book && book.chain === chainId) requestValues(book, valued.values());
  }, [book, chainId, valued]);
  const shownHashes = rows.map((row) => row.tx_hash);
  const pickedShown = shownHashes.filter((hash) => ticked.has(hash));
  const allPicked = shownHashes.length > 0 && pickedShown.length === shownHashes.length;
  const original = (hash: string) => wanted?.find((item) => item.replace(/^0x/, '').toLowerCase() === hash) ?? graphHashes.find((item) => item.replace(/^0x/, '').toLowerCase() === hash) ?? `0x${hash}`;
  const act = (apply: (hashes: string[]) => void) => {
    apply(pickedShown.map((hash) => original(hash).toLowerCase()));
    setTicked(new Set());
  };
  const toggle = (hash: string) => setTicked((current) => {
    const next = new Set(current);
    if (!next.delete(hash)) next.add(hash);
    return next;
  });

  return (
    <div className="flex h-full min-h-0 flex-col text-xs" aria-label="Transactions">
      <header className="flex flex-wrap items-center gap-1.5 border-b border-hairline px-2.5 py-2">
        <input className={cx(INPUT, 'w-[280px] flex-1 font-mono-ui')} placeholder="Sender or recipient address" value={address} onChange={(event) => pickAddress(event.target.value)} />
        <input className={cx(INPUT, 'w-28')} inputMode="numeric" placeholder="From block" value={fromBlock} onChange={(event) => filter(setFromBlock)(event.target.value.replace(/\D/g, ''))} />
        <input className={cx(INPUT, 'w-28')} inputMode="numeric" placeholder="To block" value={toBlock} onChange={(event) => filter(setToBlock)(event.target.value.replace(/\D/g, ''))} />
        <Button className="h-7 px-2 text-xs" onClick={() => setRevision((value) => value + 1)}>Refresh</Button>
        {scope ? (
          <Button className="h-7 px-2 text-xs" title="Show all" onClick={onScopeClear}>{scope.label} ×</Button>
        ) : (
          graphHashes.length > 0 && <Button className="h-7 px-2 text-xs" aria-pressed={onGraph} onClick={() => setOnGraph((value) => !value)}>On the graph</Button>
        )}
        {pickedShown.length > 0 && (
          <span className="flex items-center gap-1.5">
            <Button className="h-7 px-2 text-xs" onClick={() => act(onHideTxs)}><IconEyeOff size={13} /> Hide {pickedShown.length}</Button>
            <span className="w-[230px]"><GroupPicker compact groups={groups} onPick={(target) => act((hashes) => onGroupTxs(target, hashes))} /></span>
          </span>
        )}
        {page && (
          <span className="ml-auto flex items-center gap-1.5">
            <Badge>{asked === null ? `${formatCount(total)} tx` : `${formatCount(total)} / ${formatCount(asked.length)} tx`}</Badge>
            <Badge>{`${formatCount(page.stored_blocks)} blocks`}</Badge>
          </span>
        )}
        {loading && <span className="size-3 animate-spin rounded-full border border-hairline-strong border-t-accent" role="status" aria-label="Loading…" />}
      </header>
      {missing.length > 0 && (
        <div className="flex flex-wrap items-center gap-2 border-b border-hairline px-2.5 py-1.5">
          <span className="text-text-muted">{`${formatCount(missing.length)} transactions have no raw data yet.`}</span>
          {curator && (
            <Button variant="primary" className="h-7 px-2 text-xs" disabled={running} onClick={() => void loadMissing()}>Load missing</Button>
          )}
          {backfill && <BackfillProgress status={backfill} />}
        </div>
      )}
      <FormError message={error} />

      <div className="flex min-h-0 flex-1">
        <div className="min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain">
          <table className="w-full border-collapse text-[12px] [&_td]:whitespace-nowrap [&_td]:border-b [&_td]:border-hairline [&_td]:px-2.5 [&_td]:py-1.5 [&_th]:sticky [&_th]:top-0 [&_th]:z-1 [&_th]:whitespace-nowrap [&_th]:border-b [&_th]:border-hairline [&_th]:bg-surface-1 [&_th]:px-2.5 [&_th]:py-2 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-semibold [&_th]:uppercase [&_th]:tracking-[0.07em] [&_th]:text-text-muted">
            <thead>
              <tr>
                <th className="w-8">
                  <input type="checkbox" className="accent-accent" aria-label="Select every shown transaction" checked={allPicked} onChange={() => setTicked(allPicked ? new Set() : new Set(shownHashes))} />
                </th>
                <th>Block</th>
                <th>#</th>
                <th>Age</th>
                <th>Tx hash</th>
                <th>From</th>
                <th>To</th>
                <th>Value</th>
                {!tron && <th>Nonce</th>}
                <th>Type</th>
                <th>{tron ? 'Fee limit' : 'Gas limit'}</th>
                <th>{tron ? 'Energy' : 'Gas used'}</th>
                <th>{tron ? 'Bandwidth' : 'Gas price, gwei'}</th>
                <th>Fee</th>
                <th>Input</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => {
                const summary = summarize(row.tx, row.receipt);
                const picked = focus !== null && focus.tx_hash.replace(/^0x/, '').toLowerCase() === row.tx_hash;
                const hash = summary.nonce === '—' ? row.tx_hash : `0x${row.tx_hash}`;
                const open = () => onFocus({ tx_hash: hash, block_number: row.block_number });
                return (
                  <tr
                    key={row.tx_hash}
                    className={cx('cursor-pointer hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]', picked && 'bg-[color-mix(in_srgb,var(--accent)_12%,transparent)]')}
                    onClick={open}
                  >
                    <td onClick={(event) => event.stopPropagation()}>
                      <input type="checkbox" className="accent-accent" aria-label={`Select ${row.tx_hash}`} checked={ticked.has(row.tx_hash)} onChange={() => toggle(row.tx_hash)} />
                    </td>
                    <td className="tabular-nums">{formatCount(row.block_number)}</td>
                    <td className="tabular-nums text-text-muted">{row.tx_index}</td>
                    <td title={formatTimestamp(row.timestamp)}>{formatRelative(row.timestamp)}</td>
                    <td className="font-mono-ui text-[11.5px]">
                      <button type="button" className={cx('cursor-pointer border-0 bg-transparent p-0 font-inherit text-accent hover:underline', focusRing)} onClick={open} data-no-i18n>
                        {shortHash(hash)}
                      </button>
                    </td>
                    <td className="font-mono-ui text-[11.5px]"><Party address={summary.from} onPick={pickAddress} /></td>
                    <td className="font-mono-ui text-[11.5px]"><Party address={summary.to} onPick={pickAddress} /></td>
                    <td className="tabular-nums" data-no-i18n>
                      {summary.asset ? (
                        <span title="TRC10 amount in the token's smallest units">{`${summary.asset.amount.toString()} · TRC10 ${summary.asset.id}`}</span>
                      ) : summary.value !== null ? (
                        <>
                          {`${formatUnits(summary.value, nativeDecimals())} ${nativeSymbol()}`}{' '}
                          {summary.value > 0n && valued.has(row.tx_hash) && <Fiat edges={[valued.get(row.tx_hash)!]} />}
                        </>
                      ) : summary.staked !== null ? (
                        <span className="text-text-muted" title="Staked or delegated, not transferred">{`(${formatUnits(summary.staked, nativeDecimals())} ${nativeSymbol()})`}</span>
                      ) : '—'}
                    </td>
                    {!tron && <td className="tabular-nums">{summary.nonce}</td>}
                    <td data-no-i18n>{summary.type}</td>
                    <td className="tabular-nums">{summary.gasLimit}</td>
                    <td className="tabular-nums">{summary.gasUsed}</td>
                    <td className="tabular-nums">{tron ? summary.bandwidth : summary.gasPrice}</td>
                    <td className="tabular-nums" data-no-i18n>{summary.fee === null ? '—' : formatUnits(summary.fee, nativeDecimals())}</td>
                    <td className="font-mono-ui text-[11.5px]" data-no-i18n>{summary.input}</td>
                    <td>{summary.ok === null ? '—' : summary.ok ? 'ok' : <span className="text-critical">reverted</span>}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {page && rows.length === 0 && (
            <p className="m-0 px-3 py-6 text-center text-text-muted">
              {page.stored_blocks === 0 ? 'No raw data is stored for these blocks yet.' : 'Nothing matches.'}
            </p>
          )}
        </div>
      </div>

      {total > PAGE && (
        <div className="flex items-center justify-between gap-2 border-t border-hairline px-2.5 py-1.5">
          <Button disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>Previous</Button>
          <span className="tabular-nums text-text-muted">{`${formatCount(offset + 1)}–${formatCount(Math.min(offset + PAGE, total))} of ${formatCount(total)}`}</span>
          <Button disabled={offset + PAGE >= total} onClick={() => setOffset(offset + PAGE)}>Next</Button>
        </div>
      )}
    </div>
  );
}
