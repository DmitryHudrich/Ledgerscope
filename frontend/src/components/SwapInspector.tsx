import { useState } from 'react';

import type { SettledSwap, SwapParty } from '../api/types';
import { formatTimestamp, shortHash } from '../lib/format';
import { addressName } from '../lib/labelDisplay';
import { isOwnSwap, swapAmount, swapSymbols, swapTotals } from '../lib/swapNodes';
import { CopyAddress } from './CopyAddress';
import { Button, MetaList, PanelSection, PanelTitle, cx, focusRing } from './ui';

interface Props {
  swaps: SettledSwap[];
  onSelect: (id: string) => void;
  onRaw: (tx: { tx_hash: string; block_number: number }) => void;
  onHide: (hashes: string[]) => void;
}

function Party({ party, onSelect }: { party: SwapParty; onSelect: (id: string) => void }) {
  const name = party.labels.find((label) => !label.warning && label.value.trim() !== '')?.value ?? addressName(party.address, 8, 6);
  return (
    <span className="inline-flex items-center gap-1">
      <button type="button" className={cx('cursor-pointer border-0 bg-transparent p-0 text-accent hover:underline', focusRing)} data-no-i18n onClick={() => onSelect(party.address.toLowerCase())}>{name}</button>
      <CopyAddress address={party.address} />
    </span>
  );
}

function paidIn(swap: SettledSwap): string {
  return swapAmount(swap.amount_in, swap.token_in, swap.symbol_in, swap.decimals_in);
}

function gotOut(swap: SettledSwap, amount: string): string {
  return swapAmount(amount, swap.token_out, swap.symbol_out, swap.decimals_out);
}

function OneSwap({ swap, onSelect, onRaw, onHide, onBack }: { swap: SettledSwap; onBack?: () => void } & Omit<Props, 'swaps'>) {
  const { paid, got } = swapSymbols(swap);
  const extras = swap.extras ?? [];
  return (
    <PanelSection>
      {onBack && <Button variant="ghost" onClick={onBack}>All swaps</Button>}
      <PanelTitle>{isOwnSwap(swap) ? 'Swap to itself' : 'Swap'}</PanelTitle>
      <h2 className="m-0 text-sm font-semibold" data-no-i18n>{paid} → {got}</h2>
      <MetaList>
        <div><dt>Paid by</dt><dd><Party party={swap.payer} onSelect={onSelect} /></dd></div>
        <div><dt>Paid</dt><dd data-no-i18n>{paidIn(swap)}</dd></div>
        {swap.received.map(({ recipient, amount }) => (
          <div key={recipient.address}>
            <dt>Received</dt>
            <dd className="grid justify-items-end"><Party party={recipient} onSelect={onSelect} /><span data-no-i18n>{gotOut(swap, amount)}</span></dd>
          </div>
        ))}
        {extras.map(({ recipient, token, symbol, decimals, amount }) => (
          <div key={`${token}:${recipient.address}`}>
            <dt>Also received</dt>
            <dd className="grid justify-items-end"><Party party={recipient} onSelect={onSelect} /><span data-no-i18n>{swapAmount(amount, token, symbol, decimals)}</span></dd>
          </div>
        ))}
        <div><dt>Through</dt><dd data-no-i18n>{swap.protocols.join(', ')}</dd></div>
        <div><dt>Transaction</dt><dd className="font-mono-ui" data-no-i18n>{shortHash(swap.tx_hash)} <CopyAddress address={swap.tx_hash} /></dd></div>
        <div><dt>Block</dt><dd data-no-i18n>{swap.block_number}</dd></div>
        <div><dt>Timestamp</dt><dd data-no-i18n>{formatTimestamp(swap.timestamp)}</dd></div>
      </MetaList>
      <p className="mb-0 mt-3 text-[11px] leading-snug text-text-muted">One transaction, not an address. Its transfers balance exactly: one payer, one token paid, one token bought. Pools and routers are folded into this node.</p>
      {extras.length > 0 && <p className="mb-0 mt-2 text-[11px] leading-snug text-text-muted">The same transaction also sent smaller amounts in other tokens. The chain does not say why: it can be a service fee or change.</p>}
      <div className="mt-3 grid gap-2">
        <Button onClick={() => onRaw(swap)}>Raw transaction</Button>
        <Button onClick={() => onHide([swap.tx_hash])}>Hide transaction</Button>
      </div>
    </PanelSection>
  );
}

export function SwapInspector({ swaps, onSelect, onRaw, onHide }: Props) {
  const [opened, setOpened] = useState<string | null>(null);
  const chosen = swaps.length === 1 ? swaps[0] : swaps.find((swap) => swap.tx_hash === opened);
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto" aria-label="Swap details">
      {chosen ? (
        <OneSwap swap={chosen} onSelect={onSelect} onRaw={onRaw} onHide={onHide} onBack={swaps.length > 1 ? () => setOpened(null) : undefined} />
      ) : (
        <PanelSection>
          <PanelTitle>Swaps of one wallet</PanelTitle>
          <h2 className="m-0 text-sm font-semibold"><Party party={swaps[0].payer} onSelect={onSelect} /></h2>
          <MetaList>
            {swapTotals(swaps).map((total) => (
              <div key={total.key}><dt data-no-i18n>×{total.count}</dt><dd data-no-i18n>{total.paid} → {total.got}</dd></div>
            ))}
          </MetaList>
          <ul className="m-0 mt-3 grid list-none gap-1 p-0 text-xs">
            {swaps.map((swap) => (
              <li key={swap.tx_hash}>
                <button type="button" className={cx('grid w-full cursor-pointer gap-[2px] rounded border border-hairline bg-transparent px-2 py-[5px] text-left text-text-primary hover:border-accent', focusRing)} data-no-i18n onClick={() => setOpened(swap.tx_hash)}>
                  <span className="tabular-nums">{paidIn(swap)} → {swap.received.map(({ amount }) => gotOut(swap, amount)).join(', ')}</span>
                  <span className="text-[11px] text-text-muted">{formatTimestamp(swap.timestamp)} · {shortHash(swap.tx_hash)}</span>
                </button>
              </li>
            ))}
          </ul>
          <div className="mt-3 grid gap-2">
            <Button onClick={() => onHide(swaps.map((swap) => swap.tx_hash))}>Hide all these swaps</Button>
          </div>
        </PanelSection>
      )}
    </div>
  );
}
