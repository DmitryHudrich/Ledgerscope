import { useEffect, useState } from 'react';

import { displayAddress } from '../../lib/chain';
import { fetchRawTransaction, type RawTransaction } from '../../api/raw';
import type { ChainInfo } from '../../api/types';
import { CopyAddress } from '../CopyAddress';
import { ExternalLinks } from '../ExternalLinks';
import { FormError, errorText } from '../Modal';
import { PanelTitle } from '../ui';
import { headerHash } from './BlockHash';
import { NativeEntries } from './NativeEntries';
import { flatten, native, shown, summarize } from './fields';
import type { Tokens } from './native';

const NO_TOKENS: Tokens = new Map();

interface Props {
  chainId: number;
  txHash: string;
  block: number;
  chain: ChainInfo | null;
}

function Section({ title, value }: { title: string; value: unknown }) {
  const rows = flatten(value);
  if (rows.length === 0) return null;
  return (
    <section className="grid gap-1.5">
      <PanelTitle className="mb-0">{title}</PanelTitle>
      <dl className="m-0 grid grid-cols-[minmax(90px,max-content)_minmax(0,1fr)] gap-x-3 gap-y-1 text-[11.5px]" data-no-i18n>
        {rows.map(([path, key, field]) => (
          <div key={path} className="contents">
            <dt className="text-text-muted">{path}</dt>
            <dd className="m-0 max-h-24 min-w-0 overflow-y-auto break-all font-mono-ui" title={String(field)}>{shown(key, field)}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

export function RawTxDetails({ chainId, txHash, block, chain }: Props) {
  const [found, setFound] = useState<RawTransaction | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    setFound(null);
    setError(null);
    fetchRawTransaction(chainId, txHash, block, controller.signal)
      .then(setFound)
      .catch((cause) => {
        if (!controller.signal.aborted) setError(errorText(cause));
      });
    return () => controller.abort();
  }, [chainId, txHash, block]);

  const shownHash = chain?.family === 'tron' ? txHash.replace(/^0x/, '') : txHash;
  const blockHash = found ? headerHash(found.header) : null;
  const summary = found ? summarize(found.tx, found.receipt) : null;
  const fee = summary?.fee ?? null;
  const parties = summary ? [['From', summary.from], ['To', summary.to]] as const : [];

  return (
    <div className="grid content-start gap-4 p-2.5">
      <div className="flex items-start gap-2">
        <p className="m-0 min-w-0 flex-1 break-all font-mono-ui text-[11.5px]" data-no-i18n>{shownHash} <CopyAddress address={shownHash} /><ExternalLinks chain={chain} value={shownHash} kind="tx" /></p>
      </div>
      {!found && !error && <p className="m-0 text-xs text-text-secondary">Loading…</p>}
      <FormError message={error} />
      {found && (
        <>
          <dl className="m-0 grid grid-cols-[max-content_minmax(0,1fr)] gap-x-3 gap-y-1 text-[11.5px]">
            {parties.map(([title, address]) => address && (
              <div key={title} className="contents">
                <dt className="text-text-muted">{title}</dt>
                <dd className="m-0 min-w-0 break-all font-mono-ui" data-no-i18n>{displayAddress(address)} <CopyAddress address={address} /><ExternalLinks chain={chain} value={address} /></dd>
              </div>
            ))}
            {blockHash && (
              <div className="contents">
                <dt className="text-text-muted">Block hash</dt>
                <dd className="m-0 min-w-0 break-all font-mono-ui" data-no-i18n>{blockHash} <CopyAddress address={blockHash} /></dd>
              </div>
            )}
          </dl>
          {fee !== null && (
            <p className="m-0 text-xs"><span className="text-text-muted">Fee paid</span> <b data-no-i18n>{native(fee)}</b></p>
          )}
          <section className="grid gap-1.5 text-xs">
            <PanelTitle className="mb-0">What it did</PanelTitle>
            <NativeEntries
              key={found.native.tx_hash}
              tx={found.native}
              tokens={NO_TOKENS}
              address={(value) => <span className="break-all font-mono-ui text-[11.5px]" data-no-i18n>{displayAddress(value)} <CopyAddress address={value} /></span>}
            />
          </section>
          <Section title="Transaction" value={found.tx} />
          <Section title="Receipt" value={found.receipt} />
          <Section title="Block header" value={found.header} />
          <Section title="Internal calls" value={found.trace} />
          <details className="text-xs">
            <summary className="cursor-pointer text-text-secondary">JSON</summary>
            <pre className="mt-2 max-h-[40vh] overflow-auto rounded-ui-sm border border-hairline p-2 font-mono-ui text-[11px]" data-no-i18n>{JSON.stringify(found, null, 2)}</pre>
          </details>
        </>
      )}
    </div>
  );
}
