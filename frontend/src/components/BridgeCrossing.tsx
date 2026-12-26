import { useEffect, useState } from 'react';

import { riskApi, type Crossing } from '../api/risk';
import type { ChainInfo, GraphEdge } from '../api/types';
import { explorerLink } from '../lib/chain';
import { CopyAddress } from './CopyAddress';
import { FormError, errorText } from './Modal';
import { Button } from './ui';

const PROTOCOL: Record<Crossing['protocol'], string> = { layerzero_oft: 'LayerZero OFT', debridge_dln: 'deBridge DLN' };
const STATUS: Record<Crossing['status'], string> = {
  linked: 'Found by the order number both chains carry',
  not_found: 'The other side was not found within six hours. The order may still be open.',
  chain_not_served: 'The other chain is not connected here',
  failed: 'The other chain did not answer, try again later',
};
const MAX_TXS = 5;

export function BridgeCrossing({ chainId, chains, txs }: { chainId: number; chains: ChainInfo[]; txs: readonly GraphEdge[] }) {
  const [found, setFound] = useState<Crossing[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const wanted = [...new Map(txs.map((tx) => [tx.tx_hash, tx])).values()].slice(0, MAX_TXS);
  const key = wanted.map((tx) => tx.tx_hash).join();

  useEffect(() => {
    setFound(null);
    setError(null);
  }, [key]);

  const look = async () => {
    setBusy(true);
    setError(null);
    try {
      const all: Crossing[] = [];
      for (const tx of wanted) all.push(...await riskApi.crossings(chainId, tx.tx_hash, tx.timestamp));
      setFound(all);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };
  const chainName = (id: number | null, foreign: number | null) =>
    id !== null ? chains.find((chain) => chain.chain_id === id)?.name ?? `chain ${id}` : `network ${foreign ?? '?'}`;

  return (
    <div className="mb-2 grid gap-1.5">
      <Button disabled={busy} onClick={() => void look()}>{busy ? 'Looking…' : 'Find the other side of the bridge'}</Button>
      <FormError message={error} />
      {found?.length === 0 && <p className="m-0 text-[11px] text-text-muted">No order number of a known protocol in these transactions. LayerZero OFT and deBridge are read so far.</p>}
      {found?.map((crossing) => {
        const there = crossing.there;
        const chain = chains.find((item) => item.chain_id === there?.chain_id);
        const link = there && chain ? explorerLink(chain, there.tx_hash, 'tx')?.url ?? null : null;
        return (
          <div key={`${crossing.here.tx_hash}:${crossing.id}`} className="grid gap-0.5 rounded-ui-sm border border-hairline px-2 py-1.5 text-[11px]">
            <span className="font-medium" data-no-i18n>{PROTOCOL[crossing.protocol]} · {crossing.here.side === 'departure' ? '→' : '←'} {chainName(crossing.peer_chain, crossing.peer_foreign)}</span>
            <span className="text-text-secondary">{STATUS[crossing.status]}</span>
            {there?.party && <span className="flex items-center gap-1 break-all font-mono-ui"><span data-no-i18n>{there.party}</span> <CopyAddress address={there.party} /></span>}
            {there && (link
              ? <a className="break-all font-mono-ui text-accent" href={link} target="_blank" rel="noreferrer" data-no-i18n>{there.tx_hash}</a>
              : <span className="break-all font-mono-ui" data-no-i18n>{there.tx_hash}</span>)}
          </div>
        );
      })}
    </div>
  );
}
