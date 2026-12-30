import { useState, type ReactNode } from 'react';

import type { NativeDetail, NativeLink, NativeMemo, NativeOrigin, NativeTransaction, NativeUnrecognized } from '../../api/native';
import { formatCount } from '../../lib/format';
import { Badge, Button } from '../ui';
import { WARNING_TONE } from '../WarningTags';
import { amountText, linkTitle, originText, type Tokens } from './native';

interface Props {
  tx: NativeTransaction;
  tokens: Tokens;
  address: (value: string) => ReactNode;
}

const STEP = 30;

const REASONS: Record<NativeUnrecognized['reason'], string> = {
  unknown_event: 'Unknown event',
  unknown_operation: 'Unknown operation type',
  unknown_call: 'Unknown call type',
  malformed: 'Broken data',
};

function Foreign({ children }: { children: string }) {
  return <bdi className="break-all" data-no-i18n>{children}</bdi>;
}

function Source({ origin }: { origin: NativeOrigin }) {
  return (
    <span className="text-[11px] text-text-muted">
      <span>{originText(origin)}</span>{' '}
      <span className="break-all font-mono-ui" data-no-i18n>{origin.path}</span>
    </span>
  );
}

function RawText({ text, cut }: { text: string; cut: boolean }) {
  return (
    <details>
      <summary className="cursor-pointer text-text-secondary">Raw data</summary>
      <pre className="m-0 mt-1 max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-ui-sm border border-hairline p-1.5 font-mono-ui text-[11px]" data-no-i18n>{text}</pre>
      {cut && <span className="text-text-muted">Cut here, the whole value is in the raw transaction.</span>}
    </details>
  );
}

function Memo({ memo }: { memo: NativeMemo }) {
  return <Foreign>{memo.text ?? `0x${memo.hex}`}</Foreign>;
}

function Fact({ title, children }: { title: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-text-muted">{title}</dt>
      <dd className="m-0 min-w-0 break-words">{children}</dd>
    </>
  );
}

function LinkDetail({ detail }: { detail: NativeDetail }) {
  switch (detail.kind) {
    case 'evm_inner_call':
      return (
        <span className="text-[11px] text-text-muted" data-no-i18n>
          {[detail.call, detail.selector].filter(Boolean).join(' · ')}
          {detail.error !== null && <> · <Foreign>{detail.error}</Foreign></>}
        </span>
      );
    case 'tron_inner_call':
      return detail.note ? <span className="text-[11px] text-text-muted"><Memo memo={detail.note} /></span> : null;
    case 'tron_contract':
      return (
        <span className="grid gap-0.5 text-[11px] text-text-muted">
          <Foreign>{[detail.contract, detail.resource, detail.selector].filter(Boolean).join(' · ')}</Foreign>
          <RawText text={detail.parameters} cut={detail.parameters_cut} />
        </span>
      );
    case 'evm_transaction':
      return detail.selector ? <span className="font-mono-ui text-[11px] text-text-muted" data-no-i18n>{`${detail.selector} · ${detail.input_bytes} B`}</span> : null;
    default:
      return null;
  }
}

function LinkEntry({ tx, link, tokens, address }: Props & { link: NativeLink }) {
  const receiverless = link.kind === 'operation' && link.to === null;
  return (
    <li className="grid gap-0.5">
      <span className="flex flex-wrap items-center gap-x-1.5">
        <strong className="font-semibold">{linkTitle(tx, link, tokens)}</strong>
        {link.outcome === 'undone' && <span className="text-critical">did not happen</span>}
        {link.outcome === 'unknown' && <span className="text-text-muted">outcome unknown</span>}
      </span>
      <span className="flex flex-wrap items-center gap-1">
        {link.from ? address(link.from) : <span className="text-text-muted">{link.kind === 'transfer' && link.origin.part === 'receipt' ? 'network' : 'not readable'}</span>}
        <span>→</span>
        {link.to ? address(link.to) : <span className="text-text-muted">{receiverless ? 'no recipient' : 'not readable'}</span>}
        {link.amount && <span className="break-all tabular-nums" data-no-i18n>· {amountText(link.amount, tokens)}</span>}
        {link.amount && !link.amount.exact && <span className="text-text-muted">rounded by the dataset</span>}
      </span>
      <LinkDetail detail={link.detail} />
      <Source origin={link.origin} />
    </li>
  );
}

function UnrecognizedEntry({ item, address }: { item: NativeUnrecognized; address: Props['address'] }) {
  return (
    <li className="grid gap-0.5">
      <span className="flex flex-wrap items-center gap-1.5">
        <Badge className={WARNING_TONE}>Not recognized</Badge>
        <span>{REASONS[item.reason]}</span>
        {item.field !== null && <span className="font-mono-ui text-[11px] text-text-muted" data-no-i18n>{item.field}</span>}
        {item.at !== null && address(item.at)}
      </span>
      <Source origin={item.origin} />
      <RawText text={item.raw} cut={item.raw_cut} />
    </li>
  );
}

function Outcome({ detail }: { detail: NativeDetail }) {
  if (detail.kind === 'tron_transaction') {
    return (
      <>
        {detail.result !== null && detail.result !== 'SUCCESS' && <Fact title="Result"><Foreign>{detail.result}</Foreign></Fact>}
        {detail.revert_reason !== null && <Fact title="Revert reason"><Foreign>{detail.revert_reason}</Foreign></Fact>}
        {detail.note !== null && <Fact title="Memo"><Memo memo={detail.note} /></Fact>}
      </>
    );
  }
  if (detail.kind === 'evm_transaction' && detail.revert_reason !== null) {
    return <Fact title="Revert reason"><Foreign>{detail.revert_reason}</Foreign></Fact>;
  }
  return null;
}

export function NativeEntries({ tx, tokens, address }: Props) {
  const [shown, setShown] = useState(STEP);
  const entries = [
    ...tx.links.map((link) => ({ order: link.order, link, item: null })),
    ...tx.unrecognized.map((item) => ({ order: item.order, link: null, item })),
  ].sort((a, b) => a.order - b.order);

  return (
    <div className="grid min-w-0 gap-1.5">
      <dl className="m-0 grid grid-cols-[max-content_minmax(0,1fr)] gap-x-2 gap-y-0.5">
        {tx.operation !== null && <Fact title="Operation type"><Foreign>{tx.operation}</Foreign></Fact>}
        <Outcome detail={tx.detail} />
        {!tx.receipt_stored && <Fact title="Receipt">not stored, logs are unknown</Fact>}
        {tx.inner_calls === 'not_stored' && <Fact title="Internal calls">none in the stored data</Fact>}
      </dl>
      <ol className="m-0 grid list-none gap-2 p-0">
        {entries.slice(0, shown).map(({ order, link, item }) => (link
          ? <LinkEntry key={order} tx={tx} link={link} tokens={tokens} address={address} />
          : item && <UnrecognizedEntry key={order} item={item} address={address} />))}
      </ol>
      {entries.length > shown && (
        <Button className="h-7 justify-self-start px-2 text-xs" onClick={() => setShown((count) => count + STEP * 5)}>{`${formatCount(entries.length - shown)} more`}</Button>
      )}
    </div>
  );
}
