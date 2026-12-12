import { edgeLabel } from '../api/edges';
import { formatCount, formatTimestamp, formatUnits, shortAddress } from '../lib/format';
import type { GraphLink } from '../graph/model';
import type { GraphGroup } from '../lib/groups';
import { GroupPicker } from './GroupPicker';
import { TagList } from './TagList';
import { PinButton } from './PinButton';
import { CopyAddress } from './CopyAddress';
import { IconClose, IconEyeOff, IconTable } from './Icons';
import { Button, MetaList, Panel, PanelSection, PanelTitle, Tag } from './ui';

const shell = 'absolute bottom-[var(--sheet-h)] right-0 top-0 z-10 flex w-[var(--inspector-w)] animate-drawer-in flex-col overflow-hidden bg-surface-1 shadow-none backdrop-blur-none transition-[width] duration-200 ease-[cubic-bezier(0.22,0.61,0.36,1)]';

export function EdgeInspector({ link, onClose, pinned, onTogglePin, onShowTransactions, groups, onGroup, onHide, onPickTag }: {
  link: GraphLink;
  onPickTag?: (key: string) => void;
  onClose: () => void;
  pinned: boolean;
  onTogglePin: () => void;
  onShowTransactions: () => void;
  groups: GraphGroup[];
  onGroup: (target: string | { name: string }) => void;
  onHide: () => void;
}) {
  const first = link.txs[0];
  return (
    <Panel as="aside" className={shell} style={{ borderRadius: 0, borderWidth: 0, borderLeftWidth: 1 }} aria-label="Transfer details">
      <header className="flex items-start justify-between border-b border-hairline px-3 py-2">
        <div><div className="text-[10px] uppercase tracking-[.07em] text-text-secondary">Transfer</div><h2 className="m-0 mt-1 text-sm font-semibold">{shortAddress(link.source.id, 7, 5)} → {shortAddress(link.target.id, 7, 5)}</h2></div>
        <div className="flex flex-none items-center gap-0.5">
          <PinButton pinned={pinned} onToggle={onTogglePin} />
          <Button variant="ghost" icon onClick={onClose} aria-label="Close transfer details"><IconClose /></Button>
        </div>
      </header>
      <PanelSection>
        <PanelTitle>Interaction</PanelTitle>
        <MetaList>
          <div><dt>From</dt><dd className="font-mono-ui">{shortAddress(link.source.id, 9, 6)} <CopyAddress address={link.source.id} /></dd></div>
          <div><dt>To</dt><dd className="font-mono-ui">{shortAddress(link.target.id, 9, 6)} <CopyAddress address={link.target.id} /></dd></div>
          <div><dt>Transactions</dt><dd>{formatCount(link.count)}</dd></div>
          <div><dt>Type</dt><dd>{link.count === 1 && first ? edgeLabel(first) : 'Aggregated transfers'}</dd></div>
          {link.assets.length > 0 && <div><dt>Assets</dt><dd>{link.assets.map((asset) => <Tag key={asset.key}>{formatUnits(asset.amount, asset.decimals)} {asset.symbol}</Tag>)}</dd></div>}
          {link.count === 1 && first && <><div><dt>Block</dt><dd>{formatCount(first.block_number)}</dd></div><div><dt>Timestamp</dt><dd title={formatTimestamp(first.timestamp)}>{formatTimestamp(first.timestamp)}</dd></div></>}
        </MetaList>
        {link.count === 1 && first && <p className="mb-0 mt-3 break-all font-mono-ui text-[11px] text-text-muted">{first.tx_hash}</p>}
        <Button variant="primary" className="mt-4 w-full" onClick={onShowTransactions}><IconTable /> View transactions ({formatCount(link.count)})</Button>
        <div className="mt-3 grid gap-2">
          <GroupPicker groups={groups} onPick={onGroup} label={link.count === 1 ? 'Add the transaction to group' : `Add ${link.count} transactions to group`} />
          <Button onClick={onHide}><IconEyeOff size={14} /> Hide {link.count === 1 ? 'transaction' : `${formatCount(link.count)} transactions`}</Button>
        </div>
      </PanelSection>
      <div className="overflow-y-auto overscroll-contain">
        <TagList tags={[...link.tags, ...link.source.tags, ...link.target.tags]} onPickTag={onPickTag} />
      </div>
    </Panel>
  );
}
