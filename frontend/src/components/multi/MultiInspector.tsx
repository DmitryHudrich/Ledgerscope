import { useMemo } from 'react';

import type { Me } from '../../api/account';
import type { AddressInfo } from '../../api/registry';
import type { UserLabel } from '../../api/account';
import { isUserLabelSource } from '../../api/account';
import { isAddressNode } from '../../graph/entityView';
import { getPrimarySystemLabel } from '../../graph/labels';
import { assetLabel, edgesOf, sortedAssets, type GraphModel, type GraphNode } from '../../graph/model';
import { displayAddress, nativeSymbol } from '../../lib/chain';
import {
  formatCount,
  formatEth,
  formatRelative,
  formatTimestamp,
  formatUnits,
  shortAddress,
  weiToEth,
} from '../../lib/format';
import type { GraphGroup } from '../../lib/groups';
import { BlockSpanText } from '../BlockSpanText';
import { CopyAddress } from '../CopyAddress';
import { GroupPicker } from '../GroupPicker';
import { IconChevron, IconClose, IconEyeOff, IconFocus } from '../Icons';
import { TagList } from '../TagList';
import { Button, Dot, MetaList, PanelSection, PanelTitle, cx, focusRing } from '../ui';
import { WARNING_TONE } from '../WarningTags';
import { EntitySummary } from './EntitySummary';
import { MultiLabels } from './MultiLabels';
import { addressName } from '../../lib/labelDisplay';
import { flag, useStored } from '../../lib/stored';
import { Fiat, FiatTotal } from '../Fiat';

interface Props {
  ids: Set<string>;
  model: GraphModel;
  chainId: number | null;
  me: Me | null;
  accountsEnabled: boolean;
  readOnly: boolean;
  groups: GraphGroup[];
  scanning: boolean;
  scannable: number;
  fadedCount: number;
  onSignIn: () => void;
  onOpenEntity: (id: string) => void;
  onRegistryChanged: (address: string, info: AddressInfo) => void;
  onLabelsChanged: (labels: Map<string, UserLabel[]>) => void;
  onIsolate: (id: string) => void;
  onDeselect: (id: string) => void;
  onPickTag: (key: string) => void;
  onGroup: (target: string | { name: string }) => void;
  onFade: () => void;
  onRestore: () => void;
  onScan: () => void;
  onTrace?: () => void;
  onRemove: () => void;
  onClear: () => void;
}

const WALLET_PREVIEW = 10;
const ASSET_PREVIEW = 8;
const PEER_PREVIEW = 10;
const TAG_LIMIT = 60;

const TABLE = 'w-full border-collapse text-xs [&_td]:border-t [&_td]:border-hairline [&_td]:py-[6px] [&_td:first-child]:whitespace-nowrap [&_th]:pb-1.5 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-medium [&_th]:uppercase [&_th]:tracking-[0.06em] [&_th]:text-text-muted [&_.num]:text-right [&_.num]:tabular-nums';

export function MultiInspector(props: Props) {
  const { ids, model, chainId, me, accountsEnabled, readOnly, groups, scanning, scannable, fadedCount } = props;
  const [showAllWallets, setShowAllWallets] = useStored('selection.all-wallets', false, flag);
  const [showAllAssets, setShowAllAssets] = useStored('selection.all-assets', false, flag);
  const [showAllPeers, setShowAllPeers] = useStored('selection.all-peers', false, flag);
  const [peersOpen, setPeersOpen] = useStored('selection.peers-open', false, flag);

  const nodes = useMemo(
    () => [...ids].map((id) => model.byId.get(id)).filter((node): node is GraphNode => node !== undefined),
    [ids, model],
  );
  const wallets = useMemo(() => nodes.filter((node) => node.kind !== 'swap'), [nodes]);
  const swaps = useMemo(() => nodes.filter((node) => node.kind === 'swap'), [nodes]);
  const addresses = useMemo(() => wallets.map((node) => node.id).filter(isAddressNode), [wallets]);

  const systemLabels = useMemo(() => {
    const byValue = new Map<string, { value: string; sources: Set<string>; wallets: string[]; warning: boolean }>();
    for (const node of wallets) {
      for (const label of node.systemLabels) {
        if (isUserLabelSource(label.source)) continue;
        const key = `${label.warning ? 'warning' : 'name'}:${label.value}`;
        let entry = byValue.get(key);
        if (!entry) {
          entry = { value: label.value, sources: new Set(), wallets: [], warning: label.warning === true };
          byValue.set(key, entry);
        }
        if (label.source) entry.sources.add(label.source);
        if (!entry.wallets.includes(node.id)) entry.wallets.push(node.id);
      }
    }
    return [...byValue.entries()].sort((a, b) => Number(b[1].warning) - Number(a[1].warning) || b[1].wallets.length - a[1].wallets.length);
  }, [wallets]);

  const tags = useMemo(() => nodes.flatMap((node) => node.tags).slice(0, TAG_LIMIT), [nodes]);

  const assets = useMemo(() => {
    const totals = new Map<string, { key: string; symbol: string; decimals: number | null; native: boolean; received: bigint; sent: bigint; amount: bigint; count: number }>();
    for (const node of wallets) {
      for (const [direction, flows] of [['in', node.assetsIn], ['out', node.assetsOut]] as const) {
        for (const [key, flow] of flows) {
          let row = totals.get(key);
          if (!row) {
            row = { key, symbol: flow.symbol, decimals: flow.decimals, native: flow.native, received: 0n, sent: 0n, amount: 0n, count: 0 };
            totals.set(key, row);
          }
          if (direction === 'in') row.received += flow.amount;
          else row.sent += flow.amount;
          row.amount += flow.amount;
          row.count += flow.count;
        }
      }
    }
    const rows = [...totals.values()];
    const order = new Map(sortedAssets(rows).map((flow, index) => [flow.key, index]));
    return rows.sort((a, b) => (order.get(a.key) ?? 0) - (order.get(b.key) ?? 0));
  }, [wallets]);

  const moved = useMemo(() => {
    const parts = wallets.map((node) => edgesOf(model, node.id));
    return { incoming: parts.flatMap((part) => part.incoming), outgoing: parts.flatMap((part) => part.outgoing) };
  }, [model, wallets]);

  const activity = useMemo(() => {
    let inCount = 0;
    let outCount = 0;
    let firstBlock = 0;
    let lastBlock = 0;
    let firstSeen = 0;
    let lastSeen = 0;
    for (const node of wallets) {
      inCount += node.inCount;
      outCount += node.outCount;
      if (node.firstBlock && (!firstBlock || node.firstBlock < firstBlock)) firstBlock = node.firstBlock;
      if (node.lastBlock > lastBlock) lastBlock = node.lastBlock;
      if (node.firstSeen && (!firstSeen || node.firstSeen < firstSeen)) firstSeen = node.firstSeen;
      if (node.lastSeen > lastSeen) lastSeen = node.lastSeen;
    }
    const internal = model.links.filter((link) => ids.has(link.source.id) && ids.has(link.target.id)).length;
    return { inCount, outCount, firstBlock, lastBlock, firstSeen, lastSeen, internal };
  }, [ids, model, wallets]);

  const peers = useMemo(() => {
    const byId = new Map<string, { id: string; kind: GraphNode['kind']; received: bigint; sent: bigint; txs: number; hasEth: boolean }>();
    for (const node of wallets) {
      for (const link of model.linksByNode.get(node.id) ?? []) {
        const outgoing = link.source.id === node.id;
        const other = outgoing ? link.target : link.source;
        if (ids.has(other.id)) continue;
        let peer = byId.get(other.id);
        if (!peer) {
          peer = { id: other.id, kind: other.kind, received: 0n, sent: 0n, txs: 0, hasEth: false };
          byId.set(other.id, peer);
        }
        peer.txs += link.count;
        if (link.value > 0n) peer.hasEth = true;
        if (outgoing) peer.sent += link.value;
        else peer.received += link.value;
      }
    }
    return [...byId.values()].sort((a, b) => {
      const delta = weiToEth(b.received + b.sent) - weiToEth(a.received + a.sent);
      return delta !== 0 ? delta : b.txs - a.txs;
    });
  }, [ids, model, wallets]);

  const visibleWallets = showAllWallets ? wallets : wallets.slice(0, WALLET_PREVIEW);
  const visibleAssets = showAllAssets ? assets : assets.slice(0, ASSET_PREVIEW);
  const visiblePeers = showAllPeers ? peers : peers.slice(0, PEER_PREVIEW);

  const row = (node: GraphNode) => {
    const primary = getPrimarySystemLabel(node.systemLabels);
    return (
      <div key={node.id} className="group flex items-center gap-0.5">
        <button
          type="button"
          className={cx('grid min-w-0 flex-1 cursor-pointer grid-cols-[auto_minmax(0,1fr)] items-center gap-2 rounded-ui-sm border-0 bg-transparent px-2 py-[6px] text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)]', focusRing)}
          onClick={() => props.onIsolate(node.id)}
          title={`${displayAddress(node.id)}\n${node.kind === 'swap' ? 'Inspect only this swap' : 'Inspect only this wallet'}`}
        >
          <Dot tone={node.kind} />
          <span className="min-w-0">
            {primary && <span className="block truncate text-[13px] font-medium">{primary.value}</span>}
            <span className="block truncate font-mono-ui text-xs text-text-secondary">{shortAddress(node.id, 10, 6)}</span>
          </span>
        </button>
        <CopyAddress address={node.id} />
        <Button
          variant="ghost"
          icon
          className="size-6 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
          onClick={() => props.onDeselect(node.id)}
          aria-label="Remove from selection"
          title="Remove from selection"
        >
          <IconClose size={12} />
        </Button>
      </div>
    );
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col" aria-label="Selected addresses">
      <header className="flex items-start justify-between border-b border-hairline px-3 py-2">
        <div>
          <div className="text-[10px] uppercase tracking-[.07em] text-text-secondary">Selection</div>
          <h2 className="m-0 mt-1 text-base font-semibold">{formatCount(wallets.length)} wallets selected</h2>
        </div>
      </header>

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        <PanelSection>
          <PanelTitle>Wallets · {formatCount(wallets.length)}</PanelTitle>
          <div className="grid gap-px">
            {visibleWallets.map(row)}
          </div>
          {wallets.length > WALLET_PREVIEW && (
            <Button variant="ghost" className="mt-2" onClick={() => setShowAllWallets((value) => !value)}>
              {showAllWallets ? `Show first ${WALLET_PREVIEW}` : `Show all ${formatCount(wallets.length)}`}
            </Button>
          )}
        </PanelSection>

        {swaps.length > 0 && (
          <PanelSection>
            <PanelTitle>Swaps · {formatCount(swaps.length)}</PanelTitle>
            <div className="grid gap-px">{swaps.map(row)}</div>
          </PanelSection>
        )}

        {accountsEnabled && addresses.length > 0 && (
          <EntitySummary
            me={me}
            chainId={chainId}
            addresses={addresses}
            readOnly={readOnly}
            onOpenEntity={props.onOpenEntity}
            onChanged={props.onRegistryChanged}
          />
        )}
        {accountsEnabled && addresses.length > 0 && (
          <MultiLabels
            me={me}
            chainId={chainId}
            addresses={addresses}
            readOnly={readOnly}
            onSignIn={props.onSignIn}
            onChanged={props.onLabelsChanged}
          />
        )}

        <TagList tags={tags} onPickTag={props.onPickTag} />

        {systemLabels.length > 0 && (
          <PanelSection>
            <PanelTitle>System labels · {formatCount(systemLabels.length)}</PanelTitle>
            <div className="flex flex-wrap gap-1.5">
              {systemLabels.map(([key, entry]) => (
                <span
                  key={key}
                  className={cx('inline-flex max-w-full items-center gap-1.5 rounded-ui-sm border px-2 py-1 text-[11px]', entry.warning ? WARNING_TONE : 'border-hairline bg-[color-mix(in_srgb,var(--accent)_8%,transparent)] text-text-primary')}
                  title={[...entry.sources].length > 0 ? `Source: ${[...entry.sources].join(', ')}` : undefined}
                >
                  <span className="truncate">{entry.warning ? `⚠ ${entry.value}` : entry.value}</span>
                  {entry.wallets.length > 1 && <span className="text-text-muted">×{entry.wallets.length}</span>}
                </span>
              ))}
            </div>
          </PanelSection>
        )}

        <PanelSection>
          <PanelTitle>Assets · {formatCount(assets.length)}</PanelTitle>
          {assets.length > 0 ? (
            <>
              <table className={TABLE}>
                <thead>
                  <tr><th>Asset</th><th className="num">Received</th><th className="num">Sent</th></tr>
                </thead>
                <tbody>
                  {visibleAssets.map((flow) => (
                    <tr key={flow.key}>
                      <td title={flow.native ? nativeSymbol() : flow.key}>
                        <Dot tone={flow.native ? 'focus' : 'token'} className="mr-[6px] align-middle" />
                        <span className="inline-block max-w-[92px] overflow-hidden text-ellipsis whitespace-nowrap align-middle font-mono-ui">{assetLabel(flow)}</span>
                      </td>
                      <td className="num"><div>{formatUnits(flow.received, flow.decimals)}</div>{flow.received > 0n && <Fiat edges={moved.incoming} asset={flow.key} />}</td>
                      <td className="num"><div>{formatUnits(flow.sent, flow.decimals)}</div>{flow.sent > 0n && <Fiat edges={moved.outgoing} asset={flow.key} />}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <FiatTotal label="Received, estimate" edges={moved.incoming} />
              <FiatTotal label="Sent, estimate" edges={moved.outgoing} />
              {activity.internal > 0 && (
                <p className="mb-0 mt-2 text-[10px] text-text-muted">Transfers between selected wallets count on both sides.</p>
              )}
              {assets.length > ASSET_PREVIEW && (
                <Button variant="ghost" className="mt-2" onClick={() => setShowAllAssets((value) => !value)}>
                  {showAllAssets ? `Show top ${ASSET_PREVIEW}` : `Show all ${formatCount(assets.length)}`}
                </Button>
              )}
            </>
          ) : (
            <p className="m-0 text-xs text-text-muted">No transferred assets for these wallets.</p>
          )}
        </PanelSection>

        <PanelSection>
          <PanelTitle>Activity</PanelTitle>
          <MetaList>
            <div><dt>Transactions</dt><dd>{formatCount(activity.inCount)} in · {formatCount(activity.outCount)} out</dd></div>
            <div><dt>Between selected</dt><dd>{formatCount(activity.internal)}</dd></div>
            <div><dt>Counterparties</dt><dd>{formatCount(peers.length)}</dd></div>
            <div><dt>Blocks</dt><dd>{activity.firstBlock ? <BlockSpanText from={activity.firstBlock} to={activity.lastBlock} /> : '—'}</dd></div>
            <div><dt>First seen</dt><dd title={formatTimestamp(activity.firstSeen)}>{formatRelative(activity.firstSeen)}</dd></div>
            <div><dt>Last seen</dt><dd title={formatTimestamp(activity.lastSeen)}>{formatRelative(activity.lastSeen)}</dd></div>
          </MetaList>
          <div className="mt-4 grid gap-2">
            <Button
              variant="primary"
              onClick={props.onScan}
              disabled={scanning || scannable === 0}
              title="Add the selected addresses as investigation roots and scan from all of them at once"
            >
              {scanning ? 'Scanning…' : scannable === 0 ? 'Already scanned from these' : `Scan from ${formatCount(scannable)} selected`}
            </Button>
            {props.onTrace && (
              <Button onClick={props.onTrace} disabled={scanning || wallets.length === 0} title="Trace funds of the selected addresses together">
                Trace funds of {formatCount(wallets.length)} selected…
              </Button>
            )}
            <GroupPicker groups={groups} onPick={props.onGroup} />
            <div className="grid grid-cols-2 gap-2">
              {fadedCount === ids.size ? (
                <Button onClick={props.onRestore}><IconFocus size={14} /> Restore</Button>
              ) : (
                <Button onClick={props.onFade} title="Make them and their transactions dim, see Focus"><IconFocus size={14} /> Fade</Button>
              )}
              <Button onClick={props.onRemove}><IconEyeOff size={14} /> Hide</Button>
            </div>
            <Button variant="ghost" onClick={props.onClear}>Clear selection</Button>
          </div>
        </PanelSection>

        <PanelSection className="p-0">
          <button
            type="button"
            className={cx('flex w-full cursor-pointer items-center justify-between border-0 bg-transparent px-[14px] py-3 text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_4%,transparent)]', focusRing)}
            onClick={() => setPeersOpen((value) => !value)}
            aria-expanded={peersOpen}
          >
            <span className="text-[10px] font-semibold uppercase tracking-[0.09em] text-text-muted">Counterparties · {formatCount(peers.length)}</span>
            <IconChevron className={cx('transition-transform duration-150', peersOpen && 'rotate-180')} />
          </button>
          {peersOpen && (
            <div className="grid gap-px px-[6px] pb-3">
              {visiblePeers.map((peer) => {
                const net = peer.received - peer.sent;
                return (
                  <div key={peer.id} className="flex items-center gap-0.5">
                    <button
                      type="button"
                      className={cx('grid w-full cursor-pointer grid-cols-[auto_1fr_auto] items-center gap-2 rounded-ui-sm border-0 bg-transparent px-2 py-[7px] text-left hover:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)]', focusRing)}
                      onClick={() => props.onIsolate(peer.id)}
                      title={displayAddress(peer.id)}
                    >
                      <Dot tone={peer.kind} />
                      <span className="overflow-hidden text-ellipsis font-mono-ui text-xs">{addressName(peer.id, 10, 6)}</span>
                      <span className="text-xs tabular-nums text-text-secondary">
                        {peer.hasEth ? <>{net >= 0n ? '+' : '−'}{formatEth(net >= 0n ? net : -net)} {nativeSymbol()}</> : `${formatCount(peer.txs)} tx`}
                      </span>
                    </button>
                    <CopyAddress address={peer.id} />
                  </div>
                );
              })}
            </div>
          )}
          {peersOpen && peers.length > PEER_PREVIEW && (
            <Button variant="ghost" className="mb-3 ml-3" onClick={() => setShowAllPeers((value) => !value)}>
              {showAllPeers ? 'Show top 10' : `Show all ${formatCount(peers.length)}`}
            </Button>
          )}
        </PanelSection>
      </div>
    </div>
  );
}
