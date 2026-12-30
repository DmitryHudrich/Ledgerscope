import type { ChainInfo, CrossingLink, CrossingStatus } from '../api/types';
import { t } from '../i18n';
import { explorerLink } from '../lib/chain';
import { crossingNetwork } from '../lib/crossChain';
import { formatTimestamp } from '../lib/format';
import { CopyAddress } from './CopyAddress';

const STATUS: Record<CrossingStatus, string> = {
  linked: 'Found by the order number both chains carry',
  not_found: 'The other side was not found in the time searched. The order may still be open.',
  chain_not_served: 'The money went to a chain that is not connected here, so the trace stops at the bridge',
  unsearchable: 'The other side cannot be checked by an order number, so it is not linked',
  not_followed: 'The trace was started without following bridges',
  limit_reached: 'Too many bridge transfers in one trace, this one was not followed',
  failed: 'The other chain did not answer, try again later',
};

function Side({ title, side, chains }: { title: string; side: CrossingLink['near']; chains: ChainInfo[] }) {
  const chain = chains.find((item) => item.chain_id === side.chain_id) ?? null;
  const link = explorerLink(chain, side.tx_hash, 'tx')?.url ?? null;
  return (
    <div className="grid gap-0.5">
      <span className="text-text-muted">{title}{chain && <span data-no-i18n> · {chain.name}</span>}</span>
      <span title={formatTimestamp(side.timestamp)}>{formatTimestamp(side.timestamp)}</span>
      {side.party && <span className="break-all font-mono-ui"><span data-no-i18n>{side.party}</span> <CopyAddress address={side.party} /></span>}
      {link
        ? <a className="break-all font-mono-ui text-accent" href={link} target="_blank" rel="noreferrer" data-no-i18n>{side.tx_hash}</a>
        : <span className="break-all font-mono-ui" data-no-i18n>{side.tx_hash}</span>}
    </div>
  );
}

export function CrossingCard({ crossing, chains, amounts = [] }: { crossing: CrossingLink; chains: ChainInfo[]; amounts?: string[] }) {
  const network = crossingNetwork(crossing) ?? t('unknown network');
  const departure = crossing.side === 'departure';
  return (
    <div className="grid gap-1.5 rounded-ui-sm border border-hairline px-2 py-1.5 text-[11px]">
      <span className="font-medium"><span data-no-i18n>{crossing.name}</span> · <span>{departure ? 'went to' : 'came from'}</span> <span data-no-i18n>{network}</span></span>
      {amounts.length > 0 && <span className="tabular-nums" data-no-i18n>{amounts.join(' · ')}</span>}
      <span className="text-text-secondary">{STATUS[crossing.status]}</span>
      {crossing.recipient && (
        <span className="break-all font-mono-ui"><span className="font-sans text-text-muted">Recipient</span> <span data-no-i18n>{crossing.recipient}</span> <CopyAddress address={crossing.recipient} /></span>
      )}
      <Side title={departure ? 'Sent' : 'Received'} side={crossing.near} chains={chains} />
      {crossing.far && <Side title={departure ? 'Received' : 'Sent'} side={crossing.far} chains={chains} />}
      <span className="break-all text-text-muted"><span>Order</span> <span className="font-mono-ui" data-no-i18n>{crossing.id}</span></span>
      <span className="text-text-muted"><span>Source</span> <span data-no-i18n>{crossing.source.kind}:{crossing.source.name} v{crossing.source.version}</span></span>
    </div>
  );
}
