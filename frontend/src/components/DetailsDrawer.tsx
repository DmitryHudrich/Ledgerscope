import { useMemo, useState, type ReactNode } from 'react';

import type { ChainFamily } from '../api/types';

import {
  formatCount,
  formatEth,
  formatRelative,
  formatTimestamp,
  formatUnits,
  shortAddress,
  weiToEth,
} from '../lib/format';
import { assetLabel, edgesOf, sortedAssets, type GraphModel, type GraphNode, type TaintRole } from '../graph/model';
import { getPrimarySystemLabel } from '../graph/labels';
import { WarningTags } from './WarningTags';
import { IconArkham, IconChevron, IconCopy, IconExternal, IconFlow, IconTable, IconTarget } from './Icons';
import { TagList } from './TagList';
import { BlockSpanText } from './BlockSpanText';
import { CopyAddress } from './CopyAddress';
import {
  Button,
  Dot,
  MetaList,
  PanelSection,
  PanelTitle,
  cx,
  focusRing,
} from './ui';
import { arkhamLink, displayAddress, explorerLink, nativeSymbol } from '../lib/chain';
import { isRemotePlace, placeOf } from '../lib/place';
import type { BridgeMark } from '../lib/bridges';
import { addressName } from '../lib/labelDisplay';
import { Fiat, FiatTotal } from './Fiat';
import { flag, useStored } from '../lib/stored';

interface Props {
  node: GraphNode;
  model: GraphModel;
  onSelect: (id: string | null) => void;
  onBuildFromHere: () => void;
  buildingFromHere: boolean;
  buildFromHereDisabled: boolean;
  buildFromHereHint: string | null;
  buildFromHereLabel: string;
  buildFeedback: { kind: 'success' | 'info' | 'error'; message: string } | null;
  onCenter: (id: string) => void;
  onShowTransactions: () => void;
  onTrace?: () => void;
  tracing?: boolean;
  chain?: { chain_id: number; family: ChainFamily; network: string; slug?: string; name?: string } | null;
  labelsSlot?: ReactNode;
  bridge?: BridgeMark;
  actionsSlot?: ReactNode;
  onPickTag?: (key: string) => void;
}

const TAINT_ROLE: Record<TaintRole, string> = {
  seed: 'traced address',
  origin: 'source of the traced funds',
  holder: 'holds tainted funds',
  sink: 'exit, not followed',
  transit: 'pool, converts in the same tx',
  touched: 'passed through',
};

const TAINT_HINT: Record<TaintRole, string> = {
  seed: 'The trace starts here: what it sends is followed forward, what it received is split between its sources.',
  origin: 'Part of the traced funds started here.',
  holder: 'Tainted funds arrived here.',
  sink: 'A labeled address: taint stops here.',
  transit: 'Tainted funds were swapped here within one transaction.',
  touched: 'Tainted funds passed through here.',
};

const KIND_LABEL: Record<GraphNode['kind'], string> = {
  contract: 'Contract',
  eoa: 'Wallet (EOA)',
  swap: 'Swap',
};

interface Peer {
  id: string;
  kind: GraphNode['kind'];
  received: bigint;
  sent: bigint;
  txs: number;
  hasEth: boolean;
}

const PEER_PREVIEW = 10;
const ASSET_PREVIEW = 8;

export function DetailsDrawer({
  node,
  model,
  onSelect,
  onBuildFromHere,
  buildingFromHere,
  buildFromHereDisabled,
  buildFromHereHint,
  buildFromHereLabel,
  buildFeedback,
  onCenter,
  onShowTransactions,
  onTrace,
  tracing = false,
  chain = null,
  labelsSlot,
  bridge,
  onPickTag,
  actionsSlot,
}: Props) {
  const explorer = explorerLink(chain, placeOf(node.id).address);
  const arkham = arkhamLink(chain, placeOf(node.id).address);
  const [showAllPeers, setShowAllPeers] = useStored('inspector.all-peers', false, flag);
  const [showAllAssets, setShowAllAssets] = useStored('inspector.all-assets', false, flag);
  const [peersOpen, setPeersOpen] = useStored('inspector.peers-open', false, flag);
  const [copied, setCopied] = useState(false);
  const taintRows = useMemo(() => {
    const keys = new Set([...node.taintIn.keys(), ...node.taintHeld.keys(), ...node.taintFunded.keys()]);
    return [...keys].map((key) => {
      const flow = node.assetsIn.get(key) ?? node.assetsOut.get(key) ?? model.stats.assets.find((asset) => asset.key === key);
      return {
        key,
        symbol: flow ? assetLabel(flow) : shortAddress(key),
        decimals: flow?.decimals ?? null,
        received: node.taintIn.get(key) ?? 0n,
        held: node.taintHeld.get(key) ?? 0n,
        funded: node.taintFunded.get(key) ?? 0n,
      };
    });
  }, [node, model]);

  const moved = useMemo(() => edgesOf(model, node.id), [model, node.id]);
  const primaryLabel = getPrimarySystemLabel(node.systemLabels);

  const peers = useMemo<Peer[]>(() => {
    const byId = new Map<string, Peer>();
    for (const link of model.linksByNode.get(node.id) ?? []) {
      const outgoing = link.source.id === node.id;
      const other = outgoing ? link.target : link.source;
      let peer = byId.get(other.id);
      if (!peer) {
        peer = {
          id: other.id,
          kind: other.kind,
          received: 0n,
          sent: 0n,
          txs: 0,
          hasEth: false,
        };
        byId.set(other.id, peer);
      }
      peer.txs += link.count;
      if (link.value > 0n) peer.hasEth = true;
      if (outgoing) peer.sent += link.value;
      else peer.received += link.value;
    }
    return [...byId.values()].sort((a, b) => {
      const delta = weiToEth(b.received + b.sent) - weiToEth(a.received + a.sent);
      return delta !== 0 ? delta : b.txs - a.txs;
    });
  }, [model, node.id]);

  const assets = useMemo(() => {
    const keys = new Set([...node.assetsIn.keys(), ...node.assetsOut.keys()]);
    const rows = [...keys].map((key) => {
      const inflow = node.assetsIn.get(key);
      const outflow = node.assetsOut.get(key);
      const sample = (inflow ?? outflow)!;
      return {
        key,
        symbol: sample.symbol,
        decimals: sample.decimals,
        native: sample.native,
        amount: (inflow?.amount ?? 0n) + (outflow?.amount ?? 0n),
        count: (inflow?.count ?? 0) + (outflow?.count ?? 0),
        received: inflow?.amount ?? 0n,
        sent: outflow?.amount ?? 0n,
      };
    });
    const order = new Map(sortedAssets(rows).map((flow, index) => [flow.key, index]));
    return rows.sort((a, b) => (order.get(a.key) ?? 0) - (order.get(b.key) ?? 0));
  }, [node]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(displayAddress(node.id));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1400);
    } catch {
      setCopied(false);
    }
  };

  const visiblePeers = showAllPeers ? peers : peers.slice(0, PEER_PREVIEW);
  const visibleAssets = showAllAssets ? assets : assets.slice(0, ASSET_PREVIEW);

  return (
    <div className="flex min-h-0 flex-1 flex-col" aria-label="Address details">
      <header className="flex items-start gap-3 border-b border-hairline px-3 py-2">
        <div className="min-w-0 flex-1">
          <span className="inline-flex items-center gap-[6px] text-[10px] uppercase tracking-[0.07em] text-text-secondary">
            <Dot tone={bridge ? 'bridge' : node.kind} />
            {KIND_LABEL[node.kind]}{isRemotePlace(node.id) && chain?.name && <span data-no-i18n> · {chain.name}</span>}{node.root && ' · investigation root'}
          </span>
          {primaryLabel && (
            <div className="mt-1.5 truncate text-sm font-semibold text-text-primary" title={primaryLabel.value}>
              {primaryLabel.value}
            </div>
          )}
          {bridge && (
            <div className="mt-1.5 text-xs font-semibold text-series-bridge" title={bridge.source}>
              <span>Bridge to other chains</span>{bridge.name && <span data-no-i18n> · {bridge.name}</span>}
            </div>
          )}
          <WarningTags labels={node.systemLabels} className="mt-1.5" />
          <div className={primaryLabel ? 'mt-1 break-all font-mono-ui text-[11px] leading-relaxed text-text-secondary' : 'mt-1.5 break-all font-mono-ui text-[12.5px] leading-relaxed'}>
            {displayAddress(node.id)} <CopyAddress address={node.id} />
            {explorer && (
              <a
                href={explorer.url}
                target="_blank"
                rel="noopener noreferrer"
                className={cx(
                  'ml-0.5 inline-grid size-5 flex-none cursor-pointer place-items-center rounded-[4px] align-middle text-text-muted hover:bg-[color-mix(in_srgb,var(--text-primary)_8%,transparent)] hover:text-text-primary',
                  focusRing,
                )}
                title={`Open in ${explorer.name}`}
                aria-label={`Open in ${explorer.name}`}
              >
                <IconExternal size={12} />
              </a>
            )}
            {arkham && (
              <a
                href={arkham.url}
                target="_blank"
                rel="noopener noreferrer"
                className={cx(
                  'ml-0.5 inline-grid size-5 flex-none cursor-pointer place-items-center rounded-[4px] align-middle text-text-muted hover:bg-[color-mix(in_srgb,var(--text-primary)_8%,transparent)] hover:text-text-primary',
                  focusRing,
                )}
                title="Open in Arkham"
                aria-label="Open in Arkham"
              >
                <IconArkham size={12} />
              </a>
            )}
          </div>
        </div>
      </header>

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        {labelsSlot}
        <TagList tags={node.tags} onPickTag={onPickTag} />
        {node.taint && (
          <PanelSection>
            <PanelTitle>Taint · {TAINT_ROLE[node.taint]}</PanelTitle>
            {taintRows.length > 0 ? (
              <table className="w-full border-collapse text-xs [&_td]:border-t [&_td]:border-hairline [&_td]:py-[6px] [&_th]:pb-1.5 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-medium [&_th]:uppercase [&_th]:tracking-[0.06em] [&_th]:text-text-muted [&_.num]:text-right [&_.num]:tabular-nums">
                <thead>
                  <tr>
                    <th>Asset</th>
                    <th className="num">Tainted in</th>
                    <th className="num">Still held</th>
                    {taintRows.some((row) => row.funded > 0n) && <th className="num">Funded</th>}
                  </tr>
                </thead>
                <tbody>
                  {taintRows.map((row) => (
                    <tr key={row.key}>
                      <td title={row.key}>
                        <Dot tone="focus" className="mr-[6px] align-middle" />
                        <span className="inline-block max-w-[92px] overflow-hidden text-ellipsis whitespace-nowrap align-middle font-mono-ui">
                          {row.symbol}
                        </span>
                      </td>
                      <td className="num">{formatUnits(row.received, row.decimals)}</td>
                      <td className="num">{row.held > 0n ? formatUnits(row.held, row.decimals) : '—'}</td>
                      {taintRows.some((other) => other.funded > 0n) && (
                        <td className="num" title="How much of what the traced address received came from here">
                          {row.funded > 0n ? formatUnits(row.funded, row.decimals) : '—'}
                        </td>
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="m-0 text-xs text-text-muted">{TAINT_HINT[node.taint]}</p>
            )}
          </PanelSection>
        )}

        <PanelSection>
          <PanelTitle>Assets · {formatCount(assets.length)}</PanelTitle>
          {assets.length > 0 ? (
            <>
              <table className="w-full border-collapse text-xs [&_td]:border-t [&_td]:border-hairline [&_td]:py-[6px] [&_td:first-child]:whitespace-nowrap [&_th]:pb-1.5 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-medium [&_th]:uppercase [&_th]:tracking-[0.06em] [&_th]:text-text-muted [&_.num]:text-right [&_.num]:tabular-nums">
                <thead>
                  <tr>
                    <th>Asset</th>
                    <th className="num">Received</th>
                    <th className="num">Sent</th>
                  </tr>
                </thead>
                <tbody>
                  {visibleAssets.map((flow) => (
                    <tr key={flow.key}>
                      <td title={flow.native ? nativeSymbol() : flow.key}>
                        <Dot tone={flow.native ? 'focus' : 'token'} className="mr-[6px] align-middle" />
                        <span className="inline-block max-w-[92px] overflow-hidden text-ellipsis whitespace-nowrap align-middle font-mono-ui">
                          {assetLabel(flow)}
                        </span>
                      </td>
                      <td className="num"><div>{formatUnits(flow.received, flow.decimals)}</div>{flow.received > 0n && <Fiat edges={moved.incoming} asset={flow.key} />}</td>
                      <td className="num"><div>{formatUnits(flow.sent, flow.decimals)}</div>{flow.sent > 0n && <Fiat edges={moved.outgoing} asset={flow.key} />}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <FiatTotal label="Received, estimate" edges={moved.incoming} />
              <FiatTotal label="Sent, estimate" edges={moved.outgoing} />
              {assets.length > ASSET_PREVIEW && (
                <Button variant="ghost" className="mt-2" onClick={() => setShowAllAssets((value) => !value)}>
                  {showAllAssets ? `Show top ${ASSET_PREVIEW}` : `Show all ${formatCount(assets.length)}`}
                </Button>
              )}
            </>
          ) : (
            <p className="m-0 text-xs text-text-muted">No transferred assets for this address.</p>
          )}
        </PanelSection>

        <PanelSection>
          <PanelTitle>Activity</PanelTitle>
          <MetaList>
            <div>
              <dt>Transactions</dt>
              <dd>
                {formatCount(node.inCount)} in · {formatCount(node.outCount)} out
              </dd>
            </div>
            <div>
              <dt>Counterparties</dt>
              <dd>{formatCount(node.degree)}</dd>
            </div>
            <div>
              <dt>Blocks</dt>
              <dd>
                {node.firstBlock && !isRemotePlace(node.id) ? <BlockSpanText from={node.firstBlock} to={node.lastBlock} /> : '—'}
              </dd>
            </div>
            <div>
              <dt>First seen</dt>
              <dd title={formatTimestamp(node.firstSeen)}>{formatRelative(node.firstSeen)}</dd>
            </div>
            <div>
              <dt>Last seen</dt>
              <dd title={formatTimestamp(node.lastSeen)}>{formatRelative(node.lastSeen)}</dd>
            </div>
          </MetaList>

          <div className="mt-4">
            <div className="flex gap-1.5">
              <Button
                variant="primary"
                className="min-w-0 flex-1"
                disabled={buildingFromHere || buildFromHereDisabled}
                title={buildFromHereHint ?? undefined}
                onClick={onBuildFromHere}
              >
                {buildingFromHere ? 'Building…' : buildFromHereLabel}
              </Button>
              {onTrace && (
                <Button
                  className="px-2"
                  disabled={tracing}
                  title="Trace funds: where they went and where they came from"
                  onClick={onTrace}
                >
                  <IconFlow size={14} /> {tracing ? 'Tracing…' : 'Trace…'}
                </Button>
              )}
            </div>
            {buildFromHereHint && (
              <p className="mb-0 mt-[6px] text-[11px] text-text-muted">
                {buildFromHereHint}
              </p>
            )}
            {buildFeedback && (
              <p
                className={cx(
                  'mb-0 mt-[6px] text-[11px]',
                  buildFeedback.kind === 'error'
                    ? 'text-critical'
                    : buildFeedback.kind === 'success'
                      ? 'text-good'
                      : 'text-text-muted',
                )}
                role={buildFeedback.kind === 'error' ? 'alert' : 'status'}
              >
                {buildFeedback.message}
              </p>
            )}
            <div className="mt-2 grid grid-cols-3 gap-[6px]">
              <Button variant="ghost" className="px-2" onClick={() => onCenter(node.id)}>
                <IconTarget /> Center
              </Button>
              <Button variant="ghost" className="px-2" onClick={onShowTransactions}>
                <IconTable /> Transactions
              </Button>
              <Button variant="ghost" className="px-2" onClick={copy}>
                <IconCopy /> {copied ? 'Copied' : 'Copy'}
              </Button>
            </div>
            {actionsSlot}
          </div>
        </PanelSection>

        <PanelSection className="p-0">
          <button
            type="button"
            className={cx(
              'flex w-full cursor-pointer items-center justify-between border-0 bg-transparent px-[14px] py-3 text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]',
              focusRing,
            )}
            onClick={() => setPeersOpen((value) => !value)}
            aria-expanded={peersOpen}
          >
            <span className="text-[10px] font-semibold uppercase tracking-[0.09em] text-text-muted">
              Counterparties · {formatCount(peers.length)}
            </span>
            <IconChevron className={cx('transition-transform duration-150', peersOpen && 'rotate-180')} />
          </button>
          {peersOpen && <div className="grid gap-px px-[6px] pb-3">
            {visiblePeers.map((peer) => {
              const net = peer.received - peer.sent;
              return (
                <div key={peer.id} className="flex items-center gap-0.5">
                <button
                  type="button"
                  className={cx(
                    'grid w-full cursor-pointer grid-cols-[auto_1fr_auto] items-center gap-2 rounded-ui-sm border-0 bg-transparent px-2 py-[7px] text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)]',
                    focusRing,
                  )}
                  onClick={() => onSelect(peer.id)}
                  title={displayAddress(peer.id)}
                >
                  <Dot tone={peer.kind} />
                  <span className="overflow-hidden text-ellipsis font-mono-ui text-xs">
                    {addressName(peer.id, 10, 6)}
                  </span>
                  <span className="text-xs tabular-nums text-text-secondary">
                    {peer.hasEth ? (
                      <>
                        {net >= 0n ? '+' : '−'}
                        {formatEth(net >= 0n ? net : -net)} {nativeSymbol()}
                      </>
                    ) : (
                      `${formatCount(peer.txs)} tx`
                    )}
                  </span>
                </button>
                <CopyAddress address={peer.id} />
                </div>
              );
            })}
          </div>}
          {peersOpen && peers.length > PEER_PREVIEW && (
            <Button
              variant="ghost"
              className="mb-3 ml-3"
              onClick={() => setShowAllPeers((value) => !value)}
            >
              {showAllPeers ? 'Show top 10' : `Show all ${formatCount(peers.length)}`}
            </Button>
          )}
        </PanelSection>
      </div>
    </div>
  );
}
