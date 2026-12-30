import type { ReactNode } from 'react';

import { edgeLabel } from '../api/edges';
import { toneLabel } from '../graph/toneLabel';
import { LinkActs } from './LinkActs';
import { formatCount, formatTimestamp, formatUnits } from '../lib/format';
import type { GraphLink } from '../graph/model';
import type { GraphGroup } from '../lib/groups';
import { GroupPicker } from './GroupPicker';
import { TagList } from './TagList';
import { CopyAddress } from './CopyAddress';
import { IconEyeOff, IconTable } from './Icons';
import { Button, MetaList, PanelSection, PanelTitle, Tag } from './ui';
import { Fiat, FiatTotal } from './Fiat';
import { addressName } from '../lib/labelDisplay';
import type { LinkBridge } from '../lib/bridges';

export function EdgeInspector({ link, bridge, crossingSlot, onShowTransactions, groups, onGroup, onHide, onPickTag, onRaw, caseSlot }: {
  link: GraphLink;
  bridge?: LinkBridge;
  crossingSlot?: ReactNode;
  onPickTag?: (key: string) => void;
  onShowTransactions: () => void;
  groups: GraphGroup[];
  onGroup: (target: string | { name: string }) => void;
  onHide: () => void;
  onRaw: (tx: { tx_hash: string; block_number: number; chain_id?: number; chain_block?: number }) => void;
  caseSlot?: ReactNode;
}) {
  const first = link.txs[0];
  return (
    <div className="flex min-h-0 flex-1 flex-col" aria-label="Transfer details">
      <header className="flex items-start justify-between border-b border-hairline px-3 py-2">
        <div><div className="text-[10px] uppercase tracking-[.07em] text-text-secondary">Transfer</div><h2 className="m-0 mt-1 text-sm font-semibold">{addressName(link.source.id, 7, 5)} → {addressName(link.target.id, 7, 5)}</h2></div>
      </header>
      <PanelSection>
        <PanelTitle>Interaction</PanelTitle>
        {bridge && (
          <p className="mb-2 mt-0 text-xs font-semibold text-series-bridge">
            <span>{bridge.flow === 'out' ? 'Left the chain through a bridge' : 'Arrived through a bridge'}</span>{bridge.name && <span data-no-i18n> · {bridge.name}</span>}
          </p>
        )}
        {bridge && crossingSlot}
        <MetaList>
          <div><dt>From</dt><dd className="font-mono-ui">{addressName(link.source.id, 9, 6)} <CopyAddress address={link.source.id} /></dd></div>
          <div><dt>To</dt><dd className="font-mono-ui">{addressName(link.target.id, 9, 6)} <CopyAddress address={link.target.id} /></dd></div>
          <div><dt>Transactions</dt><dd>{formatCount(link.count)}</dd></div>
          <div><dt>Type</dt><dd>{link.count === 1 && first ? edgeLabel(first) : toneLabel(link.tone)}</dd></div>
          {link.assets.length > 0 && <div><dt>Assets</dt><dd>{link.assets.map((asset) => <Tag key={asset.key}>{formatUnits(asset.amount, asset.decimals)} {asset.symbol} <Fiat edges={link.txs} asset={asset.key} /></Tag>)}</dd></div>}
          <LinkActs edges={link.txs} />
          {link.count === 1 && first && <><div><dt>Block</dt><dd>{formatCount(first.chain_block ?? first.block_number)}</dd></div><div><dt>Timestamp</dt><dd title={formatTimestamp(first.timestamp)}>{formatTimestamp(first.timestamp)}</dd></div></>}
        </MetaList>
        <FiatTotal label="Estimated value" edges={link.txs} />
        {link.count === 1 && first && <p className="mb-0 mt-3 break-all font-mono-ui text-[11px] text-text-muted">{first.tx_hash}</p>}
        {link.count === 1 && first && first.kind !== 'crossing' && <Button className="mt-3 w-full" onClick={() => onRaw(first)}>Raw transaction</Button>}
        <Button variant="primary" className="mt-4 w-full" onClick={onShowTransactions}><IconTable /> View transactions ({formatCount(link.count)})</Button>
        <div className="mt-3 grid gap-2">
          <GroupPicker groups={groups} onPick={onGroup} label={link.count === 1 ? 'Add the transaction to group' : `Add ${link.count} transactions to group`} />
          <Button onClick={onHide}><IconEyeOff size={14} /> Hide {link.count === 1 ? 'transaction' : `${formatCount(link.count)} transactions`}</Button>
        </div>
      </PanelSection>
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        {caseSlot}
        <TagList tags={[...link.tags, ...link.source.tags, ...link.target.tags]} onPickTag={onPickTag} />
      </div>
    </div>
  );
}
